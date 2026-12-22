import { useEffect, useRef, useState } from "react"
import { call, errorText } from "./data"
import type { DraftData, DraftKind } from "./transaction-drafts"

export function useDraftAutosave(options: {
  enabled: boolean; busy: boolean; kind: DraftKind; id: string; initialRevision?: number
  partyName: string; data: DraftData
}) {
  const signature = JSON.stringify(options.data)
  const original = useRef(signature)
  const saved = useRef(options.initialRevision === undefined ? null : { revision: options.initialRevision, signature })
  const pending = useRef<Promise<void> | null>(null)
  const latest = useRef({ ...options, signature })
  latest.current = { ...options, signature }
  const [saving, setSaving] = useState(false)
  const [failed, setFailed] = useState("")
  const failedSignature = useRef<string | null>(null)

  async function flush(force = false) {
    if (!latest.current.enabled) return null
    // Close, submit and autosave share one writer and the most recent revision.
    while (pending.current) await pending.current
    const { kind, id, partyName, data, signature } = latest.current
    const previous = saved.current
    if (signature === previous?.signature || (!force && !previous && signature === original.current)) {
      return previous?.revision ?? null
    }
    setSaving(true)
    failedSignature.current = null
    setFailed("")
    const write = call<number>("save_transaction_draft", {
      kind, id, revision: previous?.revision ?? null, partyName, data,
    }).then(revision => { saved.current = { revision, signature } })
    pending.current = write
    try {
      await write
      return saved.current?.revision ?? null
    } catch (reason) {
      failedSignature.current = signature
      setFailed(errorText(reason))
      throw reason
    } finally {
      pending.current = null
      setSaving(false)
    }
  }

  const dirty = signature !== (saved.current?.signature ?? original.current)
  const flushLatest = useRef(flush)
  flushLatest.current = flush
  useEffect(() => {
    if (!options.enabled || options.busy || !dirty || saving || failedSignature.current === signature) return
    const timeout = window.setTimeout(() => { void flushLatest.current().catch(() => {}) }, 700)
    return () => window.clearTimeout(timeout)
  }, [options.enabled, options.busy, dirty, saving, signature, failed])

  return { flush, dirty, saving, failed, saved: Boolean(saved.current) }
}

import { Channel } from "@tauri-apps/api/core"
import { useEffect, useState } from "react"
import { Button, Notice } from "./components"
import { call, errorText } from "./data"

type Offer = { version: string; notes: string | null }
type DownloadStatus = { stage: "downloading"; received: number; total: number | null } | { stage: "verifying" }

export function AppVersion() {
  const [version, setVersion] = useState("")
  const [offer, setOffer] = useState<Offer | null>(null)
  const [busy, setBusy] = useState<"check" | "install" | null>(null)
  const [status, setStatus] = useState("")
  const [error, setError] = useState("")

  useEffect(() => {
    let active = true
    call<string>("get_ledgerlit_version").then(
      value => { if (active) setVersion(value) },
      reason => { if (active) setError(errorText(reason)) },
    )
    return () => { active = false }
  }, [])

  async function check() {
    if (busy) return
    setBusy("check")
    setOffer(null)
    setStatus("")
    setError("")
    try {
      const update = await call<Offer | null>("check_ledgerlit_update")
      setOffer(update)
      if (!update) setStatus("You’re up to date.")
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(null) }
  }

  async function install() {
    if (busy || !offer) return
    setBusy("install")
    setStatus("Downloading update…")
    setError("")
    const progress = new Channel<DownloadStatus>(event => {
      if (event.stage === "verifying") setStatus("Verifying the signed update…")
      else if (event.total) setStatus(`Downloading update… ${Math.min(100, Math.floor(100 * event.received / event.total))}%`)
    })
    try {
      await call("install_ledgerlit_update", { version: offer.version, progress })
      setStatus("The Windows installer is opening.")
    } catch (reason) {
      setStatus("")
      setError(errorText(reason))
    } finally {
      setOffer(null)
      setBusy(null)
    }
  }

  return <section className="panel" aria-label="About LedgerLit">
    <div className="panel-head">
      <div><h2>About LedgerLit</h2><p>{version ? `Version ${version}` : "Windows desktop app"}</p></div>
      <Button disabled={busy !== null} onClick={() => void check()}>{busy === "check" ? "Checking…" : "Check for updates"}</Button>
    </div>
    {(offer || status || error) && <div className="panel-body stack">
      {offer && <>
        <h3>Version {offer.version} is available</h3>
        {offer.notes && <p className="subtle">{offer.notes}</p>}
        <p>Save any open work before installing. LedgerLit will close while Windows installs the update.</p>
        <div className="page-actions">
          <Button disabled={busy !== null} onClick={() => setOffer(null)}>Later</Button>
          <Button variant="primary" disabled={busy !== null} onClick={() => void install()}>Install update</Button>
        </div>
      </>}
      {status && <Notice>{status}</Notice>}
      {error && <Notice danger>{error}</Notice>}
    </div>}
  </section>
}

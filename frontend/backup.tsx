import { useEffect, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { Button, Field, Notice } from "./components"
import { dayLabel, errorText } from "./data"

type BackupInfo = { companyName: string; createdAt: string; checksum: string }
type PendingRestore = { name: string; bytes: ArrayBuffer; info: BackupInfo }
const backupLimit = 64 * 1024 * 1024

type Schedule = { enabled: boolean; intervalDays: number; lastBackup: string | null; folder: string }

function ScheduledBackups() {
  const [schedule, setSchedule] = useState<Schedule | null>(null)
  const [choice, setChoice] = useState("off")
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const [failure, setFailure] = useState<string | null>(null)
  useEffect(() => {
    let active = true
    async function read() {
      try {
        const [status, failure] = await invoke<[Schedule, string | null]>("get_backup_schedule")
        if (!active) return
        setSchedule(status)
        setChoice(status.enabled ? String(status.intervalDays) : "off")
        setFailure(failure)
        setError("")
      } catch (reason) { if (active) setError(errorText(reason)) }
    }
    void read()
    return () => { active = false }
  }, [])
  async function save() {
    if (!schedule || busy) return
    setBusy(true)
    setError("")
    try {
      setSchedule(await invoke<Schedule>("save_backup_schedule", {
        enabled: choice !== "off", intervalDays: choice === "off" ? schedule.intervalDays : Number(choice),
      }))
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }
  return <section className="stack">
    <h3>Scheduled backups</h3>
    <p className="subtle">LedgerLit checks the schedule while the app is open. Backup copies stay in the local folder and are kept until you remove them.</p>
    {schedule && <>
      <div className="inline-form">
        <Field label="Frequency"><select value={choice} disabled={busy} onChange={(event) => setChoice(event.target.value)}>
          <option value="off">Off</option><option value="1">Daily</option><option value="7">Weekly</option>
        </select></Field>
        <Button onClick={() => void save()} disabled={busy || choice === (schedule.enabled ? String(schedule.intervalDays) : "off")}>Save schedule</Button>
      </div>
      <dl className="detail-grid">
        <div><dt>Latest scheduled backup</dt><dd>{schedule.lastBackup ? dayLabel(schedule.lastBackup) : "None yet"}</dd></div>
        <div><dt>Backup folder</dt><dd>{schedule.folder}</dd></div>
      </dl>
    </>}
    {(error || failure && schedule?.enabled) && <Notice danger>{error || failure}</Notice>}
  </section>
}

export function BackupSettings({ signedIn, onRestored }: {
  signedIn: boolean; onRestored: () => void
}) {
  const [busy, setBusy] = useState(false)
  const [pending, setPending] = useState<PendingRestore | null>(null)
  const [confirmed, setConfirmed] = useState(false)
  const [message, setMessage] = useState("")
  const [error, setError] = useState("")

  async function run(task: () => Promise<void>) {
    setBusy(true)
    setError("")
    setMessage("")
    try { await task() }
    catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  function download() {
    void run(async () => {
      const bytes = await invoke<ArrayBuffer>("create_local_backup")
      const link = document.createElement("a")
      const url = URL.createObjectURL(new Blob([bytes], { type: "application/octet-stream" }))
      link.href = url
      link.download = `ledgerlit-${new Date().toISOString().slice(0, 10)}.ledgerlit-backup`
      document.body.append(link)
      link.click()
      link.remove()
      window.setTimeout(() => URL.revokeObjectURL(url), 1000)
      setMessage("Backup ready in your downloads.")
    })
  }

  function inspect(file: File) {
    setPending(null)
    setConfirmed(false)
    void run(async () => {
      if (file.size > backupLimit) throw new Error("Choose a LedgerLit backup of up to 64 MiB.")
      const bytes = await file.arrayBuffer()
      const info = await invoke<BackupInfo>("inspect_local_backup", bytes)
      setPending({ name: file.name, bytes, info })
    })
  }

  function restore() {
    if (!pending || !confirmed || busy) return
    void run(async () => {
      const recovery = await invoke<string | null>("restore_local_backup", pending.bytes, {
        headers: { "x-ledgerlit-backup-sha256": pending.info.checksum },
      })
      setPending(null)
      setConfirmed(false)
      onRestored()
      setMessage(recovery
        ? `Backup restored. Sign in with an account from the restored books. Recovery copy saved at ${recovery}`
        : "Backup restored. Sign in with an account from the restored books.")
    })
  }

  return <section className="panel">
    <div className="panel-head"><div><h2>Backup and restore</h2><p>Save a copy of your books or restore an existing backup</p></div>
      {signedIn && <Button disabled={busy} onClick={download}>Download backup</Button>}
    </div>
    <div className="panel-body stack">
      {signedIn ? <p className="subtle">A backup contains your records and accounts. Keep it somewhere private.</p>
        : <p className="subtle">Restore here on an empty installation. Sign in as the company owner to back up or replace existing books.</p>}
      {signedIn && <ScheduledBackups />}
      <Field label="Choose a LedgerLit backup"><input type="file" accept=".ledgerlit-backup" disabled={busy} onChange={(event) => {
        const file = event.target.files?.[0]
        event.target.value = ""
        if (file) inspect(file)
      }} /></Field>
      {busy && <p className="subtle" role="status">Working on the backup…</p>}
      {error && <Notice danger>{error}</Notice>}
      {message && <Notice>{message}</Notice>}
      {pending && <div className="setup-needed">
        <h3>Verified backup</h3>
        <dl className="detail-grid">
          <div><dt>Company</dt><dd>{pending.info.companyName}</dd></div>
          <div><dt>Created</dt><dd>{new Date(pending.info.createdAt).toLocaleString()}</dd></div>
          <div><dt>File</dt><dd>{pending.name}</dd></div>
        </dl>
        <label className="check-field"><input type="checkbox" checked={confirmed} disabled={busy} onChange={(event) => setConfirmed(event.target.checked)} />
          {signedIn ? "Replace my current books with this backup" : "Restore these books on this installation"}
        </label>
        <div className="page-actions">
          <Button disabled={busy} onClick={() => { setPending(null); setConfirmed(false) }}>Cancel</Button>
          <Button variant="primary" disabled={busy || !confirmed} onClick={restore}>Restore backup</Button>
        </div>
      </div>}
    </div>
  </section>
}

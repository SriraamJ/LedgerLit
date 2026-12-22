import { useEffect, useState } from "react"
import { Button, Notice } from "./components"
import { call, dayLabel, errorText } from "./data"

type Schedule = { enabled: boolean; intervalDays: number; lastBackup: string | null }

export function OverviewBackupStatus({ day, onSettings }: { day: string; onSettings: () => void }) {
  const [status, setStatus] = useState<[Schedule, string | null] | null>(null)
  const [error, setError] = useState("")
  useEffect(() => {
    let active = true
    let reading = false
    async function read() {
      if (reading) return
      reading = true
      try {
        const result = await call<[Schedule, string | null]>("get_backup_schedule")
        if (active) { setStatus(result); setError("") }
      } catch (reason) { if (active) setError(errorText(reason)) }
      finally { reading = false }
    }
    void read()
    const timer = window.setInterval(() => void read(), 60_000)
    window.addEventListener("focus", read)
    return () => {
      active = false
      window.clearInterval(timer)
      window.removeEventListener("focus", read)
    }
  }, [])

  const [schedule, failure] = status ?? [null, null]
  const last = schedule?.lastBackup
  const daysSinceBackup = last ? (Date.parse(day) - Date.parse(last)) / 86_400_000 : 0
  const missed = schedule?.enabled && last && daysSinceBackup >= schedule.intervalDays
  const warning = error || (schedule?.enabled && failure) || (missed ? "A scheduled backup is due. Keep LedgerLit open and check Backup settings if it doesn’t complete." : "")
  const summary = !schedule ? (error ? "Backup status unavailable" : "Checking schedule…")
    : !schedule.enabled ? "Scheduled backups are off"
    : last ? (schedule.intervalDays === 1 ? "Daily schedule" : "Weekly schedule") : "Waiting for the first scheduled backup"

  return <section className="panel" aria-label="Backup status">
    <div className="panel-head"><div><h2>Backup status</h2><p>{summary}</p></div><Button onClick={onSettings}>Backup settings</Button></div>
    <div className="panel-body stack">
      <dl className="detail-grid"><div><dt>Latest successful scheduled backup</dt><dd>{last ? dayLabel(last) : "None recorded"}</dd></div></dl>
      {warning && <Notice danger>{warning}</Notice>}
    </div>
  </section>
}

import { useState, type FormEvent } from "react"
import { ArchiveBoxIcon } from "@phosphor-icons/react"
import { Button, Field, Notice } from "./components"
import { call, decimalUnits, errorText, monthLabel } from "./data"
import type { AuditorPackData } from "./auditor-pack"
import { readStatement, type Statement } from "./gstr2b-import"
import { statementBooksFrom, validateStatementIdentity } from "./gstr2b-match"

export function AuditorPackForm({ companyId, gstin, month, busy, setBusy, onClose }: {
  companyId: string; gstin: string | null; month: string; busy: boolean; setBusy: (busy: boolean) => void; onClose: () => void
}) {
  const [turnover, setTurnover] = useState("")
  const [progress, setProgress] = useState("")
  const [result, setResult] = useState<{ documentCount: number; previewIncluded: boolean; reconciliationIncluded: boolean } | null>(null)
  const [error, setError] = useState("")
  const [statement, setStatement] = useState<{ data: Statement; filename: string } | null>(null)
  const [confirmed, setConfirmed] = useState(false)
  const [tolerance, setTolerance] = useState("0.00")
  const needsConfirmation = statement && (!statement.data.gstin || !statement.data.month)

  async function selectStatement(file: File) {
    setBusy(true)
    setError("")
    setResult(null)
    setStatement(null)
    setConfirmed(false)
    setProgress("Reading GSTR-2B statement…")
    try {
      const data = await readStatement(file)
      validateStatementIdentity(data, gstin, month)
      setStatement({ data, filename: file.name })
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false); setProgress("") }
  }

  async function run(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy || (needsConfirmation && !confirmed)) return
    setBusy(true)
    setError("")
    setResult(null)
    setProgress("Reading this month’s books…")
    try {
      const input = {
        month: month + "-01",
        precedingAggregateTurnoverPaise: turnover.trim() ? decimalUnits(turnover.trim(), 2, "turnover") : null,
      }
      const comparison = statement
        ? { ...statement, confirmed, tolerancePaise: decimalUnits(tolerance.trim(), 2, "GSTR-2B tolerance") }
        : undefined
      const statementFrom = comparison ? statementBooksFrom(comparison.data, month) : null
      const [{ buildAuditorPack }, data] = await Promise.all([
        import("./auditor-pack"), call<AuditorPackData>("get_auditor_pack", { companyId, input, statementFrom }),
      ])
      const pack = await buildAuditorPack(data, setProgress, comparison)
      const url = URL.createObjectURL(new Blob([pack.bytes], { type: "application/zip" }))
      const link = document.createElement("a")
      link.href = url
      link.download = pack.filename
      document.body.append(link)
      link.click()
      link.remove()
      window.setTimeout(() => URL.revokeObjectURL(url), 1000)
      setResult({ documentCount: pack.documentCount, previewIncluded: pack.previewIncluded, reconciliationIncluded: Boolean(comparison) })
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false); setProgress("") }
  }

  return <form className="drawer-form" onSubmit={(event) => void run(event)}>
    <div className="drawer-body stack">
      <p className="subtle">The {monthLabel(month)} pack includes registers, sales document PDFs, GST reports and filing records where available, and the monthly audit log.</p>
      <Field label="Previous year aggregate turnover (₹)" hint="Optional. Enter it to apply the HSN checks for this month.">
        <input inputMode="decimal" value={turnover} onChange={(event) => setTurnover(event.target.value)} disabled={busy} />
      </Field>
      {gstin && <Field label="GSTR-2B statement" hint="Optional. Choose the month’s Excel, JSON or Portal ZIP to include a reconciliation.">
        <input type="file" accept=".xlsx,.json,.zip" disabled={busy} onChange={(event) => {
          const file = event.target.files?.[0]
          event.target.value = ""
          if (file) void selectStatement(file)
        }} />
      </Field>}
      {statement && <>
        <div className="simple-row"><span>{statement.filename}</span>
          <Button disabled={busy} onClick={() => { setStatement(null); setResult(null); setError("") }}>Remove statement</Button></div>
        <Field label="GSTR-2B tolerance (₹)"><input inputMode="decimal" value={tolerance} required disabled={busy}
          onChange={event => setTolerance(event.target.value)} /></Field>
        {needsConfirmation && <label className="check-option"><input type="checkbox" checked={confirmed} disabled={busy}
          onChange={event => setConfirmed(event.target.checked)} />
          <span>I confirm this statement belongs to GSTIN {gstin} for {monthLabel(month)}.</span>
        </label>}
      </>}
      <p className="subtle">When a GSTR-1 preview is available, the pack labels it for review.</p>
      {progress && <p className="subtle" role="status">{progress}</p>}
      {error && <Notice danger>{error}</Notice>}
      {result && <Notice>Pack downloaded with {result.documentCount} {result.documentCount === 1 ? "PDF" : "PDFs"}.
        {result.previewIncluded ? " GSTR-1 preview included for review." : " This month had no available GSTR-1 preview."}
        {result.reconciliationIncluded && " GSTR-2B reconciliation included."}</Notice>}
    </div>
    <div className="drawer-actions">
      <Button onClick={onClose} disabled={busy}>Close</Button>
      <Button type="submit" variant="primary" disabled={busy || Boolean(needsConfirmation && !confirmed)}><ArchiveBoxIcon />{busy ? "Preparing pack…" : "Download ZIP"}</Button>
    </div>
  </form>
}

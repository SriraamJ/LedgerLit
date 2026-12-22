import { useEffect, useState, type FormEvent } from "react"
import { Button, Field, Notice } from "./components"
import { call, dayLabel, decimalUnits, errorText, money, shiftMonth, today } from "./data"

const figureLabels = {
  outwardTaxPaise: "Outward tax liability",
  reverseChargePaise: "Reverse-charge liability",
  netItcPaise: "Net ITC",
  paidCashPaise: "Tax paid through cash ledger",
  paidItcPaise: "Tax paid through credit ledger",
}
type Figures = Record<keyof typeof figureLabels, number>
export type GstFilingStatus = { from: string; filingMonth: string; lockedMonths: number; months: number
  record: { reference: string; filedOn: string; figures: Figures | null } | null }

export function GstFilingRecord({ month, form, canWrite, working }: {
  month: string; form: "gstr1" | "gstr3b"; canWrite: boolean; working?: Partial<Figures>
}) {
  const [status, setStatus] = useState<GstFilingStatus | null>(null)
  const [error, setError] = useState("")
  const [busy, setBusy] = useState(false)
  const [editing, setEditing] = useState(false)
  const period = month + "-01"
  const isGstr1 = form === "gstr1"
  const name = isGstr1 ? "GSTR-1" : "GSTR-3B"
  useEffect(() => {
    let active = true
    call<GstFilingStatus>("get_gst_filing", { month: period, form }).then(
      data => { if (active) setStatus(data) }, reason => { if (active) setError(errorText(reason)) },
    )
    return () => { active = false }
  }, [period, form])

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!status || busy) return
    const data = new FormData(event.currentTarget)
    setBusy(true)
    setError("")
    try {
      if (isGstr1 && status.lockedMonths) {
        setStatus(await call<GstFilingStatus>("reopen_gstr1", { month: period, reason: String(data.get("reason")) }))
      } else {
        const figures = isGstr1 ? null : Object.fromEntries(Object.entries(figureLabels).map(([key, label]) => {
          const value = String(data.get(key)).trim()
          const signed = key === "netItcPaise" || key === "outwardTaxPaise"
          return [key, signed && value.startsWith("-") ? -decimalUnits(value.slice(1), 2, label) : decimalUnits(value, 2, label)]
        }))
        setStatus(await call<GstFilingStatus>("record_gst_filing", { input: {
          form, month: period, figures, reference: status.record?.reference ?? data.get("reference"),
          filedOn: status.record?.filedOn ?? data.get("filedOn"),
        } }))
      }
      setEditing(false)
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  const record = status?.record
  return <section className="stack" aria-label={`Filed ${name} record`}>
    <div className="inline-form">
      <h3>Filed {name} record</h3>
      {canWrite && status && !editing && (!record || isGstr1) && <Button onClick={() => setEditing(true)}>
        {!record ? "Record filed return" : status.lockedMonths ? "Reopen period" : "Lock period"}
      </Button>}
    </div>
    {!status && !error && <p className="subtle" role="status">Reading filing status…</p>}
    {status && !record && <p className="subtle">No filed return recorded in LedgerLit for this period.</p>}
    {record && <p>{record.reference} · Filed {dayLabel(record.filedOn)}
      {isGstr1 && (status.lockedMonths ? " · Period locked" : " · Period reopened")}</p>}
    {record?.figures && <div className="table-scroll"><table className="ledger-table detail-table">
      <thead><tr><th>Amount</th><th className="numeric">Filed</th><th className="numeric">LedgerLit</th><th className="numeric">Difference</th></tr></thead>
      <tbody>{(Object.keys(figureLabels) as (keyof Figures)[]).map(key => {
        const comparable = working?.[key]
        const filed = record.figures![key]
        return <tr key={key}><td>{figureLabels[key]}</td><td className="numeric">{money(filed)}</td>
          <td className="numeric">{comparable === undefined ? "—" : money(comparable)}</td>
          <td className="numeric">{comparable === undefined ? "—" : money(filed - comparable)}</td></tr>
      })}</tbody>
    </table></div>}
    {error && <Notice danger>{error}</Notice>}
    {editing && status && <form className="stack" onSubmit={(event) => void submit(event)}>
      {!record && <>
        <p className="subtle">Use the acknowledgement from the return that has already been filed in the GST Portal.</p>
        <div className="fields-two">
          <Field label="Acknowledgement reference (ARN)"><input name="reference" maxLength={120} required disabled={busy} /></Field>
          <Field label="Filing date"><input name="filedOn" type="date" min={shiftMonth(status.filingMonth.slice(0, 7), 1) + "-01"}
            max={today()} defaultValue={today()} required disabled={busy} /></Field>
        </div>
        {!isGstr1 && <div className="fields-two">
          {Object.entries(figureLabels).map(([key, label]) => <Field key={key} label={`${label} (₹)`}>
            <input name={key} inputMode="decimal" required disabled={busy} /></Field>)}
        </div>}
      </>}
      {isGstr1 && (status.lockedMonths
        ? <Field label="Reason for reopening"><input name="reason" maxLength={1000} required disabled={busy} /></Field>
        : <p className="subtle">Saving locks postings for {status.months === 3 ? "all three months of this quarter" : "this month"}.</p>)}
      <div className="page-actions">
        <Button onClick={() => { setEditing(false); setError("") }} disabled={busy}>Cancel</Button>
        <Button variant="primary" type="submit" disabled={busy}>{isGstr1 && status.lockedMonths ? "Reopen period" : "Save filing record"}</Button>
      </div>
    </form>}
  </section>
}

import { useEffect, useRef, useState, type FormEvent } from "react"
import { Button, Field, Notice, Overlay } from "./components"
import { call, dayLabel, decimalUnits, errorText, money, monthLabel } from "./data"
import { ReportExport, type ReportContext } from "./report-export"

const heads = [["cgstPaise", "CGST"], ["sgstPaise", "SGST"], ["utgstPaise", "UTGST"], ["igstPaise", "IGST"]] as const
type Tax = Record<typeof heads[number][0], number>
const categories = [
  ["pendingReview", "Pending review"], ["eligibleUnclaimed", "Eligible and unclaimed"], ["claimed", "Claimed"],
  ["awaitingRcmPayment", "Awaiting RCM payment"], ["blockedOrIneligible", "Blocked or ineligible"],
] as const
type Category = typeof categories[number][0]
type Bill = Record<Category, Tax> & { id: string; billDate: string; reference: string; supplier: string; reverseCharge: boolean }
type ItcEvent = { kind: "review" | "claim"; date: string; filingPeriod: string | null; filingReference: string | null; reason: string; tax: Tax }
const total = (tax: Tax) => heads.reduce((sum, [key]) => sum + tax[key], 0)
const pageSize = 25

export function PurchaseItc({ day, canWrite, context, onClose, onPosted }: {
  day: string; canWrite: boolean; context: ReportContext; onClose: () => void; onPosted: () => void
}) {
  const [asOf, setAsOf] = useState(day)
  const [bills, setBills] = useState<Bill[] | null>(null)
  const [revision, setRevision] = useState(0)
  const [filter, setFilter] = useState<Category | "all">("all")
  const [page, setPage] = useState(0)
  const [selectedId, setSelectedId] = useState("")
  const [action, setAction] = useState<"history" | "review" | "claim">("history")
  const [history, setHistory] = useState<ItcEvent[] | null>(null)
  const [busy, setBusy] = useState(false)
  const [readError, setReadError] = useState("")
  const [error, setError] = useState("")
  const [message, setMessage] = useState("")
  const request = useRef({ key: "", id: "" })

  useEffect(() => {
    let active = true
    call<Bill[]>("purchase_itc_register", { asOf }).then(
      data => { if (active) setBills(data) },
      reason => { if (active) setReadError(errorText(reason)) },
    )
    return () => { active = false }
  }, [asOf, revision])

  useEffect(() => {
    if (!selectedId) return
    let active = true
    call<ItcEvent[]>("purchase_itc_history", { billId: selectedId, asOf }).then(
      data => { if (active) setHistory(data) },
      reason => { if (active) setError(errorText(reason)) },
    )
    return () => { active = false }
  }, [selectedId, asOf, revision])

  const filtered = (bills ?? []).filter(bill => filter === "all" || total(bill[filter]) > 0)
  const selected = bills?.find(bill => bill.id === selectedId)
  const available = selected && action !== "history"
    ? selected[action === "review" ? "pendingReview" : "eligibleUnclaimed"] : undefined

  function choose(bill: Bill) {
    setSelectedId(bill.id)
    if (selectedId !== bill.id) setHistory(null)
    setAction("history")
    setError("")
    setMessage("")
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!selected || !available || busy || action === "history") return
    const form = new FormData(event.currentTarget)
    const field = (name: string) => String(form.get(name) ?? "").trim()
    setBusy(true)
    setError("")
    setMessage("")
    try {
      const tax = Object.fromEntries(heads.map(([key, label]) => [key, decimalUnits(field(key) || "0", 2, label)]))
      const filing = action === "claim" ? { period: field("filing-period") + "-01", reference: field("filing-reference") } : null
      const draft = { billId: selected.id, date: asOf, tax, reason: field("reason"), filing }
      const key = JSON.stringify(draft)
      if (request.current.key !== key) request.current = { key, id: crypto.randomUUID() }
      await call("record_purchase_itc", { input: { ...draft, requestId: request.current.id } })
      request.current = { key: "", id: "" }
      setMessage(action === "claim" ? "Filed ITC claim recorded." : "ITC eligibility review recorded.")
      setBills(null)
      setHistory(null)
      setReadError("")
      setAction("history")
      setRevision(value => value + 1)
      onPosted()
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  return <Overlay title="Input tax credit register" wide busy={busy} onClose={onClose}>
    <div className="drawer-body stack">
      <div className="inline-form">
        <Field label="As of"><input type="date" min="2017-07-01" max={day} value={asOf} disabled={busy}
          onChange={event => {
            if (!event.target.value || !event.target.validity.valid) return
            setBills(null); setHistory(null); setAsOf(event.target.value); setPage(0); setReadError(""); setError(""); setMessage("")
          }} /></Field>
        <Field label="Credit status"><select value={filter} onChange={event => { setFilter(event.target.value as typeof filter); setPage(0) }}>
          <option value="all">All bills</option>{categories.map(([key, label]) => <option key={key} value={key}>{label}</option>)}
        </select></Field>
        {bills && <ReportExport load={() => ({
          ...context, id: "purchase-itc-register", title: "Input tax credit register", filePeriod: asOf,
          details: { "As of": dayLabel(asOf), Filter: categories.find(([key]) => key === filter)?.[1] ?? "All bills" },
          columns: [["bill", "Bill"], ["supplier", "Supplier"], ["date", "Bill date"], ["type", "Tax type"],
            ...categories.map(([key, label]): [string, string, "paise"] => [key, `${label} (INR)`, "paise"])],
          rows: filtered.map(bill => [bill.reference, bill.supplier, bill.billDate, bill.reverseCharge ? "Reverse charge" : "Regular",
            ...categories.map(([key]) => total(bill[key]))]),
        })} />}
      </div>
      {readError && <Notice danger>{readError}</Notice>}
      {message && <Notice>{message}</Notice>}
      {!bills && !readError && <p className="subtle" role="status">Reading purchase credit balances…</p>}
      {!!bills && <div className="table-scroll"><table className="ledger-table detail-table">
        <thead><tr><th>Purchase bill</th>{categories.map(([key, label]) => <th className="numeric" key={key}>{label}</th>)}</tr></thead>
        <tbody>{filtered.slice(page * pageSize, (page + 1) * pageSize).map(bill => <tr key={bill.id} className={selectedId === bill.id ? "total-row" : undefined}>
          <td><button type="button" className="document-link" onClick={() => choose(bill)}>{bill.reference}</button>
            <small>{bill.supplier}{bill.reverseCharge ? " · RCM" : ""}</small></td>
          {categories.map(([key]) => <td className="numeric" key={key}>{money(total(bill[key]))}</td>)}
        </tr>)}</tbody>
      </table>{!filtered.length && <p className="subtle">No purchase bills for this view.</p>}</div>}
      {filtered.length > pageSize && <div className="page-actions">
        <Button disabled={page === 0} onClick={() => setPage(page - 1)}>Previous</Button>
        <span>Page {page + 1} of {Math.ceil(filtered.length / pageSize)}</span>
        <Button disabled={(page + 1) * pageSize >= filtered.length} onClick={() => setPage(page + 1)}>Next</Button>
      </div>}
      {selected && <section className="stack">
        <div className="inline-form"><h3>{selected.reference} · {selected.supplier}</h3>
          {canWrite && <Field label="Bill action"><select value={action} disabled={busy} onChange={event => { setAction(event.target.value as typeof action); setError("") }}>
            <option value="history">View ITC history</option>
            <option value="review" disabled={!total(selected.pendingReview)}>Confirm eligible amount</option>
            <option value="claim" disabled={!total(selected.eligibleUnclaimed)}>Record filed claim</option>
          </select></Field>}
        </div>
        {available && <form className="stack" key={`${selected.id}/${action}/${asOf}`} onSubmit={event => void submit(event)}>
          <p className="subtle">Record date {dayLabel(asOf)}</p>
          <p className="subtle">{action === "review"
            ? "Enter the amount you have assessed as eligible for ITC after reviewing supporting records."
            : "Enter the amounts included in the filed GSTR-3B for this bill."}</p>
          <div className="fields-two">{heads.map(([key, label]) => <Field label={`${label} (₹)`} key={key}
            hint={`Available ${money(available[key])}`}><input name={key} inputMode="decimal" disabled={busy || available[key] === 0}
              defaultValue={available[key] ? (available[key] / 100).toFixed(2) : ""} /></Field>)}</div>
          {action === "claim" && <div className="fields-two">
            <Field label="GSTR-3B period"><input name="filing-period" type="month" min={selected.billDate.slice(0, 7)} max={asOf.slice(0, 7)}
              defaultValue={asOf.slice(0, 7)} required disabled={busy} /></Field>
            <Field label="Filed GSTR-3B acknowledgement"><input name="filing-reference" required maxLength={120} disabled={busy} /></Field>
          </div>}
          <Field label={action === "review" ? "Eligibility review note" : "Claim note"}><textarea name="reason" rows={2} maxLength={500} required disabled={busy} /></Field>
          <div className="page-actions"><Button type="submit" variant="primary" disabled={busy}>{action === "review" ? "Save eligibility review" : "Record filed claim"}</Button></div>
        </form>}
        {action === "history" && (history?.length ? <ul>
          {history.map((event, index) => <li key={index}>{dayLabel(event.date)} · {event.kind === "claim" ? "Claimed" : "Reviewed as eligible"} · {money(total(event.tax))}
            {event.filingPeriod && ` · ${monthLabel(event.filingPeriod.slice(0, 7))} · ${event.filingReference}`} · {event.reason}</li>)}
        </ul> : <p className="subtle">{history ? "No eligibility reviews or claims recorded for this bill." : "Reading ITC history…"}</p>)}
      </section>}
      {error && <Notice danger>{error}</Notice>}
    </div>
    <div className="drawer-actions"><Button disabled={busy} onClick={onClose}>Done</Button></div>
  </Overlay>
}

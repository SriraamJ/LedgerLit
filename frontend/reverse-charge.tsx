import { useEffect, useRef, useState, type FormEvent } from "react"
import { Button, Field, Notice, Overlay } from "./components"
import { call, dayLabel, decimalUnits, errorText, money } from "./data"
import { ReportExport, type ReportContext } from "./report-export"

const heads = [["cgstPaise", "CGST"], ["sgstPaise", "SGST"], ["utgstPaise", "UTGST"], ["igstPaise", "IGST"]] as const
type Tax = Record<typeof heads[number][0], number>
type Bill = { id: string; reference: string; supplier: string; date: string; charged: Tax; paid: Tax; outstanding: Tax }
type Status = { cash: Tax; bills: Bill[] }
const total = (tax: Tax) => heads.reduce((sum, [key]) => sum + tax[key], 0)

function TaxFields({ prefix, outstanding, busy }: { prefix: string; outstanding?: Tax; busy: boolean }) {
  return <div className="fields-two">{heads.map(([key, label]) => {
    const balance = outstanding?.[key]
    return <Field key={key} label={`${label} (₹)`}>
      <input name={prefix + key} inputMode="decimal" disabled={busy || balance === 0}
        defaultValue={balance ? (balance / 100).toFixed(2) : ""} />
    </Field>
  })}</div>
}

export function ReverseCharge({ day, canWrite, context, onClose, onPosted }: {
  day: string; canWrite: boolean; context: ReportContext; onClose: () => void; onPosted: () => void
}) {
  const [date, setDate] = useState(day)
  const [action, setAction] = useState<"review" | "deposit" | "settle">("review")
  const [status, setStatus] = useState<Status | null>(null)
  const [revision, setRevision] = useState(0)
  const [allocations, setAllocations] = useState([{ key: 0, billId: "" }])
  const nextRow = useRef(1)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const [readError, setReadError] = useState("")
  const [message, setMessage] = useState("")
  const request = useRef({ key: "", id: "" })

  useEffect(() => {
    let active = true
    call<Status>("reverse_charge_status", { asOf: date }).then(
      data => { if (active) setStatus(data) },
      reason => { if (active) setReadError(errorText(reason)) },
    )
    return () => { active = false }
  }, [date, revision])

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy || !status || action === "review") return
    const form = new FormData(event.currentTarget)
    const readTax = (prefix: string) => Object.fromEntries(heads.map(([key, label]) => [
      key, decimalUnits(String(form.get(prefix + key) || "0"), 2, label),
    ])) as Tax
    setError("")
    setMessage("")
    setBusy(true)
    try {
      const reference = String(form.get("reference") ?? "").trim()
      const draft = action === "deposit"
        ? { date, reference, mode: String(form.get("mode")), tax: readTax("deposit-") }
        : { date, reference, allocations: allocations.map(({ key, billId }) => ({ billId, tax: readTax(`allocation-${key}-`) })) }
      const signature = JSON.stringify(draft)
      if (request.current.key !== signature) request.current = { key: signature, id: crypto.randomUUID() }
      await call(action === "deposit" ? "record_gst_cash_deposit" : "post_rcm_settlement", {
        input: { ...draft, requestId: request.current.id },
      })
      request.current = { key: "", id: "" }
      setMessage(action === "deposit" ? "GST cash deposit recorded." : "Reverse-charge settlement recorded.")
      setStatus(null)
      setReadError("")
      setAction("review")
      setAllocations([{ key: 0, billId: "" }])
      setRevision(value => value + 1)
      onPosted()
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  const open = status?.bills.filter(bill => total(bill.outstanding) > 0) ?? []
  return <Overlay title="Reverse-charge GST" wide busy={busy} onClose={onClose}>
    <form className="drawer-form" onSubmit={event => void submit(event)}>
      <div className="drawer-body stack">
        <div className="fields-two">
          <Field label="Date"><input type="date" value={date} min="2017-07-01" max={day} required disabled={busy}
            onChange={event => { if (event.target.validity.valid && event.target.value) {
              setDate(event.target.value); setStatus(null); setReadError(""); setError(""); setMessage("")
              setAllocations([{ key: 0, billId: "" }])
            } }} /></Field>
          {canWrite && <Field label="Action"><select value={action} disabled={busy} onChange={event => {
            setAction(event.target.value as typeof action); setError(""); setMessage("")
          }}>
            <option value="review">Review balances</option><option value="deposit">Record GST cash deposit</option>
            <option value="settle">Record reverse-charge settlement</option>
          </select></Field>}
        </div>
        {message && <Notice>{message}</Notice>}
        {readError && <Notice danger>{readError}</Notice>}
        {!status && !readError && <p className="subtle" role="status">Reading GST balances…</p>}
        {status && <>
          <h3>Recorded GST cash available for reverse charge</h3>
          <dl className="detail-grid">{heads.map(([key, label]) => <div key={key}><dt>{label}</dt><dd>{money(status.cash[key])}</dd></div>)}</dl>
          {action === "review" && <>
            <div className="inline-form"><h3>Reverse-charge purchase bills</h3>
              <ReportExport load={() => ({
                ...context, id: "reverse-charge-bills", title: "Reverse-charge purchase bills", filePeriod: date,
                details: { "As of": dayLabel(date) },
                columns: [["bill", "Bill"], ["supplier", "Supplier"], ["date", "Bill date"],
                  ["tax", "Tax charged (INR)", "paise"], ["settled", "Tax settled (INR)", "paise"],
                  ["outstanding", "Tax outstanding (INR)", "paise"],
                  ...heads.map(([key, label]): [string, string, "paise"] => [key, `Outstanding ${label} (INR)`, "paise"])],
                rows: status.bills.map(bill => [bill.reference, bill.supplier, bill.date, total(bill.charged),
                  total(bill.paid), total(bill.outstanding), ...heads.map(([key]) => bill.outstanding[key])]),
              })} />
            </div>
            {status.bills.length > 0 ? <div className="table-scroll"><table className="ledger-table detail-table">
              <thead><tr><th>Bill</th><th>Supplier</th><th className="numeric">Tax charged</th><th className="numeric">Tax settled</th><th className="numeric">Tax outstanding</th></tr></thead>
              <tbody>{status.bills.map(bill => <tr key={bill.id}><td>{bill.reference}<br /><small>{dayLabel(bill.date)}</small></td>
                <td>{bill.supplier}</td><td className="numeric">{money(total(bill.charged))}</td>
                <td className="numeric">{money(total(bill.paid))}</td><td className="numeric">{money(total(bill.outstanding))}</td></tr>)}</tbody>
            </table></div> : <p className="subtle">No reverse-charge purchase bills for this date.</p>}
          </>}
          {action === "deposit" && <div className="stack" key="deposit">
            <p className="subtle">Record the deposit amount available for reverse-charge tax under each GST head.</p>
            <div className="fields-two">
              <Field label="Paid from"><select name="mode" disabled={busy}><option value="bank">Bank</option><option value="cash">Cash</option></select></Field>
              <Field label="Challan payment reference" hint="Use the CIN or equivalent deposit reference."><input name="reference" maxLength={120} required disabled={busy} /></Field>
            </div>
            <TaxFields prefix="deposit-" busy={busy} />
          </div>}
          {action === "settle" && <div className="stack" key="settle">
            <p className="subtle">Use the GST Portal offset date and allocate the reverse-charge amount to the bills it covers.</p>
            <Field label="GST cash ledger debit reference"><input name="reference" maxLength={120} required disabled={busy} /></Field>
            {!open.length && <p className="subtle">No unpaid reverse-charge bills for this date.</p>}
            {open.length > 0 && allocations.map(({ key, billId }, index) => {
              const bill = open.find(bill => bill.id === billId)
              return <div className="entry-line stack" key={key}>
                <div className="inline-form">
                  <Field label={`Purchase bill ${index + 1}`}><select value={billId} required disabled={busy} onChange={event => {
                    setAllocations(previous => previous.map(item => item.key === key ? { ...item, billId: event.target.value } : item))
                  }}>
                    <option value="">Select a bill</option>
                    {open.filter(item => item.id === billId || !allocations.some(row => row.billId === item.id))
                      .map(item => <option key={item.id} value={item.id}>{item.reference} · {item.supplier} · {money(total(item.outstanding))}</option>)}
                  </select></Field>
                  {allocations.length > 1 && <Button disabled={busy} onClick={() => setAllocations(previous => previous.filter(item => item.key !== key))}>Remove</Button>}
                </div>
                {bill && <TaxFields key={billId} prefix={`allocation-${key}-`} outstanding={bill.outstanding} busy={busy} />}
              </div>
            })}
            {open.length > allocations.length && allocations.length < 500 && <div className="page-actions">
              <Button disabled={busy} onClick={() => setAllocations([...allocations, { key: nextRow.current++, billId: "" }])}>Add a bill</Button>
            </div>}
          </div>}
        </>}
        {error && <Notice danger>{error}</Notice>}
      </div>
      <div className="drawer-actions">
        <Button onClick={onClose} disabled={busy}>Done</Button>
        {action !== "review" && <Button type="submit" variant="primary" disabled={busy || !status || (action === "settle" && allocations.some(row => !row.billId))}>
          {busy ? "Recording…" : action === "deposit" ? "Record deposit" : "Record settlement"}
        </Button>}
      </div>
    </form>
  </Overlay>
}

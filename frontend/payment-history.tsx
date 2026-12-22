import { useEffect, useState, type FormEvent } from "react"
import { Button, Field, Notice } from "./components"
import { call, dayLabel, errorText, money, type RegisterRow } from "./data"

export type HistoryEntry = {
  id: string; kind: string; date: string; reference: string | null; mode: "cash" | "bank" | null
  amountPaise: number; documentTotalPaise: number; recordId: string; recordDate: string
}

const labels: Record<string, string> = {
  payment: "Payment", payment_reversal: "Reversal", sales_credit: "Credit note",
  purchase_credit: "Supplier credit note", advance_applied: "Advance applied",
  supplier_credit_applied: "Supplier credit applied",
}

export function BillPaymentHistory({ row, revision, onOpen }: {
  row: RegisterRow & { kind: "sale" | "purchase" }; revision: number; onOpen: (entry: HistoryEntry) => void
}) {
  const [rows, setRows] = useState<HistoryEntry[] | null>(null)
  const [error, setError] = useState("")
  useEffect(() => {
    let active = true
    call<HistoryEntry[]>("bill_payment_history", { kind: row.kind, id: row.id })
      .then(entries => { if (active) setRows(entries) }, reason => { if (active) setError(errorText(reason)) })
    return () => { active = false }
  }, [row.kind, row.id, revision])

  return <section className="stack" aria-label="Payment history">
    <h3>Payment history</h3>
    {error ? <Notice danger>{error}</Notice> : rows === null ? <p role="status">Loading payment history…</p>
      : rows.length === 0 ? <p className="subtle">No payments or credits have been applied to this bill.</p> :
      <div className="table-scroll"><table className="ledger-table"><thead><tr>
        <th scope="col">Date</th><th scope="col">Activity</th><th scope="col">Reference</th><th scope="col">Method</th><th scope="col" className="numeric">Applied to this bill</th>
      </tr></thead><tbody>{rows.map(entry => <tr key={entry.kind + entry.id}>
        <td className="nowrap">{dayLabel(entry.date)}</td><td>{labels[entry.kind] ?? entry.kind}</td>
        <td><button className="document-link" type="button" onClick={() => onOpen(entry)}>{entry.reference ?? `Open ${(labels[entry.kind] ?? "entry").toLowerCase()}`}</button></td>
        <td>{entry.mode === "cash" ? "Cash" : entry.mode === "bank" ? "Bank" : "—"}</td>
        <td className="numeric">{money(entry.amountPaise)}</td>
      </tr>)}</tbody></table></div>}
  </section>
}

type ReversalReview = { date: string; reason: string; totalPaise: number; paymentCount: number }

export function ReversePaymentForm({ row, today, busy, onBusy, onBack, onPosted }: {
  row: RegisterRow; today: string; busy: boolean; onBusy: (busy: boolean) => void; onBack: () => void; onPosted: () => void
}) {
  const [date, setDate] = useState(today)
  const [reason, setReason] = useState("")
  const [review, setReview] = useState<ReversalReview | null>(null)
  const [error, setError] = useState("")

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    onBusy(true)
    setError("")
    try {
      const result = await call<ReversalReview>("reverse_payment", {
        input: { paymentId: row.id, date: review?.date ?? date, reason: review?.reason ?? reason },
        preview: !review,
      })
      if (review) onPosted()
      else setReview(result)
    } catch (reason) { setError(errorText(reason)) }
    finally { onBusy(false) }
  }
  return <form className="drawer-form" onSubmit={event => void submit(event)} onChange={() => { setReview(null); setError("") }}>
    <div className="drawer-body">
      <Notice>The reversal reopens the allocated balances on the effective date and records an opposite entry in the cash or bank book.</Notice>
      {error && <Notice danger>{error}</Notice>}
      <Field label="Reversal date"><input type="date" min={row.date} max={today} value={date} disabled={busy} required onChange={event => setDate(event.target.value)} /></Field>
      <Field label="Reason"><textarea value={reason} rows={3} maxLength={1000} disabled={busy} required onChange={event => setReason(event.target.value)} /></Field>
      {review && <dl className="detail-grid">
        <div><dt>Amount reversed</dt><dd>{money(review.totalPaise)}</dd></div>
        <div><dt>Effective date</dt><dd>{dayLabel(review.date)}</dd></div>
        {review.paymentCount > 1 && <div><dt>Payment method</dt><dd>Mixed · Cash and bank</dd></div>}
      </dl>}
    </div>
    <div className="drawer-actions">
      <Button disabled={busy} onClick={onBack}>Back to payment</Button>
      <Button type="submit" variant={review ? "danger" : "primary"} disabled={busy}>
        {busy ? "Working…" : review ? "Confirm reversal" : "Review reversal"}
      </Button>
    </div>
  </form>
}

export function SupplierCreditRecord({ id }: { id: string }) {
  type Record = { reference: string; noteDate: string; supplierName: string; billReference: string; reason: string; totalPaise: number }
  const [note, setNote] = useState<Record | null>(null)
  const [error, setError] = useState("")
  useEffect(() => {
    let active = true
    call<Record>("get_purchase_credit_record", { id })
      .then(value => { if (active) setNote(value) }, reason => { if (active) setError(errorText(reason)) })
    return () => { active = false }
  }, [id])
  return <div className="drawer-body">
    {error ? <Notice danger>{error}</Notice> : !note ? <p role="status">Loading credit note…</p> : <>
      <dl className="detail-grid">
        <div><dt>Reference</dt><dd>{note.reference}</dd></div><div><dt>Date</dt><dd>{dayLabel(note.noteDate)}</dd></div>
        <div><dt>Supplier</dt><dd>{note.supplierName}</dd></div><div><dt>Original bill</dt><dd>{note.billReference}</dd></div>
        <div><dt>Total credit</dt><dd>{money(note.totalPaise)}</dd></div>
      </dl>
      {note.reason && <p>{note.reason}</p>}
    </>}
  </div>
}

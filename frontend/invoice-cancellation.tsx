import { useState, type FormEvent } from "react"
import { Button, Field, Notice } from "./components"
import { call, dayLabel, errorText, money, monthRange, type RegisterRow } from "./data"

type CancelInput = { invoiceId?: string; billId?: string; date: string; reason: string }
type CancellationReview = { date: string; reason: string; reversedTotalPaise: number; restoredValuePaise?: number; removedStockPaise?: number }

export function InvoiceCancellationForm({ row, today, busy, setBusy, onBack, onCancelled }: {
  row: RegisterRow; today: string; busy: boolean; setBusy: (busy: boolean) => void; onBack: () => void; onCancelled: (date: string) => void
}) {
  const { through } = monthRange(row.date.slice(0, 7))
  const purchase = row.kind === "purchase"
  const document = purchase ? "purchase bill" : "invoice"
  const latest = today < through ? today : through
  const [date, setDate] = useState(latest)
  const [reason, setReason] = useState("")
  const [error, setError] = useState("")
  const [review, setReview] = useState<{ input: CancelInput; result: CancellationReview } | null>(null)

  async function run(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    const input = review?.input ?? { ...(purchase ? { billId: row.id } : { invoiceId: row.id }), date,
      reason: reason.trim() || (purchase ? "Purchase bill cancelled" : "Sales invoice cancelled") }
    setBusy(true)
    setError("")
    try {
      const result = await call<CancellationReview>(purchase ? "cancel_purchase_bill" : "cancel_sales_invoice", { input, preview: !review })
      if (review) onCancelled(result.date)
      else setReview({ input, result })
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  return <form className="drawer-form" onSubmit={(event) => void run(event)} onChange={() => { setReview(null); setError("") }}>
    <div className="drawer-body">
      <p className="subtle">{purchase ? "Cancellation removes the original stock receipt and reverses the purchase posting." : "Cancellation reverses the sale and restores the issued stock at its original cost."} {row.reference} stays in the register.</p>
      <Field label="Effective date" hint="Use an open date in the document’s filing month.">
        <input type="date" min={row.date} max={latest} value={date} onChange={(event) => setDate(event.target.value)} required disabled={busy} />
      </Field>
      <Field label="Cancellation reason" hint="Optional. LedgerLit records a default reason if left blank."><textarea value={reason} onChange={(event) => setReason(event.target.value)}
        rows={3} maxLength={1000} disabled={busy} /></Field>
      {!purchase && <p className="subtle">If an IRN was issued, handle its cancellation separately on the registration portal.</p>}
      {error && <Notice danger>{error}</Notice>}
      {review && <section aria-label="Cancellation review">
        <h3>Review cancellation</h3>
        <dl className="document-totals">
          <div><dt>Effective date</dt><dd>{dayLabel(review.result.date)}</dd></div>
          <div><dt>Amount reversed</dt><dd>{money(review.result.reversedTotalPaise)}</dd></div>
          <div><dt>{purchase ? "Inventory value removed" : "Inventory value restored"}</dt><dd>{money(review.result.removedStockPaise ?? review.result.restoredValuePaise ?? 0)}</dd></div>
        </dl>
      </section>}
    </div>
    <div className="drawer-actions">
      <Button onClick={onBack} disabled={busy}>Back to {document}</Button>
      <Button type="submit" variant={review ? "danger" : "primary"} disabled={busy}>
        {busy ? "Working…" : review ? "Confirm cancellation" : "Review cancellation"}
      </Button>
    </div>
  </form>
}

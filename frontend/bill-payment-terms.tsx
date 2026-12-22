import { useEffect, useState, type FormEvent } from "react"
import { Button, Field, Notice } from "./components"
import { call, dayLabel, errorText, money, type Outstanding, type RegisterRow } from "./data"
import type { PaymentStart } from "./payment-form"

export function BillPaymentTerms({ row, initialDue, day, editable, onSaved, onRecordPayment }: {
  row: RegisterRow & { kind: "sale" | "purchase" }
  initialDue: string; day: string; editable: boolean; onSaved: (dueDate: string | null) => void
  onRecordPayment?: (initial: PaymentStart) => void
}) {
  const [due, setDue] = useState(initialDue)
  const [savedDue, setSavedDue] = useState(initialDue)
  const [outstanding, setOutstanding] = useState<Outstanding | null>(null)
  const [editing, setEditing] = useState(false)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState("")
  const [balanceError, setBalanceError] = useState("")
  const direction = row.kind === "sale" ? "customer_receipt" : "supplier_payment"
  const paymentEnabled = Boolean(onRecordPayment)

  useEffect(() => {
    if (!paymentEnabled) return
    let active = true
    call<Outstanding | null>("get_outstanding_document", { direction, asOf: day, documentId: row.id })
      .then(value => { if (active) setOutstanding(value) }, reason => { if (active) setBalanceError(errorText(reason)) })
    return () => { active = false }
  }, [direction, day, row.id, paymentEnabled])

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (saving) return
    setSaving(true)
    setError("")
    try {
      await call("set_document_due_date", { kind: row.kind, id: row.id, dueDate: due || null })
      setSavedDue(due)
      setEditing(false)
      onSaved(due || null)
    } catch (reason) { setError(errorText(reason)) }
    finally { setSaving(false) }
  }

  return <section className="stack" aria-label="Payment terms">
    <dl className="detail-grid">
      <div><dt>Due date</dt><dd>{savedDue ? dayLabel(savedDue) : "—"}</dd></div>
      {outstanding && <div><dt>Outstanding today</dt><dd>{money(outstanding.outstandingPaise)}</dd></div>}
    </dl>
    {balanceError && <Notice danger>{balanceError}</Notice>}
    <div className="page-actions">
      {editable && !editing && <Button onClick={() => setEditing(true)}>{savedDue ? "Change due date" : "Set due date"}</Button>}
      {onRecordPayment && outstanding && <Button variant="primary" onClick={() => onRecordPayment({
        direction, partyId: outstanding.partyId, documentId: outstanding.documentId,
      })}>Record payment</Button>}
    </div>
    {editing && <form className="stack" onSubmit={event => void save(event)}>
      <Field label="Payment due date" hint="Leave blank to clear the due date."><input type="date" min={row.date} value={due}
        disabled={saving} onChange={event => setDue(event.target.value)} /></Field>
      {error && <Notice danger>{error}</Notice>}
      <div className="page-actions">
        <Button disabled={saving} onClick={() => { setDue(savedDue); setEditing(false); setError("") }}>Cancel</Button>
        <Button type="submit" variant="primary" disabled={saving || due === savedDue}>{saving ? "Saving…" : "Save due date"}</Button>
      </div>
    </form>}
  </section>
}

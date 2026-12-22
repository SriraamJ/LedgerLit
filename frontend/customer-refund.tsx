import { useRef, useState, type FormEvent } from "react"
import { Button, Field, Notice } from "./components"
import { call, decimalUnits, errorText, money, type RegisterRow } from "./data"

export function CustomerRefundForm({ row, maximum, day, busy, setBusy, onBack, onPosted }: {
  row: RegisterRow; maximum: number; day: string; busy: boolean
  setBusy: (busy: boolean) => void; onBack: () => void; onPosted: () => void
}) {
  const [error, setError] = useState("")
  const request = useRef<{ key: string; id: string } | null>(null)

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    const form = new FormData(event.currentTarget)
    const field = (key: string) => String(form.get(key) ?? "").trim()
    setError("")
    setBusy(true)
    try {
      const amountPaise = decimalUnits(field("amount"), 2, "refund amount")
      if (amountPaise <= 0 || amountPaise > maximum) throw new Error("Enter a positive amount within the remaining refund balance.")
      const draft = { creditNoteId: row.id, date: field("date"), amountPaise, mode: field("mode"),
        reference: field("reference") || null, reason: field("reason") }
      const key = JSON.stringify(draft)
      if (request.current?.key !== key) request.current = { key, id: crypto.randomUUID() }
      await call("post_customer_refund", { input: { ...draft, requestId: request.current.id } })
      onPosted()
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  return <form className="drawer-form" onSubmit={(event) => void submit(event)}>
    <div className="drawer-body">
      <dl className="detail-grid"><div><dt>Customer</dt><dd>{row.party}</dd></div>
        <div><dt>Refund balance</dt><dd>{money(maximum)}</dd></div></dl>
      <div className="fields-two">
        <Field label="Refund date"><input name="date" type="date" min={row.date} max={day} defaultValue={day} required disabled={busy} /></Field>
        <Field label="Amount (₹)"><input name="amount" inputMode="decimal" defaultValue={(maximum / 100).toFixed(2)} required disabled={busy} /></Field>
      </div>
      <div className="fields-two">
        <Field label="Payment method"><select name="mode" disabled={busy}><option value="cash">Cash</option><option value="bank">Bank</option></select></Field>
        <Field label="Payment reference" hint="Optional"><input name="reference" maxLength={120} disabled={busy} /></Field>
      </div>
      <Field label="Reason"><textarea name="reason" maxLength={1000} rows={2} required disabled={busy} /></Field>
      {error && <Notice danger>{error}</Notice>}
    </div>
    <div className="drawer-actions"><Button onClick={onBack} disabled={busy}>Back to credit note</Button>
      <Button type="submit" variant="primary" disabled={busy}>{busy ? "Posting…" : "Post refund"}</Button></div>
  </form>
}

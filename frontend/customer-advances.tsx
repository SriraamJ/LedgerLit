import { useEffect, useRef, useState, type FormEvent } from "react"
import { Button, Field, Notice } from "./components"
import { call, dayLabel, decimalUnits, errorText, money, type Outstanding, type Party } from "./data"

type Advance = { id: string; date: string; reference: string | null; availablePaise: number }
type Choices = { key: string; advances: Advance[]; invoices: Outstanding[] }

export function CustomerAdvances({ parties, day, busy, setBusy, onClose, onPosted }: {
  parties: Party[]; day: string; busy: boolean; setBusy: (busy: boolean) => void; onClose: () => void
  onPosted: (message: string) => void
}) {
  const customers = parties.filter((party) => party.kind === "customer")
  const [customer, setCustomer] = useState(customers[0]?.id ?? "")
  const [date, setDate] = useState(day)
  const [action, setAction] = useState("receive")
  const [choices, setChoices] = useState<Choices | null>(null)
  const [loadError, setLoadError] = useState("")
  const [error, setError] = useState("")
  const request = useRef<{ key: string; id: string } | null>(null)
  const choiceKey = `${customer}/${date}`
  const applying = action === "apply"
  const available = choices?.key === choiceKey ? choices : null
  useEffect(() => {
    setLoadError("")
    if (!applying || !customer || !date) return
    let active = true
    setChoices(null)
    Promise.all([
      call<Advance[]>("available_customer_advances", { customerId: customer, asOf: date }),
      call<Outstanding[]>("list_outstanding_documents", {
        direction: "customer_receipt", partyId: customer, asOf: date, limit: 100, offset: 0, allRows: true,
      }),
    ]).then(([advances, invoices]) => { if (active) setChoices({ key: choiceKey, advances, invoices: invoices.filter(row => !row.openingBalance) }) },
      (reason) => { if (active) setLoadError(errorText(reason)) })
    return () => { active = false }
  }, [applying, customer, date, choiceKey])

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    const form = new FormData(event.currentTarget)
    const field = (name: string) => String(form.get(name) ?? "").trim()
    setError("")
    setBusy(true)
    try {
      const amountPaise = decimalUnits(field("amount"), 2, "advance amount")
      if (amountPaise === 0) throw new Error("Enter a positive advance amount.")
      const draft = applying ? { advanceId: field("advance"), invoiceId: field("invoice"), amountPaise, date }
        : { customerId: customer, mode: field("mode"), reference: field("reference") || null, amountPaise, date }
      const key = JSON.stringify(draft)
      if (request.current?.key !== key) request.current = { key, id: crypto.randomUUID() }
      await call(applying ? "apply_customer_advance" : "receive_customer_advance", { input: { ...draft, requestId: request.current.id } })
      onPosted(applying ? "Advance applied" : "Advance received")
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  return <form className="drawer-form" onSubmit={(event) => void submit(event)} onChange={() => setError("")}>
    <div className="drawer-body">
      <Field label="Action"><select value={action} onChange={(event) => setAction(event.target.value)} disabled={busy}>
        <option value="receive">Receive an advance</option><option value="apply">Apply to an invoice</option>
      </select></Field>
      <div className="fields-two">
        <Field label="Customer"><select value={customer} onChange={(event) => setCustomer(event.target.value)} required disabled={busy}>
          {!customers.length && <option value="">Add a customer first</option>}
          {customers.map((party) => <option key={party.id} value={party.id}>{party.name}</option>)}
        </select></Field>
        <Field label={applying ? "Application date" : "Receipt date"}><input type="date" min="2017-07-01" max={day}
          value={date} onChange={(event) => setDate(event.target.value)} required disabled={busy} /></Field>
      </div>
      {applying ? <>
        {loadError && <Notice danger>{loadError}</Notice>}
        {!available && !loadError && customer && date && <p className="subtle" role="status">Loading advances and invoices…</p>}
        {available && <div className="fields-two" key={choiceKey}>
          <Field label="Available advance"><select name="advance" required disabled={busy || !available.advances.length}>
            {!available.advances.length && <option value="">No available advances</option>}
            {available.advances.map((advance) => <option key={advance.id} value={advance.id}>
              {dayLabel(advance.date)}{advance.reference ? ` · ${advance.reference}` : ""} · {money(advance.availablePaise)}
            </option>)}
          </select></Field>
          <Field label="Invoice"><select name="invoice" required disabled={busy || !available.invoices.length}>
            {!available.invoices.length && <option value="">No outstanding invoices</option>}
            {available.invoices.map((invoice) => <option key={invoice.documentId} value={invoice.documentId}>
              {invoice.documentReference} · {money(invoice.outstandingPaise)}
            </option>)}
          </select></Field>
        </div>}
      </> : <div className="fields-two">
        <Field label="Payment method"><select name="mode" disabled={busy}><option value="cash">Cash</option><option value="bank">Bank</option></select></Field>
        <Field label="Receipt reference" hint="Optional"><input name="reference" maxLength={120} disabled={busy} /></Field>
      </div>}
      <Field label="Amount (₹)"><input name="amount" key={action} inputMode="decimal" required disabled={busy} /></Field>
      {error && <Notice danger>{error}</Notice>}
    </div>
    <div className="drawer-actions">
      <Button onClick={onClose} disabled={busy}>Close</Button>
      <Button type="submit" variant="primary" disabled={busy || !customer || (applying && (!available?.advances.length || !available.invoices.length))}>
        {busy ? "Posting…" : applying ? "Apply advance" : "Record advance"}
      </Button>
    </div>
  </form>
}

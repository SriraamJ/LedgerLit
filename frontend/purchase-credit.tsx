import { useEffect, useState, type FormEvent } from "react"
import { Button, Field, Notice, Overlay } from "./components"
import { call, dayLabel, decimalUnits, errorText, money, quantity, today, type Outstanding, type RegisterRow } from "./data"

interface Credit {
  id: string; reference: string; noteDate: string; netPaise: number; totalPaise: number; stockCostPaise: number
  receivablePaise: number; remainingPaise: number
  tax: { cgstPaise: number; sgstPaise: number; utgstPaise: number; igstPaise: number }
}
type Input = { requestId: string; billId: string; reference: string; noteDate: string; reason: string
  lines: { position: number; quantityMilli: number }[] }

export function PurchaseCredits({ row, supplierId, onReturn, onSettled }: {
  row: RegisterRow; supplierId: string; onReturn?: () => void; onSettled: () => void
}) {
  const [notes, setNotes] = useState<Credit[] | null>(null)
  const [error, setError] = useState("")
  const [selected, setSelected] = useState<Credit | null>(null)
  const [revision, setRevision] = useState(0)
  useEffect(() => {
    let active = true
    call<Credit[]>("list_purchase_credits", { billId: row.id }).then(
      data => { if (active) setNotes(data) }, reason => { if (active) setError(errorText(reason)) },
    )
    return () => { active = false }
  }, [row.id, revision])
  return <section className="stack">
    <div className="inline-form"><h3>Supplier credit notes</h3>{onReturn && <Button onClick={onReturn}>Record purchase return</Button>}</div>
    {error && <Notice danger>{error}</Notice>}
    {notes?.length === 0 && <p className="subtle">No supplier credit notes recorded.</p>}
    {notes?.map(note => <div key={note.id} className="simple-row">
      <div><strong>{note.reference} · {dayLabel(note.noteDate)}</strong>
        <p className="subtle">{money(note.totalPaise)} credit{note.receivablePaise > 0 && ` · ${money(note.remainingPaise)} remaining`}</p>
      </div>
      {onReturn && note.remainingPaise > 0 && <Button onClick={() => setSelected(note)}>Settle credit</Button>}
    </div>)}
    {selected && <SupplierSettlement note={selected} supplierId={supplierId} onClose={() => setSelected(null)}
      onPosted={() => { setSelected(null); setRevision(value => value + 1); onSettled() }} />}
  </section>
}

function SupplierSettlement({ note, supplierId, onClose, onPosted }: {
  note: Credit; supplierId: string; onClose: () => void; onPosted: () => void
}) {
  const day = today()
  const [date, setDate] = useState(day)
  const [method, setMethod] = useState("bank")
  const [bills, setBills] = useState<Outstanding[] | null>(null)
  const [lookupError, setLookupError] = useState("")
  const [error, setError] = useState("")
  const [busy, setBusy] = useState(false)
  const [requestId] = useState(() => crypto.randomUUID())
  useEffect(() => {
    if (method !== "apply" || !date) return
    let active = true
    setBills(null)
    setLookupError("")
    call<Outstanding[]>("list_outstanding_documents", {
      direction: "supplier_payment", partyId: supplierId, asOf: date, limit: 100, offset: 0, allRows: true,
    }).then(data => { if (active) setBills(data.filter(row => !row.openingBalance)) },
      reason => { if (active) setLookupError(errorText(reason)) })
    return () => { active = false }
  }, [method, date, supplierId])

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    const form = new FormData(event.currentTarget)
    setBusy(true)
    setError("")
    try {
      await call("settle_supplier_credit", { input: {
        requestId, creditNoteId: note.id, date, amountPaise: decimalUnits(String(form.get("amount")).trim(), 2, "amount"),
        mode: method === "apply" ? null : method, targetBillId: method === "apply" ? form.get("bill") : null,
        reference: form.get("reference"), reason: form.get("reason"),
      } })
      onPosted()
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }
  return <Overlay title="Settle supplier credit" subtitle={`${note.reference} · ${money(note.remainingPaise)} remaining`} busy={busy} onClose={onClose}>
    <form className="drawer-form" onSubmit={event => void submit(event)}>
      <div className="drawer-body stack">
        <Field label="Settlement method"><select value={method} disabled={busy} onChange={event => setMethod(event.target.value)}>
          <option value="bank">Bank refund received</option><option value="cash">Cash refund received</option><option value="apply">Apply to supplier bill</option>
        </select></Field>
        <Field label="Settlement date"><input type="date" min={note.noteDate} max={day} value={date} required disabled={busy}
          onChange={event => setDate(event.target.value)} /></Field>
        {method === "apply" && <Field label="Supplier bill"><select name="bill" required disabled={busy || !bills?.length}>
          <option value="">{bills === null ? "Choose a bill" : bills.length ? "Choose a bill" : "No outstanding bills"}</option>
          {bills?.map(bill => <option key={bill.documentId} value={bill.documentId}>{bill.documentReference} · {money(bill.outstandingPaise)}</option>)}
        </select></Field>}
        <Field label="Amount (₹)"><input name="amount" inputMode="decimal" required disabled={busy} /></Field>
        <Field label="Reference"><input name="reference" maxLength={120} disabled={busy} /></Field>
        <Field label="Reason"><input name="reason" maxLength={1000} required disabled={busy} /></Field>
        {(error || method === "apply" && lookupError) && <Notice danger>{error || lookupError}</Notice>}
      </div>
      <div className="drawer-actions">
        <Button type="submit" variant="primary" disabled={busy || method === "apply" && !bills?.length}>
          {busy ? "Posting…" : method === "apply" ? "Apply credit" : "Record refund"}
        </Button>
      </div>
    </form>
  </Overlay>
}

export function PurchaseCreditForm({ row, lines, day, onClose, onPosted }: {
  row: RegisterRow; lines: Record<string, unknown>[]; day: string; onClose: () => void; onPosted: () => void
}) {
  const [requestId] = useState(() => crypto.randomUUID())
  const [review, setReview] = useState<{ input: Input; credit: Credit } | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    const form = new FormData(event.currentTarget)
    setBusy(true)
    setError("")
    try {
      if (review) {
        await call("record_purchase_credit", { input: review.input, reviewed: review.credit })
        onPosted()
      } else {
        const input = {
          requestId, billId: row.id, reference: String(form.get("reference")), noteDate: String(form.get("date")),
          reason: String(form.get("reason")), lines: lines.flatMap((_, i) => {
            const value = String(form.get(`quantity-${i}`) ?? "").trim()
            return value ? [{ position: i + 1, quantityMilli: decimalUnits(value, 3, "return quantity") }] : []
          }),
        }
        const credit = await call<Credit>("record_purchase_credit", { input, reviewed: null })
        setReview({ input, credit })
      }
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }
  return <Overlay title="Record purchase return" subtitle={row.reference} busy={busy} onClose={onClose}>
    <form className="drawer-form" onSubmit={(event) => void submit(event)}>
      <div className="drawer-body stack">
        <p className="subtle">Use the credit note issued by your supplier. Enter the quantities to remove from the original receiving location.</p>
        <fieldset disabled={busy || !!review} className="stack">
          <div className="fields-two">
            <Field label="Supplier credit note number"><input name="reference" required maxLength={120} /></Field>
            <Field label="Credit note date"><input name="date" type="date" min={row.date} max={day} defaultValue={day} required /></Field>
          </div>
          <Field label="Reason"><input name="reason" required maxLength={1000} /></Field>
          {lines.map((line, i) => <Field key={i} label={`Return quantity · ${line.productName ?? "Item"}`}
            hint={`Original quantity ${quantity(Number(line.quantityMilli))}`}>
            <input name={`quantity-${i}`} inputMode="decimal" />
          </Field>)}
        </fieldset>
        {review && <section className="stack">
          <h3>Compare with the supplier’s credit note</h3>
          <dl className="detail-grid">
            <div><dt>Net credit</dt><dd>{money(review.credit.netPaise)}</dd></div>
            <div><dt>GST credit</dt><dd>{money(review.credit.totalPaise - review.credit.netPaise)}</dd></div>
            <div><dt>Applied to original bill</dt><dd>{money(review.credit.totalPaise - review.credit.receivablePaise)}</dd></div>
            <div><dt>Credit due from supplier</dt><dd>{money(review.credit.receivablePaise)}</dd></div>
            <div><dt>Stock value removed</dt><dd>{money(review.credit.stockCostPaise)}</dd></div>
          </dl>
        </section>}
        {error && <Notice danger>{error}</Notice>}
      </div>
      <div className="drawer-actions">
        {review && <Button disabled={busy} onClick={() => { setReview(null); setError("") }}>Edit details</Button>}
        <Button type="submit" variant="primary" disabled={busy}>{busy ? "Working…" : review ? "Post supplier credit note" : "Review return"}</Button>
      </div>
    </form>
  </Overlay>
}

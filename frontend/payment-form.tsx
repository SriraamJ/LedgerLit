import { useEffect, useRef, useState, type FormEvent } from "react"
import { Button, Empty, Field, Notice } from "./components"
import { call, dayLabel, decimalUnits, errorText, money, type Outstanding, type RegisterRow, type Workspace } from "./data"
import { sampleOutstanding } from "./sample"

function readPaymentAmount(value: string) {
  if (!value.trim()) return 0
  try { return decimalUnits(value, 2, "payment amount") }
  catch { return NaN }
}

export type PaymentStart = { direction: "customer_receipt" | "supplier_payment"; partyId: string; documentId: string }

export function PaymentForm({ day, sample, workspace, finish, close, onBusy, onReceipt, initial }: {
  day: string; sample: boolean; workspace: Workspace; finish: (message: string, row?: RegisterRow) => void
  close: () => void; onBusy: (busy: boolean) => void; onReceipt?: (row: RegisterRow) => void; initial?: PaymentStart
}) {
  const [direction, setDirection] = useState<string>(initial?.direction ?? "customer_receipt")
  const [date, setDate] = useState(day)
  const [partyId, setPartyId] = useState(initial?.partyId ?? "")
  const [documents, setDocuments] = useState<Outstanding[]>([])
  const [allocations, setAllocations] = useState<Record<string, string>>({})
  const [loading, setLoading] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const [mode, setMode] = useState("bank")
  const [amount, setAmount] = useState("")
  const [cash, setCash] = useState("")
  const [bank, setBank] = useState("")
  const prefillDocument = useRef(initial?.documentId ?? null)
  const linkedDocument = useRef(initial?.documentId ?? null)
  const request = useRef({ payload: "", id: crypto.randomUUID(), bankId: crypto.randomUUID() })
  const parties = workspace.parties.filter(party => party.kind === (direction === "customer_receipt" ? "customer" : "supplier"))
  const party = parties.find(entry => entry.id === partyId)
  const cashPaise = readPaymentAmount(cash)
  const bankPaise = readPaymentAmount(bank)
  const paymentPaise = mode === "mixed" ? cashPaise + bankPaise : readPaymentAmount(amount)
  const allocated = documents.map(document => ({
    documentId: document.documentId, outstanding: document.outstandingPaise,
    amountPaise: readPaymentAmount(allocations[document.documentId] ?? ""),
  }))
  const allocatedPaise = allocated.reduce((sum, row) => sum + row.amountPaise, 0)
  const invalidAllocations = allocated.some(row => !Number.isSafeInteger(row.amountPaise) || row.amountPaise > row.outstanding)
  const selected = allocated.filter(row => row.amountPaise > 0)

  useEffect(() => {
    if (!date || !partyId) return
    if (sample) {
      setDocuments(sampleOutstanding.filter(item => item.partyId === partyId && item.documentDate <= date))
      return
    }
    let mounted = true
    setLoading(true)
    call<Outstanding[]>("list_outstanding_documents", { direction, asOf: date, partyId, limit: 200, offset: 0, allRows: true })
      .then(entries => {
        if (!mounted) return
        setDocuments(entries)
        if (!prefillDocument.current) return
        const document = entries.find(entry => entry.documentId === prefillDocument.current)
        prefillDocument.current = null
        if (!document) {
          linkedDocument.current = null
          setError("The selected bill is no longer outstanding. Choose another bill for this party.")
          return
        }
        const value = (document.outstandingPaise / 100).toFixed(2)
        setAmount(value)
        setAllocations({ [document.documentId]: value })
      }, reason => { if (mounted) setError(errorText(reason)) })
      .finally(() => { if (mounted) setLoading(false) })
    return () => { mounted = false }
  }, [date, direction, sample, partyId])

  function clearDocuments() {
    prefillDocument.current = null
    linkedDocument.current = null
    setDocuments([])
    setAllocations({})
    setLoading(false)
    setError("")
  }

  function syncLinkedAllocation(totalPaise: number) {
    const document = documents.find(entry => entry.documentId === linkedDocument.current)
    if (!document || !Number.isSafeInteger(totalPaise)) return
    const amount = Math.min(totalPaise, document.outstandingPaise)
    setAllocations({ [document.documentId]: amount > 0 ? (amount / 100).toFixed(2) : "" })
  }

  function allocateOldestFirst() {
    linkedDocument.current = null
    let remaining = paymentPaise
    const amounts: Record<string, string> = {}
    for (const document of documents.slice(0, 500)) {
      if (remaining <= 0) break
      const allocated = Math.min(remaining, document.outstandingPaise)
      amounts[document.documentId] = (allocated / 100).toFixed(2)
      remaining -= allocated
    }
    setAllocations(amounts)
    setError("")
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy || loading || !party) return
    const form = new FormData(event.currentTarget)
    setError("")
    if (!Number.isSafeInteger(paymentPaise) || paymentPaise <= 0 ||
        (mode === "mixed" && (cashPaise <= 0 || bankPaise <= 0))) {
      setError("Enter a positive payment amount for each selected method.")
      return
    }
    if (invalidAllocations || selected.length > 500) {
      setError("Allocate an amount within each outstanding balance, across up to 500 documents.")
      return
    }
    if (allocatedPaise !== paymentPaise) {
      setError("The allocated amounts must equal the payment total.")
      return
    }

    const reference = String(form.get("reference") ?? "").trim()
    const rows = selected.map(({ documentId, amountPaise }) => ({ documentId, amountPaise }))
    const payload = { direction, partyId, paymentDate: date, mode, reference: reference || null, allocations: rows }
    const signature = JSON.stringify([payload, cashPaise || 0, bankPaise || 0])
    if (request.current.payload !== signature) request.current = { payload: signature, id: crypto.randomUUID(), bankId: crypto.randomUUID() }
    const row: RegisterRow = { id: request.current.id, kind: "payment", reference: reference || "Customer receipt", date,
      party: party.name, totalPaise: paymentPaise }
    setBusy(true)
    onBusy(true)
    try {
      if (sample) finish("Sample payment recorded", row)
      else {
        if (mode === "mixed") await call("post_mixed_payment", { input: {
          cashRequestId: request.current.id, bankRequestId: request.current.bankId, direction,
          partyId, paymentDate: date, cashPaise, bankPaise, reference: payload.reference, allocations: rows,
        } })
        else await call("post_payment", { input: { requestId: request.current.id, ...payload } })
        finish("Payment recorded")
        if (direction === "customer_receipt") onReceipt?.(row)
      }
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false); onBusy(false) }
  }

  return <form className="drawer-form" onSubmit={event => void submit(event)}><div className="drawer-body">
    {sample && <Notice>Sample payments stay in this preview.</Notice>}
    {error && <Notice danger>{error}</Notice>}
    <div className="fields-two">
      <Field label="Payment type"><select value={direction} disabled={busy} onChange={event => {
        setDirection(event.target.value); setPartyId(""); clearDocuments()
      }}><option value="customer_receipt">Customer receipt</option><option value="supplier_payment">Supplier payment</option></select></Field>
      <Field label="Payment date"><input type="date" value={date} onChange={event => {
        const document = linkedDocument.current
        setDate(event.target.value)
        clearDocuments()
        linkedDocument.current = document
        prefillDocument.current = document
      }} required disabled={busy} /></Field>
      <Field label={direction === "customer_receipt" ? "Customer" : "Supplier"}><select value={partyId} required disabled={busy}
        onChange={event => { setPartyId(event.target.value); clearDocuments() }}><option value="">Choose a party</option>{parties.map(entry =>
          <option value={entry.id} key={entry.id}>{entry.name}{entry.gstin ? ` · ${entry.gstin}` : ""}</option>)}</select></Field>
      <Field label="Payment method"><select value={mode} disabled={busy} onChange={event => {
        const method = event.target.value
        setMode(method)
        syncLinkedAllocation(method === "mixed" ? cashPaise + bankPaise : readPaymentAmount(amount))
      }}>
        <option value="bank">Bank</option><option value="cash">Cash</option><option value="mixed">Mixed · Cash and bank</option>
      </select></Field>
      {mode === "mixed" ? <>
        <Field label="Cash amount (₹)"><input value={cash} onChange={event => {
          setCash(event.target.value)
          syncLinkedAllocation(readPaymentAmount(event.target.value) + bankPaise)
        }} required inputMode="decimal" disabled={busy} /></Field>
        <Field label="Bank amount (₹)"><input value={bank} onChange={event => {
          setBank(event.target.value)
          syncLinkedAllocation(cashPaise + readPaymentAmount(event.target.value))
        }} required inputMode="decimal" disabled={busy} /></Field>
      </> : <Field label="Payment amount (₹)"><input value={amount} onChange={event => {
        setAmount(event.target.value)
        syncLinkedAllocation(readPaymentAmount(event.target.value))
      }} required inputMode="decimal" disabled={busy} /></Field>}
      <Field label="Reference" hint="Optional"><input name="reference" maxLength={120} disabled={busy} /></Field>
    </div>
    {loading && <p role="status">Loading outstanding documents…</p>}
    {party && date && !loading && !documents.length && !error && <Empty title="No outstanding documents">Choose another party or payment date.</Empty>}
    {documents.length > 0 && <>
      <div className="line-heading"><h3>Allocate payment</h3>
        <Button onClick={allocateOldestFirst} disabled={busy || !Number.isSafeInteger(paymentPaise) || paymentPaise <= 0}>Allocate oldest first</Button>
      </div>
      {mode === "mixed" && <p className="subtle">Cash is applied first in the order shown, then bank.</p>}
      <div className="table-scroll"><table className="ledger-table"><thead><tr>
        <th scope="col">Document</th><th scope="col">Date</th><th scope="col" className="numeric">Outstanding</th><th scope="col">Apply amount (₹)</th><th scope="col" className="numeric">Balance after payment</th>
      </tr></thead><tbody>{documents.map((document, index) => {
        const applied = allocated[index].amountPaise
        return <tr key={document.documentId}><th scope="row">{document.documentReference}{document.openingBalance && <div className="subtle">Opening balance</div>}</th>
          <td className="nowrap">{dayLabel(document.documentDate)}{document.dueDate && <div className="subtle">Due {dayLabel(document.dueDate)}</div>}</td><td className="numeric">{money(document.outstandingPaise)}</td>
          <td><Field label={`Apply to ${document.documentReference}`}><input inputMode="decimal" disabled={busy} value={allocations[document.documentId] ?? ""}
            onChange={event => {
              linkedDocument.current = null
              setAllocations({ ...allocations, [document.documentId]: event.target.value })
            }} /></Field></td>
          <td className="numeric">{Number.isSafeInteger(applied) && applied <= document.outstandingPaise ? money(document.outstandingPaise - applied) : "—"}</td></tr>
      })}</tbody></table></div>
      <dl className="detail-grid">
        <div><dt>Allocated</dt><dd>{Number.isSafeInteger(allocatedPaise) ? money(allocatedPaise) : "—"}</dd></div>
        <div><dt>Unallocated</dt><dd>{Number.isSafeInteger(paymentPaise - allocatedPaise) ? money(paymentPaise - allocatedPaise) : "—"}</dd></div>
      </dl>
    </>}
  </div><div className="drawer-actions">
    <Button onClick={close} disabled={busy}>Cancel</Button>
    <Button type="submit" variant="primary" disabled={busy || loading || !documents.length}>{busy ? "Recording…" : "Record payment"}</Button>
  </div></form>
}

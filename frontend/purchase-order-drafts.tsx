import { useEffect, useState, type FormEvent } from "react"
import { Button, Empty, Field, Notice } from "./components"
import { call, dayLabel, decimalUnits, errorText } from "./data"
import { fixedReportValue } from "./report-export"

type Summary = { id: string; number: string; supplierName: string; locationName: string; createdOn: string; lineCount: number }
type Line = {
  productId: string; productName: string; uqc: string | null; quantityMilli: number
  unitPricePaise: number | null; suggestedOrderOn: string
}
type Draft = Summary & { revision: number; notes: string; lines: Line[] }
type EditableLine = Line & { quantityInput: string; priceInput: string }

export function PurchaseOrderDrafts({ createdIds, canWrite, onBusy }: {
  createdIds?: string[]; canWrite: boolean; onBusy: (busy: boolean) => void
}) {
  const [rows, setRows] = useState<Summary[]>()
  const [selected, setSelected] = useState<string | undefined>(createdIds?.length === 1 ? createdIds[0] : undefined)
  const [detail, setDetail] = useState<Draft>()
  const [revision, setRevision] = useState(0)
  const [error, setError] = useState("")
  const [notice, setNotice] = useState(createdIds?.length ? `Created ${createdIds.length} ${createdIds.length === 1 ? "draft purchase order" : "draft purchase orders"}.` : "")
  const [busy, setBusy] = useState(false)

  useEffect(() => {
    let active = true
    if (selected) {
      call<Draft>("get_purchase_order_draft", { id: selected }).then(
        next => { if (active) setDetail(next) }, reason => { if (active) setError(errorText(reason)) },
      )
    } else {
      call<Summary[]>("list_purchase_order_drafts").then(
        next => { if (active) setRows(next) }, reason => { if (active) setError(errorText(reason)) },
      )
    }
    return () => { active = false }
  }, [selected, revision])

  function open(id?: string) {
    setError(""); setDetail(undefined); setSelected(id)
    if (!id) setRows(undefined)
  }

  const draft = detail?.id === selected ? detail : undefined
  return <div className="drawer-body stack">
    {notice && <Notice>{notice}</Notice>}
    {error && <Notice danger>{error}</Notice>}
    {selected ? <>
      <div className="page-actions"><Button disabled={busy} onClick={() => open()}>All draft purchase orders</Button></div>
      {draft ? <PurchaseOrderEditor key={`${draft.id}/${draft.revision}`} draft={draft} canWrite={canWrite}
        onSave={order => { setDetail(order); setNotice("Draft purchase order saved.") }}
        onReload={() => { setDetail(undefined); setError(""); setRevision(value => value + 1) }}
        onDiscard={() => { setNotice("Draft purchase order discarded."); open() }}
        onBusy={value => { setBusy(value); onBusy(value) }} /> : !error && <p role="status">Loading draft purchase order…</p>}
    </> : rows ? rows.length ? <div className="table-scroll"><table className="ledger-table">
      <thead><tr><th scope="col">Draft</th><th scope="col">Supplier</th><th scope="col">Warehouse</th>
        <th scope="col">Created</th><th scope="col" className="numeric">Items</th></tr></thead>
      <tbody>{rows.map(row => <tr key={row.id}>
        <td><button className="document-link" onClick={() => { setNotice(""); open(row.id) }}>{row.number}</button></td>
        <td>{row.supplierName}</td><td>{row.locationName}</td><td>{dayLabel(row.createdOn)}</td>
        <td className="numeric">{row.lineCount}</td>
      </tr>)}</tbody>
    </table></div> : <Empty title="No draft purchase orders">Select reorder suggestions in the warehouse reorder planner to create a draft.</Empty>
    : !error && <p role="status">Loading draft purchase orders…</p>}
  </div>
}

function PurchaseOrderEditor({ draft, canWrite, onSave, onDiscard, onReload, onBusy }: {
  draft: Draft; canWrite: boolean; onSave: (draft: Draft) => void; onDiscard: () => void; onReload: () => void; onBusy: (busy: boolean) => void
}) {
  const [lines, setLines] = useState<EditableLine[]>(() => draft.lines.map(line => ({
    ...line, quantityInput: fixedReportValue(line.quantityMilli, "milli"),
    priceInput: line.unitPricePaise == null ? "" : fixedReportValue(line.unitPricePaise, "paise"),
  })))
  const [notes, setNotes] = useState(draft.notes)
  const [busy, setBusy] = useState(false)
  const [confirmDiscard, setConfirmDiscard] = useState(false)
  const [error, setError] = useState("")
  function change(productId: string, field: "quantityInput" | "priceInput", value: string) {
    setLines(current => current.map(line => line.productId === productId ? { ...line, [field]: value } : line))
  }
  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!canWrite || busy) return
    setBusy(true); setError("")
    onBusy(true)
    try {
      const updates = lines.map(line => ({
        productId: line.productId, quantityMilli: decimalUnits(line.quantityInput, 3, "quantity"),
        unitPricePaise: line.priceInput.trim() ? decimalUnits(line.priceInput, 2, "unit price") : null,
      }))
      const order = await call<Draft>("update_purchase_order_draft", {
        input: { id: draft.id, revision: draft.revision, notes, lines: updates },
      })
      onSave(order)
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false); onBusy(false) }
  }
  async function discard() {
    if (!canWrite || busy) return
    setBusy(true); setError("")
    onBusy(true)
    try {
      await call("discard_purchase_order_draft", { id: draft.id, revision: draft.revision })
      onDiscard()
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false); onBusy(false) }
  }
  return <form className="stack" onSubmit={event => void save(event)}>
    <h3>{draft.number}</h3>
    <dl className="detail-grid">
      <div><dt>Supplier</dt><dd>{draft.supplierName}</dd></div>
      <div><dt>Warehouse</dt><dd>{draft.locationName}</dd></div>
      <div><dt>Created</dt><dd>{dayLabel(draft.createdOn)}</dd></div>
    </dl>
    <p className="subtle">Drafts are for purchase planning. Unit prices exclude GST, and prefilled prices come from the selected supplier’s latest posted bill for the item.</p>
    <div className="table-scroll"><table className="ledger-table">
      <thead><tr><th scope="col">Item</th><th scope="col">Suggested order date</th><th scope="col">Quantity</th>
        <th scope="col">Unit price (₹)</th>{canWrite && <th scope="col">Actions</th>}</tr></thead>
      <tbody>{lines.map(line => <tr key={line.productId}>
        <td><strong>{line.productName}</strong>{line.uqc && <div className="subtle">{line.uqc}</div>}</td>
        <td>{dayLabel(line.suggestedOrderOn)}</td>
        <td><input aria-label={`Quantity for ${line.productName}`} type="number" step="0.001" min="0.001" required
          value={line.quantityInput} onChange={event => change(line.productId, "quantityInput", event.target.value)} disabled={busy || !canWrite} /></td>
        <td><input aria-label={`Unit price for ${line.productName}`} type="number" step="0.01" min="0"
          value={line.priceInput} onChange={event => change(line.productId, "priceInput", event.target.value)} disabled={busy || !canWrite} /></td>
        {canWrite && <td><Button disabled={busy || lines.length === 1} aria-label={`Remove ${line.productName}`}
          onClick={() => setLines(current => current.filter(item => item.productId !== line.productId))}>Remove</Button></td>}
      </tr>)}</tbody>
    </table></div>
    <Field label="Order notes"><textarea value={notes} onChange={event => setNotes(event.target.value)} disabled={busy || !canWrite} maxLength={2000} /></Field>
    {error && <Notice danger>{error}</Notice>}
    {canWrite && <div className="page-actions">
      <Button type="submit" variant="primary" disabled={busy}>Save draft</Button>
      {error && <Button disabled={busy} onClick={onReload}>Reload saved draft</Button>}
      {confirmDiscard ? <>
        <Button variant="danger" disabled={busy} onClick={() => void discard()}>Confirm discard</Button>
        <Button disabled={busy} onClick={() => setConfirmDiscard(false)}>Keep draft</Button>
      </> : <Button disabled={busy} onClick={() => setConfirmDiscard(true)}>Discard draft</Button>}
    </div>}
  </form>
}

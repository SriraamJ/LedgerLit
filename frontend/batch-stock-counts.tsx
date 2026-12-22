import { useEffect, useRef, useState, type FormEvent } from "react"
import { Button, Empty, Field, Notice } from "./components"
import { call, dayLabel, decimalUnits, errorText, money, quantity, type StockLocation } from "./data"
import { fixedReportValue } from "./report-export"

export type BatchStart = { locationId: string | null; batchId: string }
type AdjustmentKind = "count" | "expired" | "damaged"
type BatchState = { quantityMilli: number; valuePaise: number; lastMovementId: string | null }
type Batch = {
  batchId: string; productName: string; uqc: string | null; supplierBatchNumber: string | null; expiryDate: string | null
  supplierName: string; purchaseReference: string; receiptNumber: number; state: BatchState
}
type Listing = { asOf: string; batches: Batch[] }
type Edit = { adjustmentId: string; batchId: string; expected: BatchState; kind: AdjustmentKind; quantity: string; cost: string }
type Input = { requestId: string; locationId: string | null; rows: {
  adjustmentId: string; batchId: string; expected: BatchState; kind: AdjustmentKind; quantityMilli: number; unitCostPaise: number | null
}[] }
type Review = {
  id: string; date: string; matchedCount: number; valueChangePaise: number
  rows: { batchId: string; kind: AdjustmentKind; adjustment: {
    id: string; countBeforeMilli: number; countedMilli: number; valueChangePaise: number
  } }[]
}

const labels = { count: "Physical count", expired: "Expired write-off", damaged: "Damaged write-off" }
const signed = (amount: number) => `${amount > 0 ? "+" : ""}${quantity(amount)}`
const name = (batch: Batch) => batch.supplierBatchNumber || `Receipt lot ${batch.receiptNumber}`
const expired = (batch: Batch, day: string) => !!batch.expiryDate && batch.expiryDate < day

function averageCost(batch: Batch) {
  if (!batch.state.quantityMilli) return ""
  const units = BigInt(batch.state.quantityMilli)
  const cost = Number((BigInt(batch.state.valuePaise) * 1000n + units / 2n) / units)
  return Number.isSafeInteger(cost) ? fixedReportValue(cost, "paise") : ""
}

export function BatchStockCounts({ locations, initial, canWrite, onBusy, onPosted }: {
  locations: StockLocation[]; initial?: BatchStart; canWrite: boolean; onBusy: (busy: boolean) => void; onPosted: () => void
}) {
  const [location, setLocation] = useState(initial?.locationId ?? "")
  const [includeEmpty, setIncludeEmpty] = useState(false)
  const [revision, setRevision] = useState(0)
  const [search, setSearch] = useState("")
  const [listing, setListing] = useState<Listing>()
  const [edits, setEdits] = useState<Record<string, Edit>>({})
  const [review, setReview] = useState<{ input: Input; result: Review }>()
  const [posted, setPosted] = useState<Review>()
  const [error, setError] = useState("")
  const [busy, setBusy] = useState(false)
  const [refreshMessage, setRefreshMessage] = useState("")
  const initialBatch = useRef(initial?.batchId)
  const request = useRef<{ key: string; id: string } | null>(null)
  const entries = Object.values(edits)
  const results = new Map((listing?.batches ?? []).map(batch => [batch.batchId, batch]))
  const query = search.trim().toLowerCase()
  const rows = (listing?.batches ?? []).filter(batch =>
    !query || [batch.productName, batch.supplierBatchNumber, batch.purchaseReference, batch.supplierName]
      .some(value => value?.toLowerCase().includes(query)))

  useEffect(() => {
    let active = true
    call<Listing>("list_warehouse_batches", { locationId: location || null, includeEmpty }).then(
      data => {
        if (!active) return
        setListing(data)
        const byId = new Map(data.batches.map(batch => [batch.batchId, batch.state]))
        setEdits(previous => Object.fromEntries(Object.entries(previous).filter(([id, edit]) => {
          const current = byId.get(id)
          return current?.quantityMilli === edit.expected.quantityMilli && current.valuePaise === edit.expected.valuePaise
            && current.lastMovementId === edit.expected.lastMovementId
        })))
        const target = data.batches.find(batch => batch.batchId === initialBatch.current)
        initialBatch.current = undefined
        if (target && canWrite) {
          const kind = expired(target, data.asOf) ? "expired" : "count"
          const adjustmentId = crypto.randomUUID()
          setSearch(target.supplierBatchNumber ?? target.purchaseReference)
          setEdits(previous => ({ ...previous, [target.batchId]: {
            batchId: target.batchId, expected: target.state, adjustmentId, kind, quantity: "", cost: "",
          } }))
        }
      },
      reason => { if (active) setError(errorText(reason)) },
    )
    return () => { active = false }
  }, [location, includeEmpty, revision, canWrite])

  function reload(keepEntries: boolean) {
    setListing(undefined); setReview(undefined); setError("")
    setRefreshMessage(keepEntries ? "Balances refreshed. Re-enter adjustments for batches whose stock changed." : "")
    if (!keepEntries) { setEdits({}); request.current = null }
    setRevision(value => value + 1)
  }

  function choose(batch: Batch, kind: "" | AdjustmentKind) {
    setError(""); setPosted(undefined); setRefreshMessage("")
    const adjustmentId = crypto.randomUUID()
    setEdits(previous => {
      const next = { ...previous }
      if (kind) next[batch.batchId] = {
        adjustmentId, batchId: batch.batchId, expected: batch.state, kind, quantity: "", cost: "",
      }
      else delete next[batch.batchId]
      return next
    })
  }

  function quantityFor(edit: Edit) {
    if (!edit.quantity.trim()) return null
    try { return decimalUnits(edit.quantity, 3, "quantity") }
    catch { return null }
  }

  function change(batch: Batch, field: "quantity" | "cost", value: string) {
    setError("")
    setEdits(previous => {
      const edit = { ...previous[batch.batchId], [field]: value }
      const entered = quantityFor(edit)
      if (field === "quantity" && edit.kind === "count" && entered !== null && entered > batch.state.quantityMilli && !edit.cost) {
        edit.cost = averageCost(batch)
      }
      return { ...previous, [batch.batchId]: edit }
    })
  }

  async function prepare(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy || !canWrite || !entries.length || !listing) return
    setBusy(true); onBusy(true); setError(""); setPosted(undefined); setRefreshMessage("")
    try {
      const lines = entries.map(edit => {
        const amount = decimalUnits(edit.quantity, 3, edit.kind === "count" ? "counted quantity" : "write-off quantity")
        return {
          adjustmentId: edit.adjustmentId, batchId: edit.batchId, expected: edit.expected, kind: edit.kind,
          quantityMilli: amount, unitCostPaise: edit.kind === "count" && amount > edit.expected.quantityMilli
            ? decimalUnits(edit.cost, 2, "unit cost for excess stock") : null,
        }
      })
      const base = { locationId: location || null, rows: lines }
      const key = JSON.stringify(base)
      if (request.current?.key !== key) request.current = { key, id: crypto.randomUUID() }
      const input = { ...base, requestId: request.current.id }
      const result = await call<Review>("record_batch_adjustments", { input, reviewed: null })
      setReview({ input, result })
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false); onBusy(false) }
  }

  async function post() {
    if (!review || busy || !canWrite) return
    setBusy(true); onBusy(true); setError("")
    try {
      const result = await call<Review>("record_batch_adjustments", { input: review.input, reviewed: review.result })
      reload(false)
      setPosted(result)
      onPosted()
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false); onBusy(false) }
  }

  return <div className="drawer-body stack">
    {posted && <Notice>{posted.rows.length ? `Posted ${posted.rows.length} batch ${posted.rows.length === 1 ? "adjustment" : "adjustments"}.` : "Batch count recorded."}</Notice>}
    {error && <Notice danger>{error}</Notice>}
    {refreshMessage && listing && <Notice>{refreshMessage}</Notice>}
    {review ? <>
      <h3>Review batch adjustments</h3>
      <dl className="detail-grid">
        <div><dt>Warehouse</dt><dd>{locations.find(item => (item.id ?? "") === location)?.name ?? "Main"}</dd></div>
        <div><dt>Posting date</dt><dd>{dayLabel(review.result.date)}</dd></div>
        <div><dt>Net inventory value change</dt><dd>{money(review.result.valueChangePaise)}</dd></div>
      </dl>
      {review.result.matchedCount > 0 && <p className="subtle">{review.result.matchedCount} counted {review.result.matchedCount === 1 ? "batch matches" : "batches match"} the books.</p>}
      {!!review.result.rows.length && <div className="table-scroll"><table className="ledger-table">
        <thead><tr><th scope="col">Item / batch</th><th scope="col">Adjustment</th><th scope="col" className="numeric">In books</th>
          <th scope="col" className="numeric">After adjustment</th><th scope="col" className="numeric">Quantity change</th><th scope="col" className="numeric">Value change</th></tr></thead>
        <tbody>{review.result.rows.map(row => {
          const batch = results.get(row.batchId)
          const effect = row.adjustment.countedMilli - row.adjustment.countBeforeMilli
          return <tr key={row.batchId}>
            <td><strong>{batch?.productName}</strong>{batch && <div className="subtle">{name(batch)} · {batch.purchaseReference}</div>}</td>
            <td>{row.kind === "count" ? (effect > 0 ? "Count excess" : "Count shortage") : labels[row.kind]}</td>
            <td className="numeric">{quantity(row.adjustment.countBeforeMilli)}</td>
            <td className="numeric">{quantity(row.adjustment.countedMilli)}</td>
            <td className="numeric">{signed(effect)}</td>
            <td className="numeric">{money(row.adjustment.valueChangePaise)}</td>
          </tr>
        })}</tbody>
      </table></div>}
      <div className="page-actions">
        <Button disabled={busy} onClick={() => { setReview(undefined); setError("") }}>Back to entries</Button>
        {error && <Button disabled={busy} onClick={() => reload(true)}>Refresh batch balances</Button>}
        <Button variant="primary" disabled={busy} onClick={() => void post()}>
          {review.result.rows.length ? "Post batch adjustments" : "Record batch count"}
        </Button>
      </div>
    </> : <form className="stack" onSubmit={event => void prepare(event)}>
      <div className="fields-two">
        <Field label="Warehouse"><select value={location} disabled={busy || entries.length > 0} onChange={event => {
          setLocation(event.target.value); setListing(undefined); setSearch(""); setPosted(undefined); setError("")
        }}>
          {locations.map(item => <option key={item.id ?? "main"} value={item.id ?? ""}>{item.name}</option>)}
        </select></Field>
        <Field label="Find item or batch"><input value={search} onChange={event => setSearch(event.target.value)} /></Field>
      </div>
      <label className="check-field"><input type="checkbox" checked={includeEmpty} disabled={busy || entries.length > 0}
        onChange={event => { setListing(undefined); setIncludeEmpty(event.target.checked); setError("") }} />Include depleted batches</label>
      <p className="subtle">Batches are grouped by their original purchase receipt. For a count, enter the physical quantity. For a write-off, enter the quantity to remove.</p>
      {!listing && !error && <p role="status">Loading warehouse batches…</p>}
      {listing && (rows.length ? <div className="table-scroll"><table className="ledger-table">
        <thead><tr><th scope="col">Item / batch</th><th scope="col">Expiry</th><th scope="col" className="numeric">In books</th>
          {canWrite && <><th scope="col">Adjustment</th><th scope="col">Quantity</th><th scope="col">Unit cost for excess (₹)</th></>}</tr></thead>
        <tbody>{rows.map(batch => {
          const edit = edits[batch.batchId]
          const entered = edit ? quantityFor(edit) : null
          const excess = edit?.kind === "count" && entered !== null && entered > batch.state.quantityMilli
          const itemLabel = `${batch.productName} ${name(batch)} ${batch.purchaseReference}`
          return <tr key={batch.batchId}>
            <td><strong>{batch.productName}</strong><div>{name(batch)}{batch.supplierBatchNumber ? ` · Lot ${batch.receiptNumber}` : ""}</div>
              <div className="subtle">{batch.purchaseReference} · {batch.supplierName}</div></td>
            <td>{batch.expiryDate ? dayLabel(batch.expiryDate) : "Undated"}{expired(batch, listing.asOf) && <div className="low-stock-label">Expired</div>}</td>
            <td className="numeric">{quantity(batch.state.quantityMilli)} {batch.uqc}<div className="subtle">{money(batch.state.valuePaise)}</div></td>
            {canWrite && <>
              <td><select aria-label={`Adjustment for ${itemLabel}`} value={edit?.kind ?? ""} disabled={busy}
                onChange={event => choose(batch, event.target.value as "" | AdjustmentKind)}>
                <option value="">Select</option>
                <option value="count">Physical count</option>
                {batch.state.quantityMilli > 0 && <>
                  {expired(batch, listing.asOf) && <option value="expired">Expired write-off</option>}
                  <option value="damaged">Damaged write-off</option>
                </>}
              </select></td>
              <td>{edit && <input aria-label={`${edit.kind === "count" ? "Counted" : "Write-off"} quantity for ${itemLabel}`}
                type="number" step="0.001" min={edit.kind === "count" ? "0" : "0.001"}
                max={edit.kind === "count" ? undefined : fixedReportValue(batch.state.quantityMilli, "milli")}
                required value={edit.quantity} disabled={busy} onChange={event => change(batch, "quantity", event.target.value)} />}</td>
              <td>{excess && <input aria-label={`Unit cost for ${itemLabel}`} type="number" min="0" step="0.01"
                required value={edit.cost} disabled={busy} onChange={event => change(batch, "cost", event.target.value)} />}</td>
            </>}
          </tr>
        })}</tbody>
      </table></div> : <Empty title="No recorded batches match this view" />)}
      <div className="page-actions">
        <Button disabled={busy || !listing} onClick={() => reload(true)}>Refresh batch balances</Button>
        {!!entries.length && <Button disabled={busy} onClick={() => {
          setEdits({}); setError(""); setRefreshMessage(""); request.current = null
        }}>Clear entries</Button>}
        {canWrite && <Button type="submit" variant="primary" disabled={busy || !listing || !entries.length || entries.some(edit => quantityFor(edit) === null)}>
          Review batch adjustments
        </Button>}
      </div>
    </form>}
  </div>
}

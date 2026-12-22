import { useState } from "react"
import { Button, Notice } from "./components"
import { call, dayLabel, decimalUnits, errorText, quantity } from "./data"

export type StockPickInput = {
  date: string; locationId: string | null; salesOrderId: string | null
  lines: { productId: string; quantityMilli: number }[]
}
type Pick = { lotId: string; lotNumber: number; supplierBatchNumber: string | null; expiryDate: string | null; quantityMilli: number }
type Suggested = { availableMilli: number; requestedMilli: number; expiredMilli: number; picks: Pick[] }
type Result = { key: string; rows: Suggested[] }

export function stockPickInput(date: string, locationId: string, lines: { productId: string; quantity: string }[], salesOrderId?: string): StockPickInput | null {
  if (!date || !lines.length || lines.some(line => !line.productId)) return null
  try {
    const items = lines.map(line => ({
      productId: line.productId, quantityMilli: decimalUnits(line.quantity, 3, "quantity"),
    }))
    return items.some(line => line.quantityMilli <= 0) ? null : { date, locationId: locationId || null, salesOrderId: salesOrderId ?? null, lines: items }
  } catch { return null }
}

export function useStockPicking(input: StockPickInput | null) {
  const key = input ? JSON.stringify(input) : ""
  const [result, setResult] = useState<Result>()
  const [accepted, setAccepted] = useState<Result>()
  const [pending, setPending] = useState(false)
  const [failure, setFailure] = useState<{ key: string; message: string }>()
  const current = result?.key === key ? result : undefined
  const chosen = accepted && accepted === current
  const needsReview = !!accepted && !chosen
  const error = failure?.key === key ? failure.message : ""
  const canAccept = current?.rows.every(row => row.picks.reduce((sum, pick) => sum + pick.quantityMilli, 0) === row.requestedMilli) ?? false

  async function suggest() {
    if (!input || pending) return
    setPending(true); setFailure(undefined)
    try { setResult({ key, rows: await call<Suggested[]>("suggest_stock_picks", { input }) }) }
    catch (reason) { setResult(undefined); setFailure({ key, message: errorText(reason) }) }
    finally { setPending(false) }
  }

  return {
    picks: chosen && current ? current.rows.map(row => row.picks.map(({ lotId, quantityMilli }) => ({ lotId, quantityMilli }))) : undefined,
    needsReview, chosen: !!chosen, canAccept, pending, error, rows: current?.rows, available: !!input,
    suggest, accept: () => { if (canAccept) setAccepted(current) }, clear: () => setAccepted(undefined),
    invalidate: () => setResult(undefined),
  }
}

export function StockPicking({ picking, productNames, busy }: {
  picking: ReturnType<typeof useStockPicking>; productNames: string[]; busy: boolean
}) {
  return <section className="panel panel-body stack" aria-label="Batch picking">
    <div className="simple-row"><h3>Batch picking</h3>
      <Button disabled={busy || picking.pending || !picking.available} onClick={() => void picking.suggest()}>
        {picking.pending ? "Finding batches…" : picking.rows ? "Refresh suggestions" : "Suggest expiry picks"}
      </Button>
    </div>
    {picking.needsReview && <Notice>Review and accept the batch picks again, or switch to standard FIFO.</Notice>}
    {picking.error && <Notice danger>{picking.error}</Notice>}
    {picking.rows && <>
      <p className="subtle">Dated stock is suggested in expiry order, followed by undated stock. Expired stock is excluded from suggestions.</p>
      <div className="table-scroll"><table className="ledger-table">
        <thead><tr><th scope="col">Item</th><th scope="col">Batch / lot</th><th scope="col">Expiry</th><th scope="col" className="numeric">Pick quantity</th></tr></thead>
        <tbody>{picking.rows.flatMap((row, index) => {
          const missing = row.requestedMilli - row.picks.reduce((sum, pick) => sum + pick.quantityMilli, 0)
          return [
            ...row.picks.map(pick => <tr key={`${index}/${pick.lotId}`}>
              <td>{productNames[index]}</td>
              <td>{pick.supplierBatchNumber ?? `Lot ${pick.lotNumber}`}{pick.supplierBatchNumber && <div className="subtle">Lot {pick.lotNumber}</div>}</td>
              <td>{pick.expiryDate ? dayLabel(pick.expiryDate) : "Undated"}</td><td className="numeric">{quantity(pick.quantityMilli)}</td>
            </tr>),
            ...(missing > 0 ? [<tr key={`${index}/short`}>
              <td>{productNames[index]}</td><td colSpan={3}>Short by {quantity(missing)} after expiry and reservation checks.
                {row.expiredMilli > 0 && ` Expired stock on hand: ${quantity(row.expiredMilli)}.`}</td>
            </tr>] : []),
          ]
        })}</tbody>
      </table></div>
    </>}
    {(picking.rows || picking.needsReview) && <div className="page-actions">
      {picking.chosen ? <span role="status">Suggested picks selected</span>
        : <Button disabled={busy || picking.pending || !picking.canAccept} onClick={picking.accept}>Use suggested picks</Button>}
      {(picking.chosen || picking.needsReview) && <Button disabled={busy} onClick={picking.clear}>Use standard FIFO</Button>}
    </div>}
  </section>
}

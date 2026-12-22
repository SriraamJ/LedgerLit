import { useEffect, useRef, useState, type FormEvent } from "react"
import { Button, Empty, Field, Notice } from "./components"
import { call, dayLabel, decimalUnits, errorText, money, quantity, type Product, type StockLocation } from "./data"
import { ReportExport, type ExportReport, type ReportContext } from "./report-export"
import { StockPicking, stockPickInput, useStockPicking } from "./stock-picking"

type StockEntry = {
  date: string; kind: string; reference: string | null; reason: string | null
  quantityMilli: number; valuePaise: number; balanceMilli: number; balancePaise: number; locationName: string
}
const stockLabels: Record<string, string> = {
  opening_stock: "Opening stock", sales_invoice: "Sales invoice", purchase_bill: "Purchase bill",
  purchase_credit_note: "Purchase return",
  purchase_bill_cancellation: "Purchase bill cancellation",
  sales_invoice_cancellation: "Invoice cancellation",
  sales_credit_note: "Goods return", stock_adjustment: "Stock adjustment", stock_transfer: "Stock transfer",
}

type StockLevel = { locationId: string | null; quantityMilli: number; valuePaise: number; onHandMilli: number; reservedMilli: number; availableMilli: number }
type StockFormProps = {
  stock: Product; locations: StockLocation[]; day: string; busy: boolean
  setBusy: (busy: boolean) => void; onBack: () => void; onPosted: () => void
}

function useStockLevels(productId: string) {
  const [levels, setLevels] = useState<StockLevel[] | null>(null)
  const [error, setError] = useState("")
  useEffect(() => {
    let active = true
    setLevels(null)
    setError("")
    const refresh = () => {
      call<StockLevel[]>("stock_levels", { productId }).then(
        rows => { if (active) { setLevels(rows); setError("") } },
        reason => { if (active) setError(errorText(reason)) },
      )
    }
    refresh()
    const timer = window.setInterval(refresh, 60_000)
    return () => { active = false; window.clearInterval(timer) }
  }, [productId])
  return { levels, error }
}

function LocationOptions({ locations }: { locations: StockLocation[] }) {
  return <>{locations.map((location) => <option key={location.id ?? ""} value={location.id ?? ""}>{location.name}</option>)}</>
}

export function StockByLocation({ productId, locations }: { productId: string; locations: StockLocation[] }) {
  const { levels, error } = useStockLevels(productId)
  if (error) return <Notice danger>{error}</Notice>
  if (!levels) return <p className="subtle" role="status">Loading stock balances…</p>
  return <section className="stack">
    <h3>Stock by location</h3>
    <div className="table-scroll detail-table"><table className="ledger-table"><thead><tr>
      <th scope="col">Warehouse</th><th scope="col" className="numeric">On hand</th><th scope="col" className="numeric">Reserved</th>
      <th scope="col" className="numeric">Available</th><th scope="col" className="numeric">Stock value</th>
    </tr></thead><tbody>{locations.map((location) => {
      const level = levels.find((row) => row.locationId === location.id)
      return <tr key={location.id ?? ""}><td>{location.name}</td><td className="numeric">{quantity(level?.onHandMilli ?? 0)}</td>
        <td className="numeric">{quantity(level?.reservedMilli ?? 0)}</td><td className="numeric">{quantity(level?.availableMilli ?? 0)}</td>
        <td className="numeric">{money(level?.valuePaise ?? 0)}</td></tr>
    })}</tbody></table></div>
  </section>
}

export function StockLedger({ productId, itemName, context }: { productId: string; itemName: string; context: ReportContext }) {
  const [offset, setOffset] = useState(0)
  const [rows, setRows] = useState<StockEntry[] | null>(null)
  const [error, setError] = useState("")
  useEffect(() => {
    let active = true
    setRows(null)
    setError("")
    call<StockEntry[]>("stock_ledger", { productId, offset })
      .then((entries) => { if (active) setRows(entries) }, (reason) => { if (active) setError(errorText(reason)) })
    return () => { active = false }
  }, [productId, offset])
  if (error) return <Notice danger>{error}</Notice>
  if (!rows) return <p className="subtle" role="status">Loading stock ledger…</p>
  async function load(): Promise<ExportReport> {
    const entries = await call<StockEntry[]>("stock_ledger", { productId, offset: 0, allRows: true })
    return {
      ...context, id: "stock-ledger", title: "Stock ledger", details: { Item: itemName },
      columns: [["date", "Date"], ["kind", "Movement"], ["reference", "Reference"], ["reason", "Reason"],
        ["locationName", "Location"], ["quantityMilli", "Change", "milli"], ["valuePaise", "Value change (INR)", "paise"],
        ["balanceMilli", "In location", "milli"], ["balancePaise", "Location value (INR)", "paise"]],
      rows: entries.map((row) => [row.date, stockLabels[row.kind] ?? row.kind, row.reference, row.reason,
        row.locationName, row.quantityMilli, row.valuePaise, row.balanceMilli, row.balancePaise]),
    }
  }
  return <section className="stack">
    <div className="simple-row"><h3>Stock ledger</h3><ReportExport load={load} /></div>
    {!rows.length ? <Empty title="No stock movements" action={offset ? <Button onClick={() => setOffset(0)}>Back to first page</Button> : undefined} /> :
      <div className="table-scroll detail-table"><table className="ledger-table"><thead><tr>
        <th scope="col">Date</th><th scope="col">Movement</th><th scope="col">Location</th><th scope="col" className="numeric">Change</th>
        <th scope="col" className="numeric">Value change</th><th scope="col" className="numeric">In location</th>
      </tr></thead><tbody>{rows.slice(0, 100).map((row, index) => <tr key={index}>
        <td className="nowrap">{dayLabel(row.date)}</td><td>{stockLabels[row.kind] ?? "Stock movement"}{row.reference && <div className="subtle">{row.reference}</div>}
          {row.reason && <div className="subtle">{row.reason}</div>}</td>
        <td>{row.locationName}</td><td className="numeric">{row.quantityMilli > 0 ? "+" : ""}{quantity(row.quantityMilli)}</td>
        <td className="numeric">{money(row.valuePaise)}</td><td className="numeric amount">{quantity(row.balanceMilli)}</td>
      </tr>)}</tbody></table></div>}
    {(offset > 0 || rows.length > 100) && <div className="page-actions">
      <Button disabled={offset === 0} onClick={() => setOffset(offset - 100)}>Previous</Button>
      <Button disabled={rows.length <= 100} onClick={() => setOffset(offset + 100)}>Next</Button>
    </div>}
  </section>
}

type StockCount = {
  requestId: string; productId: string; date: string; countedMilli: number; unitCostPaise: number | null; reason: string
  locationId: string | null
}
type StockReview = {
  id: string; countBeforeMilli: number; countedMilli: number
  valueBeforePaise: number; valueChangePaise: number; valueAfterPaise: number
}

export function StockCountForm({ stock, locations, day, busy, setBusy, onBack, onPosted, adjustment }: StockFormProps & { adjustment?: "add" | "subtract" }) {
  const [locationId, setLocationId] = useState("")
  const { levels, error: levelsError } = useStockLevels(stock.id)
  const [count, setCount] = useState("")
  const [review, setReview] = useState<{ input: StockCount; result: StockReview } | null>(null)
  const [error, setError] = useState("")
  const level = levels?.find((row) => row.locationId === (locationId || null))
  const current = level?.quantityMilli ?? 0
  const addsStock = adjustment === "add" || (!adjustment && levels !== null && Number(count) * 1000 > current)
  async function run(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy || review || !levels) return
    const form = new FormData(event.currentTarget)
    const field = (name: string) => String(form.get(name) ?? "").trim()
    setBusy(true)
    setError("")
    try {
      const amount = decimalUnits(count, 3, "quantity")
      const countedMilli = adjustment === "add" ? current + amount : adjustment === "subtract" ? current - amount : amount
      if (adjustment && (amount <= 0 || !Number.isSafeInteger(countedMilli) || countedMilli < 0)) throw new Error("Enter a positive adjustment within the available stock.")
      const input: StockCount = {
        requestId: crypto.randomUUID(), productId: stock.id, date: adjustment ? day : field("date"), reason: field("reason") || (adjustment ? "Manual stock adjustment" : "Physical stock count"), locationId: locationId || null,
        countedMilli,
        unitCostPaise: addsStock ? decimalUnits(field("unitCost"), 2, "unit cost") : null,
      }
      const result = await call<StockReview>("record_stock_count", { input, reviewed: null })
      if (adjustment && result.countBeforeMilli !== current) throw new Error("Stock changed. Reopen this adjustment to load the latest quantity.")
      setReview({ input, result })
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  async function post() {
    if (busy || !review) return
    setBusy(true)
    setError("")
    try {
      await call<StockReview>("record_stock_count", { input: review.input, reviewed: review.result })
      onPosted()
    } catch (reason) {
      const message = errorText(reason)
      if (message.includes("since review")) setReview(null)
      setError(message)
    } finally { setBusy(false) }
  }

  return <form className="drawer-form" onSubmit={(event) => void run(event)} onChange={() => { setReview(null); setError("") }}>
    <div className="drawer-body">
      {locations.length > 1 && <Field label="Count location"><select value={locationId} disabled={busy}
        onChange={(event) => setLocationId(event.target.value)}><LocationOptions locations={locations} /></select></Field>}
      {levels ? <dl className="detail-grid"><div><dt>Stock in books</dt><dd>{quantity(level?.quantityMilli ?? 0)}</dd></div>
        <div><dt>Stock value</dt><dd>{money(level?.valuePaise ?? 0)}</dd></div></dl> :
        levelsError ? <Notice danger>{levelsError}</Notice> : <p className="subtle" role="status">Loading stock balances…</p>}
      {error && <Notice danger>{error}</Notice>}
      <div className="fields-two">
        {!adjustment && <Field label="Count date"><input name="date" type="date" min="2017-07-01" max={day} defaultValue={day} required disabled={busy} /></Field>}
        <Field label={adjustment === "add" ? "Quantity to add" : adjustment === "subtract" ? "Quantity to subtract" : "Counted quantity"}><input inputMode="decimal" value={count} required disabled={busy} onChange={(event) => setCount(event.target.value)} /></Field>
      </div>
      {addsStock && <Field label="Cost per added unit (₹)"><input name="unitCost" inputMode="decimal" defaultValue={stock.purchasePricePaise == null ? "" : stock.purchasePricePaise / 100} required disabled={busy} /></Field>}
      <Field label="Reason" hint="Optional. Defaults to Physical stock count."><textarea name="reason" maxLength={1000} rows={2} disabled={busy} /></Field>
      {review && <section aria-label="Stock count review">
        <h3>Review adjustment</h3>
        <dl className="document-totals">
          <div><dt>Quantity change</dt><dd>{quantity(review.result.countedMilli - review.result.countBeforeMilli)}</dd></div>
          <div><dt>Value change</dt><dd>{money(review.result.valueChangePaise)}</dd></div>
          <div className="document-grand"><dt>Stock value after posting</dt><dd>{money(review.result.valueAfterPaise)}</dd></div>
        </dl>
      </section>}
    </div>
    <div className="drawer-actions">
      <Button disabled={busy} onClick={onBack}>Back to stock item</Button>
      {review ? <Button variant="primary" disabled={busy} onClick={() => void post()}>{busy ? "Posting…" : "Post adjustment"}</Button>
        : <Button variant="primary" type="submit" disabled={busy || !levels}>{busy ? "Reviewing…" : "Review count"}</Button>}
    </div>
  </form>
}

export function StockTransferForm({ stock, locations, day, busy, setBusy, onBack, onPosted }: StockFormProps) {
  const [from, setFrom] = useState("")
  const [to, setTo] = useState(locations.find((location) => location.id !== null)?.id ?? "")
  const [error, setError] = useState("")
  const request = useRef<{ signature: string; id: string } | null>(null)
  const { levels, error: levelsError } = useStockLevels(stock.id)
  const [date, setDate] = useState(day)
  const [transferQuantity, setTransferQuantity] = useState("")
  const picking = useStockPicking(stockPickInput(date, from, [{ productId: stock.id, quantity: transferQuantity }]))
  const available = levels?.find((row) => row.locationId === (from || null))?.availableMilli ?? 0

  async function post(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy || from === to || !levels || available <= 0) return
    const form = new FormData(event.currentTarget)
    setError("")
    setBusy(true)
    try {
      if (picking.needsReview) throw new Error("Review the batch picks again before posting.")
      const quantityMilli = decimalUnits(transferQuantity, 3, "quantity")
      if (quantityMilli <= 0 || quantityMilli > available) throw new Error("Enter a quantity within the available stock.")
      const input = {
        productId: stock.id, fromLocationId: from || null, toLocationId: to || null, quantityMilli,
        date, reason: String(form.get("reason") ?? "").trim() || "Stock transfer",
        ...(picking.picks ? { expiryPicks: picking.picks[0] } : {}),
      }
      const signature = JSON.stringify(input)
      if (request.current?.signature !== signature) request.current = { signature, id: crypto.randomUUID() }
      await call("post_stock_transfer", { input: { ...input, requestId: request.current.id } })
      onPosted()
    } catch (reason) {
      const message = errorText(reason)
      if (message.includes("Review the batch picks again")) picking.invalidate()
      setError(message)
    }
    finally { setBusy(false) }
  }

  return <form className="drawer-form" onSubmit={(event) => void post(event)} onChange={() => setError("")}>
    <div className="drawer-body">
      <div className="fields-two">
        <Field label="From location"><select value={from} disabled={busy} onChange={(event) => setFrom(event.target.value)}>
          <LocationOptions locations={locations} /></select></Field>
        <Field label="To location"><select value={to} disabled={busy} onChange={(event) => setTo(event.target.value)}>
          <LocationOptions locations={locations} /></select></Field>
      </div>
      {levels ? <p className="subtle">Available to transfer: {quantity(available)}</p> :
        levelsError ? <Notice danger>{levelsError}</Notice> : <p className="subtle" role="status">Loading stock balances…</p>}
      {from === to && <Notice>Choose a different destination location.</Notice>}
      {error && <Notice danger>{error}</Notice>}
      <div className="fields-two">
        <Field label="Transfer date"><input type="date" min="2017-07-01" max={day} value={date} onChange={event => setDate(event.target.value)} required disabled={busy} /></Field>
        <Field label="Quantity to transfer"><input inputMode="decimal" value={transferQuantity}
          onChange={event => setTransferQuantity(event.target.value)} required disabled={busy} /></Field>
      </div>
      <StockPicking picking={picking} productNames={[stock.name]} busy={busy} />
      <Field label="Reason" hint="Optional. Defaults to Stock transfer."><textarea name="reason" maxLength={1000} rows={2} disabled={busy} /></Field>
    </div>
    <div className="drawer-actions">
      <Button disabled={busy} onClick={onBack}>Back to stock item</Button>
      <Button variant="primary" type="submit" disabled={busy || !levels || available <= 0 || from === to || picking.needsReview}>
        {busy ? "Posting…" : "Post transfer"}</Button>
    </div>
  </form>
}

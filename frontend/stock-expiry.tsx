import { useEffect, useState } from "react"
import { Button, Empty, Field, Notice } from "./components"
import { call, dayLabel, errorText, quantity, type StockLocation } from "./data"
import { ReportExport, type ExportReport, type ReportContext } from "./report-export"

type Batch = {
  purchaseLineId: string; productName: string; uqc: string | null; supplierBatchNumber: string | null
  expiryDate: string; locationId: string | null; locationName: string; supplierName: string
  purchaseReference: string; onHandMilli: number
}
type ExpiryReport = { asOf: string; through: string; rows: Batch[] }
type Filter = "all" | "expired" | "upcoming"

const filters = { all: "Expired and expiring soon", expired: "Expired", upcoming: "Expiring soon" }
const remainingDays = (date: string, asOf: string) => (Date.parse(date) - Date.parse(asOf)) / 86_400_000
const status = (days: number) => days < 0 ? "Expired" : days === 0 ? "Expires today" : "Expiring soon"

export function StockExpiryReport({ locations, context, onAdjust }: {
  locations: StockLocation[]; context: ReportContext
  onAdjust?: (target: { locationId: string | null; batchId: string }) => void
}) {
  const [warehouse, setWarehouse] = useState("all")
  const [lookahead, setLookahead] = useState(30)
  const [filter, setFilter] = useState<Filter>("all")
  const [search, setSearch] = useState("")
  const [result, setResult] = useState<{ warehouse: string; lookahead: number; report: ExpiryReport }>()
  const [failure, setFailure] = useState<{ warehouse: string; lookahead: number; message: string }>()
  const report = result?.warehouse === warehouse && result.lookahead === lookahead ? result.report : undefined
  const error = failure?.warehouse === warehouse && failure.lookahead === lookahead ? failure.message : ""
  const query = search.trim().toLowerCase()
  const filtered = (report?.rows ?? []).filter(row => !query ||
    [row.productName, row.supplierBatchNumber, row.supplierName, row.purchaseReference].some(value => value?.toLowerCase().includes(query)))
  const expired = report ? filtered.filter(row => row.expiryDate < report.asOf).length : 0
  const rows = report ? filtered.filter(row => filter === "all" || (row.expiryDate < report.asOf) === (filter === "expired")) : []

  useEffect(() => {
    let active = true
    const refresh = () => {
      call<ExpiryReport>("get_expiring_stock", { warehouse: warehouse === "all" ? null : warehouse, lookaheadDays: lookahead }).then(
        data => { if (active) { setResult({ warehouse, lookahead, report: data }); setFailure(undefined) } },
        reason => { if (active) { setResult(undefined); setFailure({ warehouse, lookahead, message: errorText(reason) }) } },
      )
    }
    refresh()
    const timer = window.setInterval(refresh, 60_000)
    return () => { active = false; window.clearInterval(timer) }
  }, [warehouse, lookahead])

  function exportRows(): ExportReport {
    if (!report) throw new Error("Wait for the expiry report to load.")
    return {
      ...context, id: "warehouse-stock-expiry", title: "Warehouse stock expiry", filePeriod: report.asOf,
      details: {
        "As of": dayLabel(report.asOf), "Expiring through": dayLabel(report.through),
        Warehouse: locations.find(location => (location.id ?? "") === warehouse)?.name ?? "All warehouses",
        Filter: filters[filter], ...(search.trim() ? { Search: search.trim() } : {}),
      },
      columns: [["item", "Item"], ["warehouse", "Warehouse"], ["batch", "Supplier batch"], ["expiry", "Expiry date"],
        ["status", "Status"], ["daysRemaining", "Days to expiry"], ["onHand", "On hand", "milli"], ["unit", "UQC"],
        ["supplier", "Supplier"], ["reference", "Purchase bill"]],
      rows: rows.map(row => {
        const days = remainingDays(row.expiryDate, report.asOf)
        return [row.productName, row.locationName, row.supplierBatchNumber, row.expiryDate, status(days), days,
          row.onHandMilli, row.uqc, row.supplierName, row.purchaseReference]
      }),
    }
  }

  return <div className="drawer-body stack">
    <div className="fields-two">
      <Field label="Warehouse"><select value={warehouse} onChange={event => setWarehouse(event.target.value)}>
        <option value="all">All warehouses</option>
        {locations.map(location => <option key={location.id ?? "main"} value={location.id ?? ""}>{location.name}</option>)}
      </select></Field>
      <Field label="Expiry window"><select value={lookahead} onChange={event => setLookahead(Number(event.target.value))}>
        <option value={0}>Today</option>{[7, 30, 60, 90, 365].map(days => <option value={days} key={days}>Next {days} days</option>)}
      </select></Field>
      <Field label="Find item or batch"><input value={search} onChange={event => setSearch(event.target.value)} /></Field>
      <Field label="Status"><select value={filter} onChange={event => setFilter(event.target.value as Filter)}>
        {Object.entries(filters).map(([key, label]) => <option key={key} value={key}>{label}</option>)}
      </select></Field>
    </div>
    {error && <Notice danger>{error}</Notice>}
    {!report && !error && <p role="status">Loading expiry alerts…</p>}
    {report && <>
      <div className="page-actions">
        <Button aria-pressed={filter === "expired"} onClick={() => setFilter(filter === "expired" ? "all" : "expired")}>Expired ({expired})</Button>
        <Button aria-pressed={filter === "upcoming"} onClick={() => setFilter(filter === "upcoming" ? "all" : "upcoming")}>Expiring soon ({filtered.length - expired})</Button>
        <ReportExport load={exportRows} />
      </div>
      <p className="subtle">Showing dated batches with stock on hand, through {dayLabel(report.through)}. Expired stock remains visible until it leaves the warehouse.</p>
      {rows.length ? <div className="table-scroll"><table className="ledger-table">
        <thead><tr><th scope="col">Item</th><th scope="col">Warehouse</th><th scope="col">Supplier batch</th>
          <th scope="col">Expiry date</th><th scope="col" className="numeric">On hand</th><th scope="col">Purchase bill</th>{onAdjust && <th scope="col">Actions</th>}</tr></thead>
        <tbody>{rows.map(row => {
          const days = remainingDays(row.expiryDate, report.asOf)
          return <tr key={`${row.purchaseLineId}/${row.locationId ?? "main"}`}>
            <td><strong>{row.productName}</strong></td><td>{row.locationName}</td><td>{row.supplierBatchNumber ?? "—"}</td>
            <td>{dayLabel(row.expiryDate)}
              <div className="low-stock-label">{days > 0 ? `In ${days} ${days === 1 ? "day" : "days"}` : status(days)}</div></td>
            <td className="numeric">{quantity(row.onHandMilli)} {row.uqc}</td>
            <td>{row.purchaseReference}<div className="subtle">{row.supplierName}</div></td>
            {onAdjust && <td><Button onClick={() => onAdjust({ locationId: row.locationId, batchId: row.purchaseLineId })}>Adjust batch</Button></td>}
          </tr>
        })}</tbody>
      </table></div> : <Empty title="No batches match these expiry filters" />}
    </>}
  </div>
}

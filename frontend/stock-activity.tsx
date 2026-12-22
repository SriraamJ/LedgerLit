import { useEffect, useState, type FormEvent } from "react"
import { Button, Empty, Field, Notice } from "./components"
import { call, dayLabel, errorText, mainStockLocation, money, quantity, type StockLocation } from "./data"
import { ReportExport, type ExportReport, type ReportContext } from "./report-export"

export type StockActivityFilter = "all" | "dead" | "fast" | "slow" | "no_recent_sales"
type MovementClass = "fast" | "slow" | "no_recent_sales"
type ActivityRow = {
  productId: string; productName: string; uqc: string | null; locationId: string | null; locationName: string
  onHandMilli: number; availableMilli: number; stockValuePaise: number; lastMovement: string
  lastPurchase: string | null; lastSale: string | null; netSalesMilli: number; sellingDays: number
  monthlySalesMilli: number; coverageDays: number | null; deadStock: boolean; movementClass: MovementClass
}
type ActivityReport = {
  asOf: string; salesFrom: string; historyDays: number; fastIntervalDays: number
  savedInactivityDays: number; inactivityDays: number; rows: ActivityRow[]
}

const movementLabels: Record<MovementClass, string> = { fast: "Fast-moving", slow: "Slow-moving", no_recent_sales: "No recent sales" }
const filters: Record<StockActivityFilter, string> = { all: "All stock activity", dead: "Dead stock", ...movementLabels }

export function StockActivity({ locations, productId, initialFilter, canWrite, context, onSettingsSaved }: {
  locations?: StockLocation[]; productId?: string; initialFilter?: StockActivityFilter
  canWrite: boolean; context: ReportContext; onSettingsSaved: () => void
}) {
  const [warehouse, setWarehouse] = useState("all")
  const [filter, setFilter] = useState<StockActivityFilter>(initialFilter ?? "all")
  const [search, setSearch] = useState("")
  const [daysInput, setDaysInput] = useState<string>()
  const [appliedDays, setAppliedDays] = useState<number>()
  const [result, setResult] = useState<{ warehouse: string; appliedDays?: number; report: ActivityReport }>()
  const [revision, setRevision] = useState(0)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState("")
  const [saved, setSaved] = useState(false)
  const report = result?.warehouse === warehouse && result?.appliedDays === appliedDays ? result?.report : undefined
  const days = Number(daysInput)
  const validDays = Number.isInteger(days) && days >= 1 && days <= 3650
  const warehouses = locations ?? [mainStockLocation]

  useEffect(() => {
    let active = true
    const load = () => {
      call<ActivityReport>("get_warehouse_stock_activity", {
        productId: productId ?? null, warehouse: warehouse === "all" ? null : warehouse, inactivityDays: appliedDays ?? null,
      }).then(data => {
        if (!active) return
        setResult({ warehouse, appliedDays, report: data })
        setDaysInput(current => current ?? String(data.inactivityDays))
        setError("")
      }, reason => { if (active) setError(errorText(reason)) })
    }
    load()
    const timer = window.setInterval(load, 60_000)
    return () => { active = false; window.clearInterval(timer) }
  }, [warehouse, appliedDays, productId, revision])

  async function saveDefault() {
    if (saving || !validDays) return
    setSaving(true); setError(""); setSaved(false)
    try {
      await call("save_stock_inactivity_days", { days })
      setAppliedDays(days)
      setResult(undefined)
      setSaved(true)
      setRevision(value => value + 1)
      onSettingsSaved()
    } catch (reason) { setError(errorText(reason)) }
    finally { setSaving(false) }
  }

  const searched = (report?.rows ?? []).filter(row => row.productName.toLowerCase().includes(search.trim().toLowerCase()))
  const counts = {
    dead: searched.filter(row => row.deadStock).length,
    fast: searched.filter(row => row.movementClass === "fast").length,
    slow: searched.filter(row => row.movementClass === "slow").length,
  }
  const rows = searched.filter(row => filter === "all" || (filter === "dead" ? row.deadStock : row.movementClass === filter))

  function exportRows(): ExportReport {
    if (!report) throw new Error("Wait for the stock activity report to load.")
    return {
      ...context, id: "warehouse-stock-activity", title: "Warehouse stock activity", filePeriod: report.asOf,
      details: {
        "As of": dayLabel(report.asOf), Warehouse: warehouses.find(item => (item.id ?? "") === warehouse)?.name ?? "All warehouses",
        "Inactivity period": `${report.inactivityDays} days`, "Sales history": `${dayLabel(report.salesFrom)} – ${dayLabel(report.asOf)}`,
        "Fast-moving threshold": `At least one selling day per ${report.fastIntervalDays} days on average`,
        "Coverage basis": "Available stock after reservations and average net daily sales",
        Filter: filters[filter], ...(search.trim() ? { Search: search.trim() } : {}),
      },
      columns: [
        ["product", "Item"], ["warehouse", "Warehouse"], ["unit", "UQC"], ["stockClass", "Movement class"], ["deadStock", "Dead stock"],
        ["lastMovement", "Last stock movement"], ["lastPurchase", "Last purchase"], ["lastSale", "Last sale"],
        ["stockQuantity", "On hand", "milli"], ["available", "Available", "milli"], ["stockValue", "Posted stock value (INR)", "paise"],
        ["netSales", `Net sales (${report.historyDays} days)`, "milli"], ["sellingDays", "Selling days"],
        ["monthlySales", "Average sales per 30 days", "milli"], ["coverage", "Stock coverage (days)"],
      ],
      rows: rows.map(row => [row.productName,row.locationName,row.uqc,movementLabels[row.movementClass],row.deadStock ? "Yes" : "No",
        row.lastMovement,row.lastPurchase,row.lastSale,row.onHandMilli,row.availableMilli,row.stockValuePaise,
        row.netSalesMilli,row.sellingDays,row.monthlySalesMilli,row.coverageDays]),
    }
  }

  function apply(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!validDays) return
    setSaved(false)
    setAppliedDays(days)
  }

  const countLabels = report ? `Active report uses ${report.inactivityDays} days. Company default is ${report.savedInactivityDays} days.` : ""
  return <div className="drawer-body stack">
    <div className="fields-two">
      <Field label="Warehouse"><select value={warehouse} onChange={event => setWarehouse(event.target.value)}>
        <option value="all">All warehouses</option>
        {warehouses.map(item => <option key={item.id ?? "main"} value={item.id ?? ""}>{item.name}</option>)}
      </select></Field>
      {!productId && <Field label="Find item"><input value={search} onChange={event => setSearch(event.target.value)} /></Field>}
      <Field label="Movement filter"><select value={filter} onChange={event => setFilter(event.target.value as StockActivityFilter)}>
        {Object.entries(filters).map(([key,label]) => <option key={key} value={key}>{label}</option>)}
      </select></Field>
    </div>
    <form className="inline-form" onSubmit={apply}>
      <Field label="Inactivity period (days)"><input type="number" min="1" max="3650" step="1" required
        value={daysInput ?? ""} onChange={event => { setDaysInput(event.target.value); setSaved(false) }} /></Field>
      <Button type="submit" disabled={!validDays || saving}>Apply period</Button>
      {canWrite && <Button disabled={!report || !validDays || saving || days === report.savedInactivityDays} onClick={() => void saveDefault()}>
        {saving ? "Saving…" : "Save as company default"}
      </Button>}
    </form>
    {saved && <Notice>Company inactivity period saved.</Notice>}
    {error && <Notice danger>{error}</Notice>}
    {report && <>
      <div className="page-actions">
        <Button aria-pressed={filter === "dead"} onClick={() => setFilter(filter === "dead" ? "all" : "dead")}>Dead stock ({counts.dead})</Button>
        <Button aria-pressed={filter === "fast"} onClick={() => setFilter(filter === "fast" ? "all" : "fast")}>Fast-moving ({counts.fast})</Button>
        <Button aria-pressed={filter === "slow"} onClick={() => setFilter(filter === "slow" ? "all" : "slow")}>Slow-moving ({counts.slow})</Button>
        <ReportExport load={exportRows} />
      </div>
      <p className="subtle">{countLabels} Dead stock is stock on hand with no movement during the inactivity period.</p>
      <p className="subtle">Fast-moving items sell on at least one day per {report.fastIntervalDays} days on average.
        Monthly sales and coverage use the last {report.historyDays} days of net sales. Coverage uses available stock and is blank when net sales are zero.</p>
      {rows.length ? <div className="table-scroll"><table className="ledger-table">
        <thead><tr><th>Item / warehouse</th><th>Stock activity</th><th>Last purchase / sale</th><th className="numeric">On hand / available</th>
          <th className="numeric">Posted stock value</th><th className="numeric">Average monthly sales</th><th className="numeric">Stock coverage</th></tr></thead>
        <tbody>{rows.map(row => <tr key={`${row.productId}/${row.locationId ?? ""}`}>
          <td><strong>{row.productName}</strong><div className="subtle">{row.locationName}{row.uqc ? ` · ${row.uqc}` : ""}</div></td>
          <td>{row.deadStock && <div className="low-stock-label">Dead stock</div>}<div>{movementLabels[row.movementClass]}</div>
            <div className="subtle">Last movement {dayLabel(row.lastMovement)}</div></td>
          <td><div>Purchase {row.lastPurchase ? dayLabel(row.lastPurchase) : "—"}</div><div>Sale {row.lastSale ? dayLabel(row.lastSale) : "—"}</div></td>
          <td className="numeric"><strong>{quantity(row.onHandMilli)}</strong><div className="subtle">{quantity(row.availableMilli)} available</div></td>
          <td className="numeric">{money(row.stockValuePaise)}</td>
          <td className="numeric">{row.monthlySalesMilli === 0 && row.netSalesMilli > 0 ? "<0.001" : quantity(row.monthlySalesMilli)}
            <div className="subtle">{row.sellingDays} selling {row.sellingDays === 1 ? "day" : "days"}</div></td>
          <td className="numeric">{row.coverageDays === null ? "—" : `${row.coverageDays} ${row.coverageDays === 1 ? "day" : "days"}`}</td>
        </tr>)}</tbody>
      </table></div> : <Empty title="No stock activity matches these filters" />}
    </>}
    {!report && !error && <p role="status">Loading stock activity…</p>}
  </div>
}

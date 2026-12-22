import { useEffect, useState } from "react"
import { Button, Empty, Field, Notice } from "./components"
import { call, errorText, money, quantity } from "./data"
import { ReportExport, type ReportCell, type ReportColumn, type ReportContext } from "./report-export"
import "./business-analytics.css"

type Range = { from: string; through: string }
type Grain = "daily" | "monthly" | "quarterly" | "yearly"
type Group = "customer" | "supplier" | "product" | "category" | "salesperson" | "branch"
type Tab = "Overview" | "Sales" | "Purchases" | "Customers"
type Metrics = {
  salesPaise: number; purchasesPaise: number; saleReturnsPaise: number; purchaseReturnsPaise: number
  soldMilli: number; boughtMilli: number; costOfSalesPaise: number; discountsPaise: number; purchaseExpensePaise: number
  paidSalesPaise: number; creditSalesPaise: number; paidPurchasesPaise: number; creditPurchasesPaise: number
  avgPurchasePaise: number | null; grossProfitPaise: number; invoices: number; bills: number
}
type Comparison = { current: Metrics; prior: Metrics }
type GroupRow = Comparison & { key: string; name: string }
type Trend = { label: string; salesPaise: number; purchasesPaise: number; incomePaise: number; expensesPaise: number; profitPaise: number; revenueGrowthBps: number | null }
type ReturnRow = { date: string; kind: string; reference: string; party: string; product: string; quantityMilli: number; netPaise: number }
type Customer = Comparison & {
  id: string; name: string; lastSale: string | null; inactiveDays: number | null; invoiceCount: number
  outstandingPaise: number; overduePaise: number; limitPaise: number | null
}
type Analytics = Comparison & {
  groups: GroupRow[]; trend: Trend[]; returns: ReturnRow[]; customers: Customer[]
  aging: number[]; stockMovement: [string, number, number][]
}

const groupNames: Record<Group, string> = { customer: "Customer", supplier: "Supplier", product: "Product", category: "Product category", salesperson: "Salesperson", branch: "Branch" }
const grains: Record<Grain, string> = { daily: "Daily", monthly: "Monthly", quarterly: "Quarterly", yearly: "Financial year" }
const chartModes = ["Sales vs purchases", "Revenue growth", "Profit", "Income vs expenses", "Group performance", "Payment ageing", "Inventory movement"] as const
const agingNames = ["Current or no due date", "1–30 days overdue", "31–60 days overdue", "61+ days overdue"]
const compared = (current: number, prior: number) => prior > 0 ? Math.round((current - prior) / prior * 10000) : null
const percent = (bps: number) => `${(bps / 100).toLocaleString(undefined, { maximumFractionDigits: 2 })}%`
const amount = (key: string, label: string): ReportColumn => [key, label, "paise"]

function priorYear(date: string) {
  const [year, month, day] = date.split("-").map(Number)
  const last = new Date(Date.UTC(year - 1, month, 0)).getUTCDate()
  return `${year - 1}-${String(month).padStart(2, "0")}-${String(Math.min(day, last)).padStart(2, "0")}`
}

function ReportTable({ columns, rows, onRow }: { columns: ReportColumn[]; rows: ReportCell[][]; onRow?: (index: number) => void }) {
  if (!rows.length) return <Empty title="No activity for the selected filters" />
  return <div className="table-scroll"><table className="ledger-table"><thead><tr>{columns.map(([key, title]) => <th key={key} scope="col">{title}</th>)}</tr></thead>
    <tbody>{rows.map((row, index) => <tr key={index}>{columns.map(([key, , unit], column) => {
      const value = row[column]
      const display = value === null ? "—" : typeof value !== "number" ? value : unit === "paise"
        ? money(value) : unit === "milli" ? quantity(value) : unit === "bps" ? percent(value) : value.toLocaleString()
      return <td className={unit ? "amount" : undefined} key={key}>{column === 0 && onRow
        ? <button className="document-link" onClick={() => onRow(index)}>{display}</button> : display}</td>
    })}</tr>)}</tbody>
  </table></div>
}

function Bars({ columns, rows }: { columns: ReportColumn[]; rows: ReportCell[][] }) {
  const max = rows.reduce((largest, row) => Math.max(largest, ...row.slice(1).map(value => Math.abs(Number(value) || 0))), 1)
  if (!rows.length) return <Empty title="No activity to chart" />
  return <div className="analytics-chart">
    <div className="analytics-legend">{columns.slice(1).map(([key, label], index) => <span key={key} className={index ? "secondary" : ""}>{label}</span>)}</div>
    <div className="analytics-bars" tabIndex={0} aria-label="Chart values">
      {rows.map(([label, ...values], index) => <div className="analytics-bar-row" key={index}>
        <span>{label}</span><div>{values.map((value, series) => {
          const number = Number(value) || 0
          const display = typeof value !== "number" ? "—" : columns[series + 1][2] === "bps" ? percent(number) : money(number)
          return <div className="analytics-bar-line" key={series}>
            <span className={series ? "secondary" : ""} role="img" aria-label={`${columns[series + 1][1]} ${display}`} style={{ width: `${Math.abs(number) / max * 100}%` }} />
            <small>{display}</small>
          </div>
        })}</div>
      </div>)}
    </div>
  </div>
}

export function BusinessAnalytics({ day, periodStart, context, revision, onCustomer }: {
  day: string; periodStart: string; context: ReportContext; revision: number; onCustomer: (id: string) => void
}) {
  const from = periodStart <= day ? periodStart : day.slice(0, 7) + "-01"
  const [period, setPeriod] = useState<Range>({ from, through: day })
  const [comparison, setComparison] = useState<Range>({ from: priorYear(from), through: priorYear(day) })
  const [grain, setGrain] = useState<Grain>("monthly")
  const [group, setGroup] = useState<Group>("branch")
  const [tab, setTab] = useState<Tab>("Overview")
  const [chart, setChart] = useState<typeof chartModes[number]>("Sales vs purchases")
  const [activitySort, setActivitySort] = useState("sales")
  const [activitySearch, setActivitySearch] = useState("")
  const [inactiveDays, setInactiveDays] = useState("")
  const [result, setResult] = useState<Analytics>()
  const [error, setError] = useState("")
  const valid = [period, comparison].every(range => range.from && range.through && range.from <= range.through && range.through <= day)
  useEffect(() => {
    let active = true
    setResult(undefined)
    setError("")
    if (valid) void call<Analytics>("get_business_analytics", { input: { period, comparison, grain, groupBy: group } }).then(data => {
      if (active) setResult(data)
    }).catch(reason => { if (active) setError(errorText(reason)) })
    return () => { active = false }
  }, [period, comparison, grain, group, revision, valid])

  const sales = tab === "Sales"
  const groupOptions = (Object.keys(groupNames) as Group[]).filter(key => tab === "Sales"
    ? key !== "supplier" : tab === "Purchases" ? key !== "customer" && key !== "salesperson" : true)
  const filters = <div className="panel-body fields-two">
    <Field label="From"><input type="date" max={day} value={period.from} onChange={event => setPeriod({ ...period, from: event.target.value })} /></Field>
    <Field label="Through"><input type="date" max={day} value={period.through} onChange={event => setPeriod({ ...period, through: event.target.value })} /></Field>
    <Field label="Compare from"><input type="date" max={day} value={comparison.from} onChange={event => setComparison({ ...comparison, from: event.target.value })} /></Field>
    <Field label="Compare through"><input type="date" max={day} value={comparison.through} onChange={event => setComparison({ ...comparison, through: event.target.value })} /></Field>
    {tab !== "Customers" && <Field label="Time interval"><select value={grain} onChange={event => setGrain(event.target.value as Grain)}>
      {Object.entries(grains).map(([key, name]) => <option key={key} value={key}>{name}</option>)}
    </select></Field>}
    {(tab === "Sales" || tab === "Purchases" || (tab === "Overview" && chart === "Group performance")) && <Field label="Group by"><select value={group} onChange={event => setGroup(event.target.value as Group)}>
      {groupOptions.map(key => <option key={key} value={key}>{groupNames[key]}</option>)}
    </select></Field>}
  </div>

  const content = result && (() => {
    const trendColumns: ReportColumn[] = [["label", "Period"], amount("sales", "Sales"), amount("purchases", "Purchases"), amount("income", "Income"), amount("expenses", "Expenses and cost of sales"), amount("profit", "Profit"), ["growth", "Revenue growth", "bps"]]
    const trendRows = result.trend.map(row => [row.label, row.salesPaise, row.purchasesPaise, row.incomePaise, row.expensesPaise, row.profitPaise, row.revenueGrowthBps])
    const returnColumns: ReportColumn[] = [["date", "Date"], ["kind", "Type"], ["ref", "Document"], ["party", "Party"], ["product", "Product"], ["qty", "Quantity", "milli"], amount("net", "Net value")]
    const returnRows = result.returns.filter(row => tab === "Overview" || row.kind.startsWith(sales ? "Sales" : "Purchase"))
      .map(row => [row.date, row.kind, row.reference, row.party, row.product, row.quantityMilli, row.netPaise])
    const ageingColumns: ReportColumn[] = [["bucket", "Ageing bucket"], amount("balance", "Outstanding")]
    const ageingRows = agingNames.map((name, index) => [name, result.aging[index]])
    const stockColumns: ReportColumn[] = [["location", "Warehouse"], amount("in", "Stock received value"), amount("out", "Stock issued value")]
    const groupColumns: ReportColumn[] = [["name", groupNames[group]], amount("current", sales ? "Net sales" : "Net purchases"),
      amount("prior", "Comparison period"), ["growth", "Growth", "bps"],
      ...(group === "product" ? [["qty", "Net quantity", "milli"] as ReportColumn] : []),
      amount("paid", "Paid on bill date (net)"), amount("credit", "Credit at billing (net)"),
      ...(sales ? [amount("discount", "Discounts and pricing savings"), amount("profit", "Gross profit")]
        : [amount("expense", "Purchase expenses"), ...(group === "product" ? [
          amount("unit", "Average landed unit cost"), amount("priorUnit", "Comparison unit cost"), amount("costChange", "Unit cost change"),
        ] : [])])]
    const groupRows = result.groups.filter(row => sales ? row.current.invoices || row.prior.invoices || row.current.salesPaise || row.prior.salesPaise
      : row.current.bills || row.prior.bills || row.current.purchasesPaise || row.prior.purchasesPaise).map(({ name, current, prior }) => {
      const net = sales ? current.salesPaise : current.purchasesPaise
      const previous = sales ? prior.salesPaise : prior.purchasesPaise
      return [name, net, previous, compared(net, previous), ...(group === "product" ? [sales ? current.soldMilli : current.boughtMilli] : []),
        sales ? current.paidSalesPaise : current.paidPurchasesPaise, sales ? current.creditSalesPaise : current.creditPurchasesPaise,
        ...(sales ? [current.discountsPaise, current.grossProfitPaise] : [current.purchaseExpensePaise,
          ...(group === "product" ? [current.avgPurchasePaise, prior.avgPurchasePaise,
            current.avgPurchasePaise === null || prior.avgPurchasePaise === null ? null : current.avgPurchasePaise - prior.avgPurchasePaise] : [])])]
    })
    const customerColumns: ReportColumn[] = [["name", "Customer"], amount("sales", "Net sales"), amount("prior", "Comparison sales"), ["growth", "Growth", "bps"],
      ["count", "Invoices"], ["last", "Last purchase"], ["inactive", "Inactive days"], amount("open", "Outstanding"), amount("overdue", "Overdue"),
      amount("limit", "Credit limit"), ["used", "Credit used", "bps"], amount("profit", "Gross profit")]
    const utilization = (row: Customer) => row.limitPaise && row.limitPaise > 0 ? Math.round(row.outstandingPaise / row.limitPaise * 10000) : null
    const score = (row: Customer) => {
      switch (activitySort) {
        case "frequency": return row.invoiceCount
        case "inactive": return row.inactiveDays ?? Number.MAX_SAFE_INTEGER
        case "outstanding": return row.outstandingPaise
        case "credit": return utilization(row) ?? -1
        case "growth": return compared(row.current.salesPaise, row.prior.salesPaise) ?? -Infinity
        case "profit": return row.current.grossProfitPaise
        default: return row.current.salesPaise
      }
    }
    const customers = result.customers.filter(row => row.name.toLowerCase().includes(activitySearch.trim().toLowerCase())
      && (!inactiveDays || row.inactiveDays === null || row.inactiveDays >= Number(inactiveDays)))
      .sort((a, b) => score(b) - score(a) || a.name.localeCompare(b.name))
    const customerRows = customers.map(row => [row.name, row.current.salesPaise, row.prior.salesPaise, compared(row.current.salesPaise, row.prior.salesPaise),
      row.invoiceCount, row.lastSale, row.inactiveDays, row.outstandingPaise, row.overduePaise, row.limitPaise, utilization(row), row.current.grossProfitPaise])
    const graphGroups = result.groups.map(row => [row.name, row.current.salesPaise, row.current.purchasesPaise])
    const plots: Record<typeof chartModes[number], { columns: ReportColumn[]; rows: ReportCell[][] }> = {
      "Sales vs purchases": { columns: trendColumns.slice(0, 3), rows: trendRows.map(row => row.slice(0, 3)) },
      "Revenue growth": { columns: [trendColumns[0], trendColumns[6]], rows: trendRows.map(row => [row[0], row[6]]) },
      "Profit": { columns: [trendColumns[0], trendColumns[5]], rows: trendRows.map(row => [row[0], row[5]]) },
      "Income vs expenses": { columns: [trendColumns[0], ...trendColumns.slice(3, 5)], rows: trendRows.map(row => [row[0], ...row.slice(3, 5)]) },
      "Group performance": { columns: [[ "name", groupNames[group] ], ...trendColumns.slice(1, 3)], rows: graphGroups },
      "Payment ageing": { columns: ageingColumns, rows: ageingRows },
      "Inventory movement": { columns: stockColumns, rows: result.stockMovement },
    }
    const primary = tab === "Overview" ? plots[chart] : tab === "Customers"
      ? { columns: customerColumns, rows: customerRows } : { columns: groupColumns, rows: groupRows }
    const metrics = result.current
    const cards: [string, number][] = tab === "Overview" ? [["Net sales", metrics.salesPaise], ["Net purchases", metrics.purchasesPaise], ["Sales gross profit", metrics.grossProfitPaise]]
      : sales ? [["Net sales", metrics.salesPaise], ["Comparison sales", result.prior.salesPaise], ["Sales returns", metrics.saleReturnsPaise], ["Discounts and pricing savings", metrics.discountsPaise]]
        : [["Net purchases", metrics.purchasesPaise], ["Comparison purchases", result.prior.purchasesPaise], ["Purchase returns", metrics.purchaseReturnsPaise], ["Purchase expenses", metrics.purchaseExpensePaise]]
    const periodColumns = [trendColumns[0], trendColumns[sales ? 1 : 2]]
    const periodRows = trendRows.map(row => [row[0], row[sales ? 1 : 2]])
    const worksheets = tab === "Overview" ? [
      { name: "Financial trend", columns: trendColumns, rows: trendRows },
      { name: "Warehouse movement", columns: stockColumns, rows: result.stockMovement },
      { name: "Payment ageing", columns: ageingColumns, rows: ageingRows },
    ] : tab === "Customers" ? undefined : [
      { name: "Period totals", columns: periodColumns, rows: periodRows },
      { name: "Returns", columns: returnColumns, rows: returnRows },
    ]
    return <>
      {tab !== "Customers" && <div className="analytics-cards">{cards.map(([label, value]) => <dl className="panel analytics-metric" key={label}><dt>{label}</dt><dd>{money(value)}</dd></dl>)}</div>}
      <section className="panel">
        <div className="panel-head"><div><h2>{tab === "Overview" ? "Business performance" : `${tab} analysis`}</h2><p>{period.from} to {period.through} · Compared with {comparison.from} to {comparison.through}</p></div>
          <ReportExport load={() => ({ ...context, id: `business-${tab.toLowerCase()}`, title: tab === "Overview" ? chart : `${tab} analysis`,
            filePeriod: `${period.from}_${period.through}`, details: { Period: `${period.from} to ${period.through}`, Comparison: `${comparison.from} to ${comparison.through}` },
            ...primary, worksheets })} />
        </div>
        {tab === "Overview" && <div className="panel-body stack">
          <Field label="Chart"><select value={chart} onChange={event => {
            const mode = event.target.value as typeof chart
            setChart(mode)
            if (mode === "Revenue growth") setGrain("monthly")
          }}>{chartModes.map(mode => <option key={mode}>{mode}</option>)}</select></Field>
          <Bars {...plots[chart]} />
        </div>}
        {tab === "Customers" && <div className="panel-body fields-three">
          <Field label="Find customer"><input value={activitySearch} onChange={event => setActivitySearch(event.target.value)} /></Field>
          <Field label="Rank by"><select value={activitySort} onChange={event => setActivitySort(event.target.value)}>
            <option value="sales">Top purchasers</option><option value="frequency">Purchase frequency</option><option value="inactive">Inactivity</option>
            <option value="outstanding">Outstanding</option><option value="credit">Credit utilization</option><option value="growth">Growth</option><option value="profit">Gross profit</option>
          </select></Field>
          <Field label="Minimum days inactive"><input type="number" min="0" value={inactiveDays} onChange={event => setInactiveDays(event.target.value)} /></Field>
        </div>}
        <ReportTable {...primary} onRow={tab === "Customers" ? index => onCustomer(customers[index].id) : undefined} />
      </section>
      {(tab === "Sales" || tab === "Purchases") && <>
        <section className="panel"><div className="panel-head"><h2>Period totals</h2></div><ReportTable columns={periodColumns} rows={periodRows} /></section>
        <section className="panel"><div className="panel-head"><h2>{sales ? "Sales returns and credits" : "Purchase returns"}</h2></div><ReportTable columns={returnColumns} rows={returnRows} /></section>
      </>}
    </>
  })()

  return <div className="stack">
    <section className="panel">
      <div className="panel-head page-actions">{(["Overview", "Sales", "Purchases", "Customers"] as const).map(name => <Button key={name}
        aria-pressed={tab === name} variant={tab === name ? "primary" : undefined} onClick={() => {
          setTab(name)
          if (tab !== name) setGroup(name === "Sales" ? "customer" : name === "Purchases" ? "supplier" : "branch")
        }}>{name}</Button>)}</div>
      {filters}
    </section>
    {!valid ? <Notice danger>Enter two complete date ranges ending on or before today.</Notice>
      : error ? <Notice danger>{error}</Notice> : content ?? <p role="status" className="subtle">Loading business reports…</p>}
  </div>
}

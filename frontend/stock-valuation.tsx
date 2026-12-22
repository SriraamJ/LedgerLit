import { useEffect, useState, type FormEvent } from "react"
import { Button, Empty, Field, Notice } from "./components"
import { call, dayLabel, errorText, money, quantity, today, type StockLocation } from "./data"
import { ReportExport, type ExportReport, type ReportColumn, type ReportContext } from "./report-export"

type Method = "fifo" | "weighted_average"
type Group = "product" | "warehouse" | "batch"
type Dates = "range" | "as_of"
type Balance = { quantityMilli: number; valuePaise: number }
type Batch = {
  productId: string; productName: string; uqc: string | null
  locationId: string | null; locationName: string; batchNumber: number | null; receivedOn: string | null
  opening: Balance; closing: Balance
}
type Valuation = { from: string; through: string; rows: Batch[] }
type Request = { from: string; through: string; method: Method; warehouse: string | null; productId: string | null }
type ReportRow = {
  key: string; label: string; warehouse?: string; batch?: string; receipt?: string | null; uqc?: string | null
  opening: Balance; closing: Balance
}

const methods = { fifo: "Posted lot value", weighted_average: "Moving weighted average" }
const groups = { product: "Product", warehouse: "Warehouse", batch: "Receipt batch" }
const dateModes = { range: "Opening and closing", as_of: "As of a date" }

function sum(a: Balance, b: Balance): Balance {
  const quantityMilli = a.quantityMilli + b.quantityMilli
  const valuePaise = a.valuePaise + b.valuePaise
  if (!Number.isSafeInteger(quantityMilli) || !Number.isSafeInteger(valuePaise)) {
    throw new Error("A valuation total exceeds the supported range. Select a smaller set of stock.")
  }
  return { quantityMilli, valuePaise }
}

function groupRows(batches: Batch[], group: Group, search: string) {
  const rows = new Map<string, ReportRow>()
  for (const batch of batches) {
    if (!batch.productName.toLowerCase().includes(search.toLowerCase())) continue
    const location = batch.locationId ?? "main"
    const key = group === "warehouse" ? location : group === "product" ? batch.productId : `${batch.productId}/${location}/${batch.batchNumber}`
    const row = rows.get(key) ?? {
      key, label: group === "warehouse" ? batch.locationName : batch.productName,
      ...(group === "batch" ? {
        warehouse: batch.locationName, batch: batch.batchNumber == null ? "Unassigned" : `Lot ${batch.batchNumber}`, receipt: batch.receivedOn,
      } : {}),
      uqc: batch.uqc, opening: { quantityMilli: 0, valuePaise: 0 }, closing: { quantityMilli: 0, valuePaise: 0 },
    }
    // A warehouse can contain products measured in different units.
    row.opening = sum(row.opening, { ...batch.opening, quantityMilli: group === "warehouse" ? 0 : batch.opening.quantityMilli })
    row.closing = sum(row.closing, { ...batch.closing, quantityMilli: group === "warehouse" ? 0 : batch.closing.quantityMilli })
    rows.set(key, row)
  }
  return Array.from(rows.values()).sort((a, b) => a.label.localeCompare(b.label) || (a.warehouse ?? "").localeCompare(b.warehouse ?? ""))
}

export function StockValuationReport({ locations, productId, context }: {
  locations: StockLocation[]; productId?: string; context: ReportContext
}) {
  const day = today()
  const [mode, setMode] = useState<Dates>("range")
  const [from, setFrom] = useState(day.slice(0, 7) + "-01")
  const [through, setThrough] = useState(day)
  const [warehouse, setWarehouse] = useState("all")
  const [method, setMethod] = useState<Method>("fifo")
  const [group, setGroup] = useState<Group>("product")
  const [search, setSearch] = useState("")
  const [request, setRequest] = useState<{ input: Request; mode: Dates }>(() => ({
    input: { from, through, method, warehouse: null, productId: productId ?? null }, mode,
  }))
  const [result, setResult] = useState<{ request: typeof request; valuation: Valuation }>()
  const [failure, setFailure] = useState<{ request: typeof request; message: string }>()
  const valuation = result?.request === request ? result.valuation : undefined
  const error = failure?.request === request ? failure.message : ""
  const valid = !!through && through <= day && (mode === "as_of" || (!!from && from <= through))
  const historical = request.mode === "as_of"
  const warehouseName = request.input.warehouse == null ? "All warehouses"
    : locations.find(item => (item.id ?? "") === request.input.warehouse)?.name ?? "Warehouse"

  useEffect(() => {
    let active = true
    call<Valuation>("get_stock_valuation", { input: request.input }).then(
      data => { if (active) setResult({ request, valuation: data }) },
      reason => { if (active) setFailure({ request, message: errorText(reason) }) },
    )
    return () => { active = false }
  }, [request])

  function run(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!valid) return
    setRequest({
      input: { from: mode === "as_of" ? through : from, through, method, warehouse: warehouse === "all" ? null : warehouse, productId: productId ?? null },
      mode,
    })
  }

  let rows: ReportRow[] = []
  let openingValue = 0
  let closingValue = 0
  let totalsError = ""
  if (valuation) {
    try {
      rows = groupRows(valuation.rows, group, search.trim())
      for (const row of rows) {
        openingValue = sum({ quantityMilli: 0, valuePaise: openingValue }, { quantityMilli: 0, valuePaise: row.opening.valuePaise }).valuePaise
        closingValue = sum({ quantityMilli: 0, valuePaise: closingValue }, { quantityMilli: 0, valuePaise: row.closing.valuePaise }).valuePaise
      }
    } catch (reason) { totalsError = errorText(reason) }
  }

  const showQuantity = group !== "warehouse"
  const closingLabel = historical ? "Value as of date" : "Closing value"
  const openingLabel = "Opening value"
  const displayedMethod = methods[request.input.method]

  function exportRows(): ExportReport {
    if (!valuation) throw new Error("Wait for the stock valuation to load.")
    const columns: ReportColumn[] = [[group === "warehouse" ? "warehouse" : "product", group === "warehouse" ? "Warehouse" : "Product"]]
    if (group === "batch") columns.push(["warehouse", "Warehouse"], ["batch", "Receipt batch"], ["receivedOn", "Original receipt date"])
    if (showQuantity) columns.push(["uqc", "UQC"])
    if (!historical) {
      if (showQuantity) columns.push(["openingQuantityMilli", "Opening quantity", "milli"])
      columns.push(["openingValuePaise", openingLabel, "paise"])
    }
    if (showQuantity) columns.push(["closingQuantityMilli", historical ? "Quantity as of date" : "Closing quantity", "milli"])
    columns.push(["closingValuePaise", closingLabel, "paise"])
    return {
      ...context, id: "stock-valuation", title: "Stock valuation", filePeriod: historical ? valuation.through : `${valuation.from}-to-${valuation.through}`,
      details: {
        Method: displayedMethod, Warehouse: warehouseName, "Grouped by": groups[group],
        ...(historical ? { "As of": dayLabel(valuation.through) } : {
          Opening: `Before ${dayLabel(valuation.from)}`, Closing: `End of ${dayLabel(valuation.through)}`,
        }), ...(search.trim() ? { Product: search.trim() } : {}),
      },
      totals: [
        ...(!historical ? [{ key: "openingValuePaise", label: openingLabel, value: openingValue, unit: "paise" as const }] : []),
        { key: "closingValuePaise", label: closingLabel, value: closingValue, unit: "paise" },
      ], columns,
      rows: rows.map(row => [
        row.label, ...(group === "batch" ? [row.warehouse ?? null, row.batch ?? null, row.receipt ?? null] : []),
        ...(showQuantity ? [row.uqc ?? null] : []),
        ...(!historical ? [...(showQuantity ? [row.opening.quantityMilli] : []), row.opening.valuePaise] : []),
        ...(showQuantity ? [row.closing.quantityMilli] : []), row.closing.valuePaise,
      ]),
    }
  }

  return <div className="drawer-body stack">
    <form className="stack" onSubmit={run}>
      <div className="fields-two">
        <Field label="Valuation method"><select value={method} onChange={event => setMethod(event.target.value as Method)}>
          {Object.entries(methods).map(([key, label]) => <option value={key} key={key}>{label}</option>)}
        </select></Field>
        <Field label="Date view"><select value={mode} onChange={event => setMode(event.target.value as Dates)}>
          {Object.entries(dateModes).map(([key, label]) => <option value={key} key={key}>{label}</option>)}
        </select></Field>
        {mode === "range" && <Field label="From date"><input type="date" value={from} max={through || day} required onChange={event => setFrom(event.target.value)} /></Field>}
        <Field label={mode === "range" ? "Through date" : "As-of date"}><input type="date" value={through} max={day}
          min={mode === "range" ? from : undefined} required onChange={event => setThrough(event.target.value)} /></Field>
        <Field label="Warehouse"><select value={warehouse} onChange={event => setWarehouse(event.target.value)}>
          <option value="all">All warehouses</option>
          {locations.map(item => <option value={item.id ?? ""} key={item.id ?? "main"}>{item.name}</option>)}
        </select></Field>
      </div>
      <div className="page-actions"><Button type="submit" variant="primary" disabled={!valid}>Run valuation</Button></div>
    </form>
    {error && <Notice danger>{error}</Notice>}
    {totalsError && <Notice danger>{totalsError}</Notice>}
    {!valuation && !error && <p role="status">Calculating stock values…</p>}
    {valuation && <>
      <div className="fields-two">
        <Field label="Group by"><select value={group} onChange={event => setGroup(event.target.value as Group)}>
          {Object.entries(groups).map(([key, label]) => <option value={key} key={key}>{label}</option>)}
        </select></Field>
        {!productId && <Field label="Find product"><input value={search} onChange={event => setSearch(event.target.value)} /></Field>}
      </div>
      <p className="subtle">{displayedMethod} · {warehouseName} · {historical
        ? `End of ${dayLabel(valuation.through)}`
        : `Opening before ${dayLabel(valuation.from)} and closing at the end of ${dayLabel(valuation.through)}`}</p>
      {request.input.method === "weighted_average"
        ? <p className="subtle">The running average is calculated per product and warehouse for this report.</p>
        : <p className="subtle">Uses the recorded value of the lots on hand. Standard issues use FIFO, and expiry picks use the selected lot costs.</p>}
      {group === "batch" && <p className="subtle">Lot numbers identify receipt batches recorded by LedgerLit.</p>}
      {!totalsError && <>
        <dl className="detail-grid">
          {!historical && <div><dt>{openingLabel}</dt><dd>{money(openingValue)}</dd></div>}
          <div><dt>{closingLabel}</dt><dd>{money(closingValue)}</dd></div>
        </dl>
        <div className="page-actions"><ReportExport load={exportRows} /></div>
        {rows.length ? <div className="table-scroll"><table className="ledger-table">
          <thead><tr><th scope="col">{group === "warehouse" ? "Warehouse" : "Product"}</th>
            {group === "batch" && <><th scope="col">Warehouse</th><th scope="col">Receipt batch</th></>}
            {!historical && <th scope="col" className="numeric">{openingLabel}</th>}
            <th scope="col" className="numeric">{closingLabel}</th></tr></thead>
          <tbody>{rows.map(row => <tr key={row.key}>
            <td><strong>{row.label}</strong>{showQuantity && row.uqc && <div className="subtle">{row.uqc}</div>}</td>
            {group === "batch" && <><td>{row.warehouse}</td><td>{row.batch}{row.receipt && <div className="subtle">{dayLabel(row.receipt)}</div>}</td></>}
            {!historical && <td className="numeric">{money(row.opening.valuePaise)}
              {showQuantity && <div className="subtle">{quantity(row.opening.quantityMilli)} on hand</div>}</td>}
            <td className="numeric">{money(row.closing.valuePaise)}
              {showQuantity && <div className="subtle">{quantity(row.closing.quantityMilli)} on hand</div>}</td>
          </tr>)}</tbody>
        </table></div> : <Empty title="No stock balances match these filters" />}
      </>}
    </>}
  </div>
}

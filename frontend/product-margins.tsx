import { useEffect, useState, type FormEvent } from "react"
import { Button, Empty, Field, Notice } from "./components"
import { call, dayLabel, decimalUnits, errorText, money, monthRange, quantity, shiftMonth, today } from "./data"
import { ReportExport, type ExportReport, type ReportColumn, type ReportContext } from "./report-export"

type Period = { from: string; through: string }
type Figures = {
  quantityMilli: number; netSalesPaise: number; sellingPricePaise: number | null
  purchaseCostPaise: number; nonrecoverableTaxPaise: number; extraPurchaseCostPaise: number
  additionalCostPaise: number; grossProfitPaise: number; marginBps: number | null
}
type MarginRow = { productId: string; name: string; uqc: string | null; current: Figures; comparison: Figures | null; lowMargin: boolean }
type Report = { period: Period; comparison: Period | null; minimumBps: number; rows: MarginRow[] }
type Input = { period: Period; comparison: Period | null; productId: string | null }
type Receipt = {
  lotId: string; productName: string; supplier: string; reference: string; receivedOn: string; quantityMilli: number
  purchaseCostPaise: number; nonrecoverableTaxPaise: number; extraPurchaseCostPaise: number; description: string
}
type ReceiptPage = { receipts: Receipt[]; hasMore: boolean }

const number = new Intl.NumberFormat("en-IN", { maximumFractionDigits: 2 })
const percent = (bps: number) => `${number.format(bps / 100)}%`
const change = (bps: number) => `${bps > 0 ? "+" : ""}${number.format(bps / 100)} pp`
const periodLabel = (period: Period) => `${dayLabel(period.from)} – ${dayLabel(period.through)}`
const showValue = (amount: number | null | undefined, format: (value: number) => string) => amount == null ? "—" : format(amount)

const exportMetrics = [
  ["quantityMilli", "Net quantity sold", "milli"], ["netSalesPaise", "Net sales", "paise"],
  ["sellingPricePaise", "Average net selling price / unit", "paise"], ["purchaseCostPaise", "Posted purchase cost", "paise"],
  ["nonrecoverableTaxPaise", "GST included in stock cost", "paise"], ["extraPurchaseCostPaise", "Recorded receipt expenses", "paise"],
  ["additionalCostPaise", "Total additional cost", "paise"], ["grossProfitPaise", "Gross profit", "paise"],
  ["marginBps", "Gross margin (%)", "bps"],
] as const

export function ProductMarginReport({ productId, initialLow, canWrite, context, onChange }: {
  productId?: string; initialLow?: boolean; canWrite: boolean; context: ReportContext; onChange: () => void
}) {
  const day = today()
  const previousMonth = monthRange(shiftMonth(day.slice(0, 7), -1))
  const [period, setPeriod] = useState<Period>({ from: day.slice(0, 7) + "-01", through: day })
  const [comparison, setComparison] = useState(previousMonth)
  const [compare, setCompare] = useState(true)
  const [input, setInput] = useState<Input>({ period, comparison, productId: productId ?? null })
  const [revision, setRevision] = useState(0)
  const [tab, setTab] = useState<"report" | "costs">("report")
  const [result, setResult] = useState<{ input: Input; revision: number; report: Report }>()
  const [failure, setFailure] = useState<{ input: Input; revision: number; message: string }>()
  const [lowOnly, setLowOnly] = useState(!!initialLow)
  const [search, setSearch] = useState("")
  const [minimum, setMinimum] = useState<string>()
  const [saving, setSaving] = useState(false)
  const [saveError, setSaveError] = useState("")
  const [saveMessage, setSaveMessage] = useState("")
  const report = result?.input === input && result.revision === revision ? result.report : undefined
  const error = failure?.input === input && failure.revision === revision ? failure.message : ""
  const visible = (report?.rows ?? []).filter(row => row.name.toLowerCase().includes(search.trim().toLowerCase()))
  const count = visible.filter(row => row.lowMargin).length
  const rows = lowOnly ? visible.filter(row => row.lowMargin) : visible
  const valid = (dates: Period) => dates.from && dates.through && dates.from <= dates.through && dates.through <= day

  useEffect(() => {
    if (tab !== "report") return
    let active = true
    call<Report>("get_product_margins", { input }).then(data => {
      if (!active) return
      setResult({ input, revision, report: data })
      setMinimum(current => current ?? String(data.minimumBps / 100))
    }, reason => { if (active) setFailure({ input, revision, message: errorText(reason) }) })
    return () => { active = false }
  }, [input, revision, tab])

  function refresh() {
    setRevision(value => value + 1)
    onChange()
  }

  async function saveMinimum() {
    if (saving || minimum === undefined) return
    setSaving(true); setSaveError(""); setSaveMessage("")
    try {
      const minimumBps = decimalUnits(minimum, 2, "minimum margin")
      if (minimumBps > 10000) throw new Error("Enter a minimum margin from 0% to 100%.")
      await call("save_minimum_product_margin", { minimumBps })
      refresh()
      setSaveMessage("Minimum margin saved.")
    } catch (reason) { setSaveError(errorText(reason)) }
    finally { setSaving(false) }
  }

  function exportRows(): ExportReport {
    if (!report) throw new Error("Wait for the margin report to load.")
    const columns: ReportColumn[] = [["product", "Product"], ["uqc", "UQC"]]
    for (const [key, label, unit] of exportMetrics) columns.push([key, label, unit])
    if (report.comparison) {
      for (const [key, label, unit] of exportMetrics) columns.push([`prior_${key}`, `Comparison ${label.toLowerCase()}`, unit])
      columns.push(["marginChangeBps", "Margin change (pp)", "bps"])
    }
    columns.push(["lowMargin", "Low margin"])
    return {
      ...context, id: "product-profit-margins", title: "Product profit margins", filePeriod: `${report.period.from}-to-${report.period.through}`,
      details: {
        Period: periodLabel(report.period), "Minimum margin": percent(report.minimumBps),
        ...(report.comparison ? { Comparison: periodLabel(report.comparison) } : {}),
        ...(search.trim() ? { Product: search.trim() } : {}), ...(lowOnly ? { Filter: "Low margins" } : {}),
      }, columns,
      rows: rows.map(row => [
        row.name, row.uqc, ...exportMetrics.map(([key]) => row.current[key]),
        ...(report.comparison ? [...exportMetrics.map(([key]) => row.comparison?.[key] ?? null),
          row.current.marginBps != null && row.comparison?.marginBps != null ? row.current.marginBps - row.comparison.marginBps : null] : []),
        row.lowMargin ? "Yes" : "No",
      ]),
    }
  }

  return <div className="drawer-body stack">
    <div className="page-actions">
      <Button aria-pressed={tab === "report"} onClick={() => setTab("report")}>Margin report</Button>
      <Button aria-pressed={tab === "costs"} onClick={() => setTab("costs")}>Purchase receipt costs</Button>
    </div>
    {tab === "costs" ? <PurchaseReceiptCosts productId={productId} canWrite={canWrite} onSave={refresh} /> : <>
      <form className="stack" onSubmit={(event) => {
        event.preventDefault()
        if (valid(period) && (!compare || valid(comparison))) setInput({ period, comparison: compare ? comparison : null, productId: productId ?? null })
      }}>
        <div className="fields-two">
          <Field label="From date"><input type="date" required value={period.from} max={period.through || day} onChange={event => setPeriod({ ...period, from: event.target.value })} /></Field>
          <Field label="Through date"><input type="date" required value={period.through} min={period.from} max={day} onChange={event => setPeriod({ ...period, through: event.target.value })} /></Field>
          {compare && <>
            <Field label="Compare from"><input type="date" required value={comparison.from} max={comparison.through || day} onChange={event => setComparison({ ...comparison, from: event.target.value })} /></Field>
            <Field label="Compare through"><input type="date" required value={comparison.through} min={comparison.from} max={day} onChange={event => setComparison({ ...comparison, through: event.target.value })} /></Field>
          </>}
        </div>
        <div className="page-actions">
          <label><input type="checkbox" checked={compare} onChange={event => setCompare(event.target.checked)} /> Compare with an earlier period</label>
          <Button type="submit" variant="primary" disabled={!valid(period) || (compare && !valid(comparison))}>Run report</Button>
        </div>
      </form>
      {canWrite && <div className="inline-form">
        <Field label="Minimum margin (%)"><input type="number" min="0" max="100" step="0.01" value={minimum ?? ""} onChange={event => {
          setMinimum(event.target.value); setSaveMessage("")
        }} /></Field>
        <Button disabled={!report || saving || !minimum || Number(minimum) * 100 === report.minimumBps} onClick={() => void saveMinimum()}>
          {saving ? "Saving…" : "Save minimum margin"}
        </Button>
      </div>}
      {saveMessage && <Notice>{saveMessage}</Notice>}
      {(saveError || error) && <Notice danger>{saveError || error}</Notice>}
      {!report && !error && <p role="status">Calculating margins…</p>}
      {report && <>
        <div className="page-actions">
          {!productId && <Field label="Find product"><input value={search} onChange={event => setSearch(event.target.value)} /></Field>}
          <Button aria-pressed={lowOnly} onClick={() => setLowOnly(value => !value)}>Low margins ({count})</Button>
          <ReportExport load={exportRows} />
        </div>
        <p className="subtle">
          {periodLabel(report.period)}{report.comparison && ` · Comparison ${periodLabel(report.comparison)}`} · Minimum margin {percent(report.minimumBps)}
        </p>
        <p className="subtle">Sales exclude GST and reflect discounts and credits. Additional cost includes GST already in stock cost and any receipt expenses you record.</p>
        {rows.length ? <div className="table-scroll"><table className="ledger-table">
          <thead><tr><th scope="col">Product</th><th scope="col" className="numeric">Net sales</th>
            <th scope="col" className="numeric">Avg. selling price / unit</th><th scope="col" className="numeric">Posted purchase cost</th>
            <th scope="col" className="numeric">Additional cost</th><th scope="col" className="numeric">Gross profit</th>
            <th scope="col" className="numeric">Margin</th></tr></thead>
          <tbody>{rows.map(row => {
            const delta = row.current.marginBps == null || row.comparison?.marginBps == null ? null : row.current.marginBps - row.comparison.marginBps
            return <tr key={row.productId}>
              <td><strong>{row.name}</strong>{row.lowMargin && <div className="low-stock-label">Below minimum</div>}</td>
              <td className="numeric">{money(row.current.netSalesPaise)}
                <div className="subtle">{quantity(row.current.quantityMilli)} {row.uqc ?? "net units"}</div>
                {row.comparison && <div className="subtle">Prior {money(row.comparison.netSalesPaise)}</div>}</td>
              {(["sellingPricePaise", "purchaseCostPaise", "additionalCostPaise", "grossProfitPaise"] as const).map(key =>
                <td className="numeric" key={key}>{showValue(row.current[key], money)}
                  {key === "additionalCostPaise" && <div className="subtle">{money(row.current.extraPurchaseCostPaise)} receipt expenses</div>}
                  {row.comparison && <div className="subtle">Prior {showValue(row.comparison[key], money)}</div>}</td>)}
              <td className="numeric"><strong>{showValue(row.current.marginBps, percent)}</strong>
                {row.comparison && <div className="subtle">Prior {showValue(row.comparison.marginBps, percent)}</div>}
                {delta !== null && <div className="subtle">{change(delta)}</div>}</td>
            </tr>
          })}</tbody>
        </table></div> : <Empty title={lowOnly ? "No products below the minimum margin" : "No product sales match these dates"} />}
      </>}
    </>}
  </div>
}

function PurchaseReceiptCosts({ productId, canWrite, onSave }: {
  productId?: string; canWrite: boolean; onSave: () => void
}) {
  const [search, setSearch] = useState("")
  const [filter, setFilter] = useState({ search: "", page: 0, productId: productId ?? null })
  const [revision, setRevision] = useState(0)
  const [result, setResult] = useState<ReceiptPage>()
  const [selected, setSelected] = useState<Receipt>()
  const [cost, setCost] = useState("")
  const [description, setDescription] = useState("")
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState("")
  const [saved, setSaved] = useState(false)

  useEffect(() => {
    let active = true
    call<ReceiptPage>("list_margin_receipts", { filter }).then(data => {
      if (active) setResult(data)
    }, reason => { if (active) setError(errorText(reason)) })
    return () => { active = false }
  }, [filter, revision])

  function navigate(search: string, page: number) {
    setResult(undefined); setSelected(undefined); setError(""); setSaved(false)
    setFilter({ ...filter, search, page })
  }

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!selected || saving) return
    setSaving(true); setError(""); setSaved(false)
    try {
      await call("save_purchase_receipt_cost", {
        input: { lotId: selected.lotId, amountPaise: decimalUnits(cost, 2, "receipt cost"), description },
      })
      setSelected(undefined)
      setSaved(true)
      setRevision(value => value + 1)
      onSave()
    } catch (reason) { setError(errorText(reason)) }
    finally { setSaving(false) }
  }

  return <div className="stack">
    <p className="subtle">Record freight, handling, or other charges for the whole purchase receipt line. The report allocates the charge to the units sold, including historical sales from that receipt. These amounts are used for margin reporting.</p>
    <form className="inline-form" onSubmit={event => { event.preventDefault(); navigate(search.trim(), 0) }}>
      <Field label="Find receipt"><input value={search} onChange={event => setSearch(event.target.value)} placeholder="Product, supplier, or bill reference" /></Field>
      <Button type="submit" disabled={saving}>Search receipts</Button>
    </form>
    {error && <Notice danger>{error}</Notice>}
    {saved && <Notice>Receipt cost saved.</Notice>}
    {selected && <form className="panel panel-body stack" onSubmit={save}>
      <strong>{selected.productName} · {selected.reference}</strong>
      <div className="fields-two">
        <Field label="Additional cost for this line (₹)"><input type="number" min="0" step="0.01" value={cost} required onChange={event => setCost(event.target.value)} /></Field>
        <Field label="Description"><input value={description} maxLength={1000} onChange={event => setDescription(event.target.value)} /></Field>
      </div>
      <div className="page-actions">
        <Button type="submit" variant="primary" disabled={saving}>{saving ? "Saving…" : "Save receipt cost"}</Button>
        <Button disabled={saving} onClick={() => setSelected(undefined)}>Cancel</Button>
      </div>
    </form>}
    {!result && !error && <p role="status">Loading purchase receipts…</p>}
    {result && (result.receipts.length ? <>
      <div className="table-scroll"><table className="ledger-table">
        <thead><tr><th scope="col">Receipt</th><th scope="col">Product</th><th scope="col" className="numeric">Purchase cost</th>
          <th scope="col" className="numeric">GST in stock cost</th><th scope="col" className="numeric">Receipt expenses</th>{canWrite && <th scope="col">Actions</th>}</tr></thead>
        <tbody>{result.receipts.map(row => <tr key={row.lotId}>
          <td><strong>{row.reference}</strong><div className="subtle">{row.supplier} · {dayLabel(row.receivedOn)}</div></td>
          <td>{row.productName}<div className="subtle">{quantity(row.quantityMilli)} received</div></td>
          <td className="numeric">{money(row.purchaseCostPaise)}</td><td className="numeric">{money(row.nonrecoverableTaxPaise)}</td>
          <td className="numeric">{money(row.extraPurchaseCostPaise)}{row.description && <div className="subtle">{row.description}</div>}</td>
          {canWrite && <td><Button disabled={saving} onClick={() => {
            setSelected(row); setCost((row.extraPurchaseCostPaise / 100).toFixed(2)); setDescription(row.description); setSaved(false); setError("")
          }}>Edit cost</Button></td>}
        </tr>)}</tbody>
      </table></div>
      {(filter.page > 0 || result.hasMore) && <div className="page-actions">
        <Button disabled={filter.page === 0 || saving} onClick={() => navigate(filter.search, filter.page - 1)}>Previous receipts</Button>
        <Button disabled={!result.hasMore || saving} onClick={() => navigate(filter.search, filter.page + 1)}>Next receipts</Button>
      </div>}
    </> : <Empty title="No purchase receipts match this search" />)}
  </div>
}

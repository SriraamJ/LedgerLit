import { useEffect, useState, type ReactNode } from "react"
import { ArrowUpRightIcon as ArrowUpRight, CubeIcon as Box, CheckIcon as Check, WarningCircleIcon as CircleAlert, ClipboardTextIcon as ClipboardCheck, FileTextIcon as FileText, FunnelSimpleIcon as Filter, PlusIcon as Plus, MagnifyingGlassIcon as Search } from "@phosphor-icons/react"
import { Button, Empty, Field, LedgerTable, Notice, TextLink } from "./components"
import { LedgerChart } from "./chart"
import type { Theme } from "./appearance"
import { call, dayLabel, decimalUnits, errorText, fiscalStart, money, monthLabel, monthRange, quantity, shiftMonth, titleCase, today, type Amounts, type AuditEvent, type FilingFrequency, type FilingReview, type Party, type Product, type Period, type RegisterRow, type Workspace } from "./data"
import { sampleAudit, sampleReview } from "./sample"
import { Gstr1AmendmentForm } from "./gstr1-amendment-form"
import { IffReconciliation } from "./gstr1-iff-panel"
import { ReportExport, type ExportReport, type ReportContext } from "./report-export"
import { accountingExport, hsnExport, isLowStock, reconciliationExport, reconciliationRows, registerExport, reorderWorksheet, reports, type ReportKind, type ReportResponse } from "./report-data"
export type { ReportKind } from "./report-data"

const activityTabs = [
  { kind: "all", label: "All activity", register: "sales" },
  { kind: "sale", label: "Sales", register: "sales" },
  { kind: "purchase", label: "Purchases", register: "purchases" },
  { kind: "payment", label: "Payments", register: "payments" },
] as const
type RegisterView = typeof activityTabs[number]["register"]
const registerLinks: Record<RegisterView, string> = { sales: "Sales register", purchases: "Purchase register", payments: "Payment register" }

export function Overview({ period, month, sample, theme, open, openRegister, openBalanceSheet, openGst, backupStatus }: {
  period: Period; month: string; sample: boolean; theme: Theme; open: (row: RegisterRow) => void; openRegister: (view: RegisterView) => void; openBalanceSheet: () => void; openGst: () => void; backupStatus?: ReactNode
}) {
  const [tab, setTab] = useState<typeof activityTabs[number]>(activityTabs[0])
  const metrics = [
    { title: "Net sales", value: period.salesPaise, caption: "Excluding GST", target: "Sales register", open: () => openRegister("sales") },
    { title: "Net purchases", value: period.purchasesPaise, caption: "Excluding GST", target: "Purchase register", open: () => openRegister("purchases") },
    { title: "Receivables", value: period.receivablePaise, caption: "At period end", target: "Balance sheet", open: openBalanceSheet },
    { title: "Payables", value: period.payablePaise, caption: "At period end", target: "Balance sheet", open: openBalanceSheet },
  ]
  return <div className="overview-grid">
    <section className="panel metric-strip" aria-label="Financial summary">
      {metrics.map(({ title, value, caption, target, open: openMetric }) => <button type="button" className="metric" key={title} onClick={openMetric}
        title={target} aria-label={`${title}, ${money(value)}, ${caption}. Open ${target}.`}>
        <span className="metric-label">{title}<span className="metric-link"><ArrowUpRight /></span></span>
        <strong className="metric-number">{money(value)}</strong><span className="metric-caption">{caption}</span>
      </button>)}
    </section>
    <div className="overview-middle">
      <LedgerChart key={month} points={period.trend} theme={theme} />
      <section className="panel gst-panel">
        <div className="panel-head"><div className="panel-icon"><ClipboardCheck weight="duotone" /></div><span className="status-chip"><span />{sample ? "Review needed" : "Preflight available"}</span></div>
        <h2>GST workspace</h2><p className="subtle">GSTR-1 · {monthLabel(month)}</p>
        <dl className="filing-stats">
          <div><dt>Outward documents</dt><dd>{sample && period.documents ? 36 : period.rows.filter((row) => row.kind === "sale" || row.kind === "credit").length}{!sample && period.rows.length === 150 ? "+" : ""}</dd></div>
          <div><dt>Portal JSON</dt><dd className="quiet-value">Schema pending</dd></div>
        </dl>
        <TextLink onClick={openGst}>Open filing checklist</TextLink>
      </section>
    </div>
    {backupStatus}
    <section className="panel activity-panel">
      <div className="panel-head"><div><h2>Recent activity</h2><p>Posted documents and payments</p></div><TextLink onClick={() => openRegister(tab.register)}>{registerLinks[tab.register]}</TextLink></div>
      <div className="table-tabs" role="group" aria-label="Activity filter">
        {activityTabs.map((option) => <button key={option.kind} aria-pressed={tab === option} className={tab === option ? "selected" : ""} onClick={() => setTab(option)}>{option.label}</button>)}
      </div>
      <LedgerTable rows={period.rows.filter((row) => tab.kind === "all" || row.kind === tab.kind || (tab.kind === "sale" && row.kind === "credit")).slice(0, 5)} open={open} />
    </section>
  </div>
}

const salesFilters = { all: "All documents", sale: "Active invoices", credit: "Credit notes", cancelled: "Cancelled invoices" } as const

export function Register({ period, kind, open, tab, canWrite, onCreate, month, context, onEdit, onPurchaseOrderDrafts }: {
  period: Period; kind: "sale" | "purchase" | "payment"; open: (row: RegisterRow) => void
  tab?: string; canWrite: boolean; onEdit?: (row: RegisterRow) => void; onCreate: () => void; month: string; context: ReportContext
  onPurchaseOrderDrafts?: () => void
}) {
  const [query, setQuery] = useState("")
  const [salesKind, setSalesKind] = useState<keyof typeof salesFilters>(tab === "credit" ? "credit" : "all")
  const matches = (row: RegisterRow) => (row.kind === kind || (kind === "sale" && row.kind === "credit"))
    && (kind !== "sale" || salesKind === "all" || (row.cancelledAt ? salesKind === "cancelled" : row.kind === salesKind))
    && `${row.reference} ${row.party}`.toLowerCase().includes(query.trim().toLowerCase())
  const rows = period.rows.filter(matches)
  async function load(): Promise<ExportReport> {
    const fullRows = context.sample ? period.rows : await call<RegisterRow[]>("get_register", monthRange(month))
    const details = { ...(query.trim() ? { Search: query.trim() } : {}),
      ...(kind === "sale" ? { Documents: salesFilters[salesKind] } : {}) }
    return registerExport(kind, month, context, fullRows.filter(matches), details)
  }
  return <section className="panel register-panel">
    <div className="panel-head table-tools">
      <div className="filter-input"><Search /><input aria-label="Filter documents" placeholder="Find a document or party" value={query} onChange={(event) => setQuery(event.target.value)} /></div>
      {kind === "sale" && <div className="filter-select"><Filter /><select aria-label="Document type" value={salesKind}
        onChange={(event) => setSalesKind(event.target.value as keyof typeof salesFilters)}>
        {Object.entries(salesFilters).map(([key, title]) => <option key={key} value={key}>{title}</option>)}
      </select></div>}
      {onPurchaseOrderDrafts && <Button onClick={onPurchaseOrderDrafts}>Draft purchase orders</Button>}
      <ReportExport key={month} load={load} />
    </div>
    {rows.length ? <LedgerTable rows={rows} open={open} onEdit={onEdit} /> : <Empty title={query ? "No matching documents" : "No documents this month"}
      action={!query && canWrite ? <Button onClick={onCreate}><Plus />{kind === "sale" ? "New invoice" : kind === "purchase" ? "New purchase" : "Record payment"}</Button> : undefined}>
      {query ? "Try a different document number or party name." : "Choose another month or post a transaction."}
    </Empty>}
    {period.rows.length === 150 && <p className="panel-foot subtle">Showing up to 150 recent transactions. Export includes all matching documents for this month.</p>}
  </section>
}

export function Inventory({ workspace, openProduct, onAdjust, onReorder, onStockActivity, onStockValuation, onProductMargins, onStockExpiry,
  deadStockAlerts, lowMarginAlerts, expiryAlerts, onWarehouseCounts, onBatchStockCounts, context }: {
  workspace: Workspace; openProduct: (id: string) => void
  onAdjust?: (product: Product, adjustment: "add" | "subtract") => void
  onReorder?: () => void; onStockActivity?: (deadOnly: boolean) => void; onStockValuation?: () => void
  onProductMargins?: (lowOnly: boolean) => void; deadStockAlerts?: number; lowMarginAlerts?: number; context: ReportContext
  onStockExpiry?: () => void; expiryAlerts?: number
  onWarehouseCounts?: () => void
  onBatchStockCounts?: () => void
}) {
  const [filter, setFilter] = useState("")
  const [lowOnly, setLowOnly] = useState(false)
  const [exportingReorder, setExportingReorder] = useState(false)
  const [reorderError, setReorderError] = useState("")
  const lowCount = workspace.products.filter(isLowStock).length
  const products = workspace.products.filter(product => (!lowOnly || isLowStock(product)) &&
    `${product.name} ${product.hsn ?? ""} ${product.barcode ?? ""}`.toLowerCase().includes(filter.trim().toLowerCase()))
  function load(): ExportReport {
    return {
      ...context, id: "stock-summary", title: "Stock summary", details: { ...(filter.trim() ? { Search: filter.trim() } : {}), ...(lowOnly ? { Stock: "Low stock" } : {}) },
      columns: [["item", "Item"], ["barcode", "Barcode"], ["hsn", "HSN"], ["uqc", "UQC"],
        ["quantityMilli", "On hand", "milli"], ["reservedMilli", "Reserved", "milli"], ["availableMilli", "Available", "milli"],
        ["minimumStockMilli", "Minimum stock", "milli"], ["status", "Stock status"], ["salePricePaise", "Sale price (INR)", "paise"], ["purchasePricePaise", "Purchase price (INR)", "paise"], ["stockValuePaise", "Stock value (INR)", "paise"]],
      rows: products.map((item) => [item.name, item.barcode ?? null, item.hsn, item.uqc, item.onHandMilli ?? item.quantityMilli, item.reservedMilli ?? 0,
        item.availableMilli ?? item.quantityMilli, item.minimumStockMilli ?? null, isLowStock(item) ? "Low stock" : "", item.pricePaise, item.purchasePricePaise ?? null, item.stockValuePaise]),
    }
  }
  async function downloadReorder() {
    if (exportingReorder || !lowCount) return
    setExportingReorder(true)
    setReorderError("")
    try {
      const day = today()
      const { saveReportWorkbook } = await import("./report-workbook")
      saveReportWorkbook(reorderWorksheet(workspace.products, day, context), `ledgerlit-${context.sample ? "sample-" : ""}reorder-${day}.xlsx`)
    } catch (reason) { setReorderError(errorText(reason)) }
    finally { setExportingReorder(false) }
  }
  return <section className="panel register-panel">
    <div className="panel-head table-tools"><div className="filter-input"><Search /><input aria-label="Filter stock items" placeholder="Find an item or barcode" value={filter} onChange={(event) => setFilter(event.target.value)} /></div><Button onClick={() => setLowOnly(value => !value)} aria-pressed={lowOnly}>Low stock ({lowCount})</Button>
      {onReorder && <Button onClick={onReorder}>Warehouse reorder planner</Button>}
      {onStockActivity && <Button onClick={() => onStockActivity(false)}>Stock movement report</Button>}
      {onStockValuation && <Button onClick={onStockValuation}>Stock valuation</Button>}
      {onStockExpiry && <Button onClick={onStockExpiry}>Batch expiry alerts{expiryAlerts ? ` (${expiryAlerts})` : ""}</Button>}
      {onWarehouseCounts && <Button onClick={onWarehouseCounts}>Warehouse stock counts</Button>}
      {onBatchStockCounts && <Button onClick={onBatchStockCounts}>Batch stock counts</Button>}
      {onProductMargins && <Button onClick={() => onProductMargins(false)}>Profit margins</Button>}
      {onProductMargins && !!lowMarginAlerts && <Button onClick={() => onProductMargins(true)}>Low margins ({lowMarginAlerts})</Button>}
      {onStockActivity && !!deadStockAlerts && <Button onClick={() => onStockActivity(true)}>Dead stock ({deadStockAlerts})</Button>}
      <Button disabled={!lowCount || exportingReorder} onClick={() => void downloadReorder()}>{exportingReorder ? "Preparing…" : "Download reorder worksheet"}</Button>
      <span className="subtle">{products.length} items</span><ReportExport load={load} /></div>
    {!products.length ? <Empty title={lowOnly ? "No low-stock items found" : "No stock items found"}>{lowOnly ? "Items at or below their minimum appear here." : "Stock items and their balances appear here."}</Empty> : <div className="table-scroll"><table className="ledger-table"><thead><tr><th scope="col">Item</th><th scope="col">HSN</th><th scope="col">Units (UQC)</th><th scope="col" className="numeric">On hand</th><th scope="col" className="numeric">Reserved</th><th scope="col" className="numeric">Available</th><th scope="col" className="numeric">Minimum</th><th scope="col" className="numeric">Sale price</th><th scope="col" className="numeric">Purchase price</th><th scope="col" className="numeric">Stock value</th>{onAdjust && <th scope="col">Adjust stock</th>}</tr></thead>
      <tbody>{products.map((product) => <tr key={product.id}><td><button className="document-link" onClick={() => openProduct(product.id)}><span className="document-icon"><Box /></span>{product.name}</button></td>
        <td className="subtle">{product.hsn ?? "—"}</td><td>{product.uqc ?? "—"}</td><td className="numeric">{quantity(product.onHandMilli ?? product.quantityMilli)}{isLowStock(product) && <div className="low-stock-label">Low stock</div>}</td><td className="numeric">{quantity(product.reservedMilli ?? 0)}</td><td className="numeric">{quantity(product.availableMilli ?? product.quantityMilli)}</td><td className="numeric">{product.minimumStockMilli == null ? "—" : quantity(product.minimumStockMilli)}</td><td className="numeric">{money(product.pricePaise)}</td><td className="numeric">{product.purchasePricePaise == null ? "—" : money(product.purchasePricePaise)}</td><td className="numeric amount">{money(product.stockValuePaise)}</td>{onAdjust && <td className="nowrap"><Button aria-label={`Add stock for ${product.name}`} onClick={() => onAdjust(product, "add")}>+</Button> <Button aria-label={`Subtract stock for ${product.name}`} onClick={() => onAdjust(product, "subtract")}>−</Button></td>}</tr>)}</tbody>
    </table></div>}
    {reorderError && <div className="panel-body"><Notice danger>{reorderError}</Notice></div>}
  </section>
}

export function Parties({ workspace, onStatement, onOutstanding, onEdit, onReminder, onCustomer, onSupplier, onFollowUps }: {
  workspace: Workspace; onStatement?: (party: Party) => void; onOutstanding?: () => void
  onEdit?: (party: Party) => void; onReminder?: (party: Party) => void; onCustomer?: (party: Party) => void
  onSupplier?: (party: Party) => void; onFollowUps?: () => void
}) {
  const [query, setQuery] = useState("")
  const [kind, setKind] = useState("all")
  const rows = workspace.parties.filter((party) => (kind === "all" || kind === party.kind) && `${party.name} ${party.phone ?? ""}`.toLowerCase().includes(query.toLowerCase()))
  return <section className="panel register-panel">
    <div className="panel-head table-tools"><div className="filter-input"><Search /><input aria-label="Filter parties" placeholder="Find a customer or supplier" value={query} onChange={(event) => setQuery(event.target.value)} /></div>
      <div className="page-actions"><div className="filter-select"><Filter /><select aria-label="Party type" value={kind} onChange={(event) => setKind(event.target.value)}><option value="all">All parties</option><option value="customer">Customers</option><option value="supplier">Suppliers</option></select></div>
      {onFollowUps && <Button onClick={onFollowUps}>Customer follow-ups</Button>}
      {onOutstanding && <Button onClick={onOutstanding}>Outstanding report</Button>}</div></div>
    {!rows.length ? <Empty title="No parties found">Add a customer or supplier to start posting documents.</Empty> : <div className="table-scroll"><table className="ledger-table"><thead><tr><th scope="col">Name</th><th scope="col">Type</th><th scope="col">State code</th><th scope="col">GSTIN</th><th scope="col">Phone</th>{(onEdit || onReminder) && <th scope="col">Actions</th>}</tr></thead>
      <tbody>{rows.map((party) => <tr key={party.id}><td className="amount">{party.kind === "customer" && onCustomer
        ? <button className="document-link" title="Open customer account" onClick={() => onCustomer(party)}>{party.name}</button>
        : party.kind === "supplier" && onSupplier
          ? <button className="document-link" title="Open supplier account" onClick={() => onSupplier(party)}>{party.name}</button>
          : onStatement ? <button className="document-link" title="Open statement" onClick={() => onStatement(party)}>{party.name}</button> : party.name}</td>
        <td>{titleCase(party.kind)}</td><td>{party.stateCode}</td><td className="subtle">{party.gstin ?? "—"}</td><td>{party.phone ?? "—"}</td>{(onEdit || onReminder) && <td><div className="page-actions">{onEdit && <Button onClick={() => onEdit(party)} aria-label={`Edit ${party.name}`}>Edit</Button>}
          {onReminder && party.kind === "customer" && <Button onClick={() => onReminder(party)} aria-label={`Remind ${party.name}`}>Remind</Button>}</div></td>}</tr>)}</tbody>
    </table></div>}
  </section>
}

function exampleReport(type: ReportKind, period: Period): ReportResponse {
  if (type === "trial_balance") {
    const debit = (amount: number) => ({ debitPaise: amount, creditPaise: 0 })
    const credit = (amount: number) => ({ debitPaise: 0, creditPaise: amount })
    const rows = [
      { accountName: "Trade receivables", closing: debit(period.receivablePaise) },
      { accountName: "Trade payables", closing: credit(period.payablePaise) },
      { accountName: "Sales", closing: credit(period.salesPaise) },
      { accountName: "Cost of goods sold", closing: debit(Math.round(period.salesPaise * 0.61)) },
    ]
    const sum = rows.reduce((result, row) => result + row.closing.creditPaise - row.closing.debitPaise, 0)
    rows.push({ accountName: "Other balances, net", closing: sum >= 0 ? debit(sum) : credit(-sum) })
    const total = rows.reduce((result, row) => result + row.closing.debitPaise, 0)
    return { rows, closing: { debitPaise: total, creditPaise: total }, balanced: true }
  }
  if (type === "profit_and_loss") {
    const cost = Math.round(period.salesPaise * 0.61)
    return { rows: [{ accountName: "Sales", amountPaise: period.salesPaise }, { accountName: "Cost of goods sold", amountPaise: cost }], netProfitPaise: period.salesPaise - cost }
  }
  if (type === "balance_sheet") {
    const inventory = 14_532_000
    return { rows: [
      { accountName: "Trade receivables", amountPaise: period.receivablePaise },
      { accountName: "Inventory", amountPaise: inventory },
      { accountName: "Trade payables", amountPaise: period.payablePaise },
      { accountName: "Equity", amountPaise: inventory + period.receivablePaise - period.payablePaise },
    ], assetsPaise: period.receivablePaise + inventory }
  }
  return type === "bank" && period.documents ? { closingPaise: 3_150_000, rows: [{ postingDate: period.rows[0]?.date, reference: "NEFT/10418", receiptsPaise: 3_150_000, paymentsPaise: 0, runningBalancePaise: 3_150_000 }] }
    : { rows: [], closingPaise: 0 }
}

export function Accounting({ month, sample, period, context, initialReport = "trial_balance" }: { month: string; sample: boolean; period: Period; context: ReportContext; initialReport?: ReportKind }) {
  const [type, setType] = useState<ReportKind>(initialReport)
  const [loaded, setReport] = useState<{ type: ReportKind; month: string; data: ReportResponse } | null>(null)
  const report = loaded?.type === type && loaded.month === month ? loaded.data : null
  const [error, setError] = useState("")
  const cash = type === "cash" || type === "bank"
  useEffect(() => {
    let active = true
    setReport(null)
    setError("")
    if (sample) { setReport({ type, month, data: exampleReport(type, period) }); return }
    const range = monthRange(month)
    const operation = cash ? call<ReportResponse>("money_book", { ...range, account: type, limit: 200, offset: 0 })
      : call<ReportResponse>(type, type === "balance_sheet" ? { asOf: range.through } : range)
    operation.then((data) => { if (active) setReport({ type, month, data }) }, (reason) => { if (active) setError(errorText(reason)) })
    return () => { active = false }
  }, [type, month, cash, sample, period])
  const reportName = reports.find(([key]) => key === type)?.[1]
  const headline = report?.netProfitPaise ?? report?.assetsPaise ?? report?.closingPaise ?? report?.closing?.debitPaise
  async function load(): Promise<ExportReport> {
    if (!report) throw new Error("Run the report before exporting.")
    const data = cash && !sample ? await call<ReportResponse>("money_book", {
      ...monthRange(month), account: type, limit: 200, offset: 0, allRows: true,
    }) : report
    return accountingExport(type, data, month, context)
  }
  return <section className="panel register-panel">
    <div className="table-tabs report-tabs" role="group" aria-label="Accounting report">{reports.map(([key, label]) => <button key={key} aria-pressed={key === type} className={key === type ? "selected" : ""} onClick={() => setType(key)}>{label}</button>)}</div>
    {error ? <div className="panel-body"><Notice danger>{error}</Notice></div> : !report ? <p className="panel-body subtle" role="status">Loading journal…</p> : <>
      <div className="panel-head report-head"><div><h2>{reportName}</h2><p>{monthLabel(month)}</p></div>{headline !== undefined && <div className="report-balance"><span>{type === "trial_balance" ? (report.balanced ? "Balanced · closing debits" : "Closing debits") : type === "profit_and_loss" ? "Net profit" : type === "balance_sheet" ? "Total assets" : "Closing balance"}</span><strong>{money(headline)}</strong></div>}
        <ReportExport key={`${type}-${month}`} load={load} /></div>
      {!report.rows.length ? <Empty title="No journal entries in this report">Post a transaction or select a different period.</Empty>
        : <div className="table-scroll"><table className="ledger-table"><thead>
          {cash ? <tr><th>Reference</th><th>Date</th><th className="numeric">Receipts</th><th className="numeric">Payments</th><th className="numeric">Balance</th></tr>
            : <tr><th>Account</th>{type === "trial_balance" ? <><th className="numeric">Closing debit</th><th className="numeric">Closing credit</th></> : <th className="numeric">Amount</th>}</tr>}
        </thead><tbody>{report.rows.map((row, index) => <tr key={row.sourceId ?? row.accountCode ?? index}>
          {cash ? <><td>{row.reference ?? "Payment"}</td><td>{row.postingDate ? dayLabel(row.postingDate) : "—"}</td><td className="numeric">{money(row.receiptsPaise ?? 0)}</td><td className="numeric">{money(row.paymentsPaise ?? 0)}</td><td className="numeric amount">{money(row.runningBalancePaise ?? 0)}</td></>
            : <><td>{row.accountName}</td>{type === "trial_balance" ? <><td className="numeric">{money(row.closing?.debitPaise ?? 0)}</td><td className="numeric">{money(row.closing?.creditPaise ?? 0)}</td></> : <td className="numeric amount">{money(row.amountPaise ?? 0)}</td>}</>}
        </tr>)}</tbody></table></div>}
    </>}
  </section>
}

function gstTotal(amounts: Amounts) { return amounts.cgstPaise + amounts.sgstPaise + amounts.utgstPaise + amounts.igstPaise }

export function GstWorkspace({ month, sample, canWrite, openDocument, context }: { month: string; sample: boolean; canWrite: boolean; openDocument: (id: string) => void; context: ReportContext }) {
  const [amending, setAmending] = useState(false)
  const [reconcilingIff, setReconcilingIff] = useState(false)
  const [review, setReview] = useState<FilingReview | null>(sample ? sampleReview(month) : null)
  const [turnover, setTurnover] = useState("")
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const [frequency, setFrequency] = useState<FilingFrequency | null>(sample ? "monthly" : null)
  const [frequencyDraft, setFrequencyDraft] = useState<FilingFrequency | null>(null)
  const [savingFrequency, setSavingFrequency] = useState(false)
  const [frequencyError, setFrequencyError] = useState("")
  const periodMonth = month + "-01"
  const quarterStart = shiftMonth(month, -((Number(month.slice(5)) - 1) % 3))
  const quarterEnd = shiftMonth(quarterStart, 2)
  const periodLabel = frequency === "quarterly"
    ? `${monthLabel(quarterStart)} to ${monthLabel(quarterEnd)}`
    : monthLabel(month)

  useEffect(() => {
    if (sample) return
    let active = true
    call<FilingFrequency>("get_gstr1_filing_frequency", { month: periodMonth }).then(
      value => { if (active) setFrequency(value) },
      reason => { if (active) setFrequencyError(errorText(reason)) },
    )
    return () => { active = false }
  }, [sample, periodMonth])

  async function saveFrequency() {
    if (!frequencyDraft || frequencyDraft === frequency || savingFrequency) return
    setSavingFrequency(true)
    setFrequencyError("")
    setReview(null)
    try {
      await call("set_gstr1_filing_frequency", { month: periodMonth, frequency: frequencyDraft })
      setFrequency(frequencyDraft)
      setFrequencyDraft(null)
    } catch (reason) { setFrequencyError(errorText(reason)) }
    finally { setSavingFrequency(false) }
  }

  async function run() {
    setBusy(true)
    setError("")
    setReview(null)
    try {
      const input = { month: periodMonth, precedingAggregateTurnoverPaise: turnover ? decimalUnits(turnover, 2, "turnover") : null }
      setReview(sample ? sampleReview(month) : await call<FilingReview>("gstr1_preflight", { input }))
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }
  const selectedReview = review?.month.startsWith(month) ? review : null
  const reconciliation = selectedReview ? reconciliationRows(selectedReview) : []
  const preview = selectedReview?.previewJson
  const filingMonth = selectedReview?.filingMonth?.slice(0, 7) ?? month
  const fiscalYear = Number(fiscalStart(month).slice(0, 4))
  const historicalOnly = selectedReview?.issues.some((issue) => issue.code === "historical_hsn_profile_unverified")
  const canAmend = !!context.gstin && (!!preview ||
    !!selectedReview && selectedReview.issues.some(issue => issue.code === "preview_empty_period") &&
    selectedReview.issues.every(issue => ["preview_empty_period", "unverified_gstn_schema"].includes(issue.code)))
  function downloadPreview() {
    if (!preview) return
    const url = URL.createObjectURL(new Blob([preview], { type: "application/json" }))
    const link = document.createElement("a")
    link.href = url
    link.download = `ledgerlit-gstr1-preview-${filingMonth}.json`
    document.body.append(link)
    link.click()
    link.remove()
    window.setTimeout(() => URL.revokeObjectURL(url), 1000)
  }
  return <div className="stack">
    <section className="panel">
      <div className="panel-head"><div><h2>GSTR-1 preflight</h2><p>Review outward documents for {periodLabel}</p></div></div>
      {!sample && <div className="panel-body">
        {canWrite && frequency ? <div className="inline-form">
          <Field label="GSTR-1 filing frequency" hint={`Match the GST Portal setting from ${monthLabel(quarterStart)} onward.`}>
            <select value={frequencyDraft ?? frequency} disabled={busy || savingFrequency}
              onChange={event => { setFrequencyDraft(event.target.value as FilingFrequency); setReview(null); setFrequencyError("") }}>
              <option value="monthly">Monthly</option><option value="quarterly">Quarterly (QRMP)</option>
            </select>
          </Field>
          {frequencyDraft && frequencyDraft !== frequency && <Button disabled={busy || savingFrequency} onClick={() => void saveFrequency()}>
            {savingFrequency ? "Saving…" : "Save filing frequency"}
          </Button>}
        </div> : frequency && <p className="subtle">{frequency === "quarterly" ? "Quarterly (QRMP)" : "Monthly"} filing</p>}
        {frequencyError && <Notice danger>{frequencyError}</Notice>}
      </div>}
      <form className="panel-body inline-form" onSubmit={(event) => { event.preventDefault(); void run() }}>
        <Field label="Previous year aggregate turnover (₹)" hint={`Use FY ${fiscalYear - 1}–${fiscalYear} to check HSN/SAC length`}><input inputMode="decimal" value={turnover} disabled={busy} onChange={(event) => { setTurnover(event.target.value); setReview(null); setError("") }} placeholder="Enter amount" /></Field>
        <Button type="submit" variant="primary" disabled={busy || savingFrequency || !frequency || !!frequencyDraft && frequencyDraft !== frequency}><ClipboardCheck />{busy ? "Checking…" : "Run preflight"}</Button>
      </form>
      {error && <div className="panel-body"><Notice danger>{error}</Notice></div>}
    </section>
    {!sample && <section className="panel">
      <div className="panel-head">
        <div><h2>GSTR-1 JSON preview</h2><p>{frequency === "quarterly" ? "Quarterly export for review" : "Monthly export for review"}</p></div>
        <div className="page-actions">
          {canAmend && <Button onClick={() => setAmending(true)}>Prepare amendments</Button>}
          {selectedReview?.iffBooks && context.gstin && <Button onClick={() => setReconcilingIff(true)}>Reconcile filed IFF</Button>}
          {preview && <Button onClick={downloadPreview}>Download preview</Button>}
        </div>
      </div>
      <div className="panel-body">
        {frequency === "quarterly" && <p className="subtle">The preview covers all three months. Use IFF reconciliation to review documents already furnished before uploading.</p>}
        {preview ? <details><summary>View generated JSON</summary><pre>{preview}</pre></details>
          : <p className="subtle">{busy ? "Checking this period…" : historicalOnly ? "For months before May 2021, use the historical books reconciliation below." : selectedReview ? "Review the checklist for the issues blocking this preview." : "Run preflight to check whether this period can generate a preview."}</p>}
      </div>
    </section>}
    {!sample && <section className="panel panel-body">
      <GstFilingRecord key={frequency ?? "loading"} month={month} form="gstr1" canWrite={canWrite} />
    </section>}
    {amending && context.gstin && <Gstr1AmendmentForm gstin={context.gstin} month={filingMonth} periodStart={selectedReview?.from?.slice(0, 7) ?? month}
      current={preview ?? null} onClose={() => setAmending(false)} />}
    {reconcilingIff && selectedReview?.iffBooks && context.gstin && <IffReconciliation books={selectedReview.iffBooks}
      firstMonth={quarterStart} lastMonth={quarterEnd} context={{ ...context, gstin: context.gstin }}
      onClose={() => setReconcilingIff(false)} />}
    {selectedReview && <>
      <section className="panel">
        <div className="panel-head"><div><h2>Books reconciliation</h2><p>{selectedReview.documentsReviewed} documents reviewed
          {selectedReview.cancelledInvoices ? ` · ${selectedReview.cancelledInvoices} cancelled` : ""}</p></div><ReportExport load={() => reconciliationExport(selectedReview, filingMonth, context)} /></div>
        <div className="table-scroll"><table className="ledger-table"><thead><tr><th>Source</th><th className="numeric">Net value</th><th className="numeric">GST</th></tr></thead><tbody>
          {reconciliation.map(([label, amounts]) =>
            <tr key={label} className={label === "Difference" ? "total-row" : ""}><td>{label}</td><td className="numeric">{money(amounts.netPaise)}</td><td className="numeric">{money(gstTotal(amounts))}</td></tr>)}
        </tbody></table></div>
      </section>
      {selectedReview.hsnPreview && <section className="panel">
        <div className="panel-head"><div><h2>HSN/SAC summary preview</h2><p>{selectedReview.hsnPreview.length} summary rows from lines with verified codes</p></div>
          <ReportExport load={() => hsnExport(selectedReview, filingMonth, context)} /></div>
      </section>}
      <section className="panel"><div className="panel-head"><div><h2>Checklist</h2><p>{selectedReview.splitB2bB2c ? "Separate B2B and B2C HSN/SAC review" : "Combined HSN/SAC review"}</p></div></div>
        <div className="check-list">{selectedReview.issues.length ? selectedReview.issues.map((issue, index) =>
          <div className="check-row" key={`${issue.code}-${index}`}><CircleAlert /><div><strong>{issue.message}</strong>{issue.documentNumber && <small>{issue.documentNumber}{issue.linePosition ? ` · Line ${issue.linePosition}` : ""}</small>}</div>
            {issue.documentId && <Button variant="quiet" onClick={() => openDocument(issue.documentId!)}>View document</Button>}
          </div>) : <div className="check-row"><Check /><strong>All local checks passed</strong></div>}</div>
      </section>
    </>}
  </div>
}

export function AuditLog({ sample, open, revision }: { sample: boolean; open: (audit: AuditEvent) => void; revision: number }) {
  const [rows, setRows] = useState<AuditEvent[] | null>(sample ? sampleAudit : null)
  const [error, setError] = useState("")
  useEffect(() => {
    if (sample) return
    let active = true
    call<AuditEvent[]>("list_audit_events", { limit: 100, offset: 0 }).then(
      (data) => { if (active) setRows(data) }, (reason) => { if (active) setError(errorText(reason)) },
    )
    return () => { active = false }
  }, [sample, revision])
  return <section className="panel">
    {error ? <div className="panel-body"><Notice danger>{error}</Notice></div> : rows === null ? <p className="panel-body subtle" role="status">Loading audit history…</p>
      : !rows.length ? <Empty title="No recorded changes" />
        : <div className="table-scroll"><table className="ledger-table"><thead><tr><th scope="col">Record</th><th scope="col">Action</th><th scope="col">Date</th><th scope="col">Reason</th></tr></thead>
          <tbody>{rows.map((row) => <tr key={row.id}><td><button className="document-link" onClick={() => open(row)}><span className="document-icon"><FileText /></span>{titleCase(row.entityType)}</button></td>
            <td>{titleCase(row.action)}</td><td>{dayLabel(row.createdAt)}</td><td className="subtle">{row.reason ?? "—"}</td></tr>)}</tbody>
        </table></div>}
  </section>
}
import { GstFilingRecord } from "./gst-filing-record"

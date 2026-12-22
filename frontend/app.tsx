import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react"
import { TransactionDrafts, type DraftKind, type SavedDraft } from "./transaction-drafts"
import { PaymentForm, type PaymentStart } from "./payment-form"
import { BillPaymentTerms } from "./bill-payment-terms"
import { DocumentSearch } from "./document-search"
import { CustomerReceiptExport } from "./customer-receipt"
import { PaymentReminder } from "./payment-reminder"
import { OverviewBackupStatus } from "./overview-backup"
import { BillPaymentHistory, ReversePaymentForm, SupplierCreditRecord, type HistoryEntry } from "./payment-history"
import { MasterImport } from "./master-import"
import { invoke } from "@tauri-apps/api/core"
import { getCurrentWindow } from "@tauri-apps/api/window"
import { BankReconciliation } from "./bank-reconciliation"
import type { CorrectionSide } from "./correction-review"
import { OwnerRecoverySettings, RecoveryCodeView } from "./owner-recovery"
import { AppVersion } from "./app-version"
import { ArrowRightIcon as ArrowRight, BookOpenTextIcon as BookOpen, BuildingsIcon as Building2, CalendarDotsIcon as CalendarDays, CheckIcon as Check, CaretDownIcon as ChevronDown, CaretLeftIcon as ChevronLeft, CaretRightIcon as ChevronRight, CaretUpDownIcon as ChevronsUpDown, ClipboardTextIcon as ClipboardCheck, FileTextIcon as FileText, SquaresFourIcon as LayoutDashboard, ListChecksIcon as ListChecks, PackageIcon as Package, PlusIcon as Plus, ReceiptIcon as ReceiptText, MagnifyingGlassIcon as Search, SlidersHorizontalIcon as Settings2, ShieldCheckIcon as ShieldCheck, UsersThreeIcon as Users, WalletIcon as Wallet, XIcon as X } from "@phosphor-icons/react"
import { Button, Empty, Field, Notice, Overlay } from "./components"
import { AccessForm, MasterForm, masterTitle, TransactionForm, type MasterKind } from "./forms"
import { Accounting, AuditLog, GstWorkspace, Inventory, Overview, Parties, Register, type ReportKind } from "./views"
import { call, dayLabel, documentName, errorText, mainStockLocation, money, monthLabel, monthRange, native, quantity, shiftMonth, titleCase, today, type Account, type AuditEvent, type Party, type Period, type Product, type RegisterRow, type Workspace } from "./data"
import { sampleAccount, sampleMonth, samplePeriod, sampleWorkspace } from "./sample"
import { MoonStarsIcon, SunIcon } from "@phosphor-icons/react"
import { AppearanceSettings, useAppearance } from "./appearance"
import { CreditNoteForm } from "./credit-note"
import { createPortal, flushSync } from "react-dom"
import { PrintDocument } from "./document-print"
import { invoicePrintData } from "./invoice-print-data"
import { InvoiceDesignSettings } from "./invoice-design"
import { BackupSettings } from "./backup"
import { YearEndClose } from "./year-end-close"
import { ReverseCharge } from "./reverse-charge"
import { PurchaseItc } from "./purchase-itc"
import { PurchaseCreditForm, PurchaseCredits } from "./purchase-credit"
import { OpeningBalanceForm, OutstandingReport, PartyStatement } from "./party-reports"
import { StockByLocation, StockCountForm, StockLedger, StockTransferForm } from "./stock"
import { ArchiveBoxIcon } from "@phosphor-icons/react"
import { AuditorPackForm } from "./auditor-pack-form"
import { Gstr2bReconciliation } from "./gstr2b-reconciliation"
import { Gstr3bWorkingReport } from "./gstr3b-working-report"
import { EInvoiceExport } from "./einvoice-export"
import { InvoiceCancellationForm } from "./invoice-cancellation"
import { CustomerRefundForm } from "./customer-refund"
import { CustomerAdvances } from "./customer-advances"
import { Quotations, type Quotation } from "./quotations"
import { TemplateSelect, type DocumentTemplate } from "./document-templates"
import { ConfirmSalesOrder, SalesOrders, type SalesOrder } from "./sales-orders"
import { ReorderPlanner } from "./reorder-planner"
import { StockActivity, type StockActivityFilter } from "./stock-activity"
import { StockValuationReport } from "./stock-valuation"
import { StockExpiryReport } from "./stock-expiry"
import { BatchStockCounts, type BatchStart } from "./batch-stock-counts"
import { WarehouseCounts } from "./warehouse-counts"
import { ProductMarginReport } from "./product-margins"
import { PurchaseOrderDrafts } from "./purchase-order-drafts"
import { ChartBarIcon, GlobeHemisphereEastIcon } from "@phosphor-icons/react"
import { BusinessAnalytics } from "./business-analytics"
import { BusinessLabels, CustomerFollowUps, CustomerWorkspace } from "./customer-business"
import { SupplierAccount, type SupplierTab } from "./supplier-account"
import { PaymentCalendar } from "./payment-calendar"
import { OnlineDemo } from "./online-demo"
import { OnlineMigration } from "./online-migration"

const onlineWorkspaceOrigin = import.meta.env.VITE_LEDGERLIT_ONLINE_WORKSPACE_URL || "https://ledgerlit.shihaabtech.in"
const ownerWorkspaceOrigin = import.meta.env.VITE_LEDGERLIT_OWNER_WORKSPACE_URL

const menus = [
  { name: "Workspace", items: [
    { id: "overview", label: "Overview", icon: LayoutDashboard },
    { id: "sales", label: "Sales", icon: FileText },
    { id: "quotations", label: "Quotations", icon: FileText },
    { id: "orders", label: "Sales orders", icon: ClipboardCheck },
    { id: "purchases", label: "Purchases", icon: ReceiptText },
    { id: "inventory", label: "Inventory", icon: Package },
    { id: "parties", label: "Parties", icon: Users },
  ] },
  { name: "Finance", items: [
    { id: "payments", label: "Payments", icon: Wallet },
    { id: "payment-calendar", label: "Payment calendar", icon: CalendarDays },
    { id: "accounting", label: "Accounting", icon: BookOpen },
    { id: "analytics", label: "Business analytics", icon: ChartBarIcon },
    { id: "gst", label: "GST workspace", icon: ClipboardCheck },
    { id: "audit", label: "Audit log", icon: ShieldCheck },
  ] },
] as const
const settings = { id: "settings", label: "Settings", icon: Settings2 } as const
const allPages = [...menus.flatMap((group) => group.items.map((item) => item)), settings]
type View = typeof allPages[number]["id"]
type Drawer = { kind: "master-import"; entity: "products" | "customers" } | { kind: "access" | "search" | "month" | "sale" | "purchase" | "outstanding" }
  | { kind: "payment"; initial?: PaymentStart; fromCalendar?: boolean }
  | { kind: "document-search"; initialKind?: "sale" | "purchase" }
  | { kind: "owner-recovery-code"; code: string }
  | { kind: "transaction-drafts"; documentKind: DraftKind }
  | { kind: "resume-draft"; draft: SavedDraft }
  | { kind: "quotation-invoice"; quote: Quotation }
  | { kind: "confirm-sales-order"; quote: Quotation }
  | { kind: "sales-order-invoice"; order: SalesOrder }
  | { kind: "replacement"; row: RegisterRow; snapshot: RecordData; correctionOriginalId?: string }
  | { kind: "bank-reconciliation"; month: string }
  | { kind: "master"; master: MasterKind; productId?: string; editingParty?: Party }
  | { kind: "document"; row: RegisterRow; returnTo?: RegisterRow; supplierAccount?: { party: Party; tab: SupplierTab } }
  | { kind: "reverse-payment"; row: RegisterRow; returnTo?: RegisterRow }
  | { kind: "supplier-credit-record"; id: string; returnTo: RegisterRow }
  | { kind: "credit-note"; row: RegisterRow; snapshot: RecordData }
  | { kind: "cancel-invoice"; row: RegisterRow }
  | { kind: "edit-document"; row: RegisterRow; error?: string }
  | { kind: "customer-refund"; row: RegisterRow; maximum: number }
  | { kind: "customer-advances" }
  | { kind: "year-end-close" }
  | { kind: "reverse-charge" }
  | { kind: "purchase-itc" }
  | { kind: "purchase-credit"; row: RegisterRow; lines: RecordData[] }
  | { kind: "party-statement"; party: Party; supplierTab?: SupplierTab }
  | { kind: "customer-workspace"; party: Party }
  | { kind: "supplier-account"; party: Party; tab?: SupplierTab }
  | { kind: "customer-follow-ups"; dueOnly?: boolean }
  | { kind: "stock"; stock: Product }
  | { kind: "reorder-planner"; productId?: string }
  | { kind: "purchase-order-drafts"; createdIds?: string[] }
  | { kind: "stock-activity"; productId?: string; initialFilter?: StockActivityFilter }
  | { kind: "stock-valuation"; productId?: string }
  | { kind: "stock-expiry" }
  | { kind: "batch-stock-counts"; initial?: BatchStart }
  | { kind: "warehouse-counts" }
  | { kind: "product-margins"; productId?: string; initialLow?: boolean }
  | { kind: "stock-count"; stock: Product; adjustment?: "add" | "subtract" }
  | { kind: "stock-transfer"; stock: Product }
  | { kind: "audit"; event: AuditEvent }
  | { kind: "auditor-pack"; month: string }
  | { kind: "gstr2b"; month: string }
  | { kind: "gstr3b-report"; month: string }
type SampleChange = { row: RegisterRow; net: number }
type RecordData = Record<string, unknown>

const noPeriod: Period = { salesPaise: 0, purchasesPaise: 0, receivablePaise: 0, payablePaise: 0, documents: 0, rows: [], trend: [] }
const emptyWorkspace: Workspace = { name: "", stateCode: "", gstin: null, taxpayerType: "unregistered", parties: [], products: [], series: [] }
const detailCommands = { sale: "get_sales_invoice", purchase: "get_purchase_bill", credit: "get_sales_credit_note", payment: "get_payment" }

function initials(name: string) { return name.trim().split(/\s+/).slice(0, 2).map((word) => word[0]?.toUpperCase()).join("") }

export function App() {
  const [view, navigate] = useState<View>("overview")
  const [onlineOpen, setOnlineOpen] = useState(false)
  const [selectedOrderId, setSelectedOrderId] = useState<string>()
  const [initialReport, setInitialReport] = useState<ReportKind>("trial_balance")
  const { theme, preference, chooseAppearance } = useAppearance()
  const mainContent = useRef<HTMLElement>(null)
  useLayoutEffect(() => {
    if (mainContent.current) mainContent.current.scrollTop = 0
  }, [view])
  const [loginRestore, setLoginRestore] = useState(false)
  const [reminderParty, setReminderParty] = useState<Party | null>(null)
  const [reversalBusy, setReversalBusy] = useState(false)
  const [transactionBusy, setTransactionBusy] = useState(false)
  const [inlineMaster, setInlineMaster] = useState<MasterKind | null>(null)
  const [account, setAccount] = useState(sampleAccount)
  const [companyName, setCompanyName] = useState(sampleWorkspace.name)
  const [sample, setSample] = useState(true)
  const [month, setMonth] = useState(sampleMonth)
  const [workspace, setWorkspace] = useState<Workspace | null>(null)
  const [localPeriod, setLocalPeriod] = useState<{ month: string; data: Period } | null>(null)
  const [drawer, setDrawer] = useState<Drawer | null>(null)
  const [creditBusy, setCreditBusy] = useState(false)
  const [cancelBusy, setCancelBusy] = useState(false)
  const [refundBusy, setRefundBusy] = useState(false)
  const [advanceBusy, setAdvanceBusy] = useState(false)
  const [stockBusy, setStockBusy] = useState(false)
  const [packBusy, setPackBusy] = useState(false)
  const [gstr2bBusy, setGstr2bBusy] = useState(false)
  const [changes, setChanges] = useState<SampleChange[]>([])
  const [revision, setRevision] = useState(0)
  const [toast, setToast] = useState("")
  const [error, setError] = useState("")
  const [loading, setLoading] = useState(false)
  const [dueQuoteFollowUps, setDueQuoteFollowUps] = useState(0)
  const [dueCustomerFollowUps, setDueCustomerFollowUps] = useState(0)
  const [deadStockAlerts, setDeadStockAlerts] = useState(0)
  const [lowMarginAlerts, setLowMarginAlerts] = useState(0)
  const [expiryAlerts, setExpiryAlerts] = useState(0)
  const [purchaseOrderBusy, setPurchaseOrderBusy] = useState(false)
  const day = sample ? monthRange(month).through : today()
  const canWrite = account.role === "owner"
  const inventoryOpen = view === "inventory"
  const currentWorkspace = sample ? sampleWorkspace : workspace ?? emptyWorkspace
  const reportContext = { companyName, gstin: currentWorkspace.gstin, sample }
  const locations = currentWorkspace.locations ?? [mainStockLocation]
  const period = useMemo(() => {
    if (!sample) return localPeriod?.month === month ? localPeriod.data : noPeriod
    const initial = samplePeriod(month)
    for (const change of changes.filter(({ row }) => row.date.startsWith(month))) {
      initial.rows = [change.row, ...initial.rows]
      const { row, net } = change
      if (row.kind === "sale") { initial.salesPaise += net; initial.receivablePaise += row.totalPaise }
      if (row.kind === "purchase") { initial.purchasesPaise += net; initial.payablePaise += row.totalPaise }
      if (row.kind === "payment") initial.receivablePaise = Math.max(0, initial.receivablePaise - row.totalPaise)
      if (row.kind === "sale" || row.kind === "purchase") {
        initial.documents++
        const invoicePoint = initial.trend.find((point) => point.date === row.date)
        const additions = row.kind === "sale" ? { salesPaise: net, purchasesPaise: 0 } : { salesPaise: 0, purchasesPaise: net }
        if (invoicePoint) {
          invoicePoint.salesPaise += additions.salesPaise
          invoicePoint.purchasesPaise += additions.purchasesPaise
        } else initial.trend = [...initial.trend, { date: row.date, ...additions }].sort((a, b) => a.date.localeCompare(b.date))
      }
    }
    initial.rows = [...initial.rows].sort((left, right) => right.date.localeCompare(left.date))
    return initial
  }, [changes, localPeriod, month, sample])

  useEffect(() => {
    if (sample) return
    let active = true
    const refresh = () => {
      call<Workspace>("get_workspace").then((data) => { if (active) setWorkspace(data) },
        (reason) => { if (active) setError(errorText(reason)) })
    }
    refresh()
    const timer = inventoryOpen ? window.setInterval(refresh, 60_000) : undefined
    return () => { active = false; window.clearInterval(timer) }
  }, [sample, account.companyId, revision, inventoryOpen])

  useEffect(() => {
    if (sample || !inventoryOpen) return
    let active = true
    const refresh = () => {
      call<number>("get_dead_stock_alert_count").then(
        count => { if (active) setDeadStockAlerts(count) },
        () => { if (active) setDeadStockAlerts(0) },
      )
      call<number>("get_low_margin_alert_count").then(
        count => { if (active) setLowMarginAlerts(count) },
        () => { if (active) setLowMarginAlerts(0) },
      )
      call<number>("get_expiry_alert_count").then(
        count => { if (active) setExpiryAlerts(count) },
        () => { if (active) setExpiryAlerts(0) },
      )
    }
    refresh()
    const timer = window.setInterval(refresh, 60_000)
    return () => { active = false; window.clearInterval(timer) }
  }, [sample, account.companyId, revision, inventoryOpen])

  useEffect(() => {
    if (sample) return
    let active = true
    setLoading(true)
    call<Period>("get_workspace_period", monthRange(month)).then(
      (data) => { if (active) { setLocalPeriod({ month, data }); setLoading(false) } },
      (reason) => { if (active) { setError(errorText(reason)); setLoading(false) } },
    )
    return () => { active = false }
  }, [sample, account.companyId, month, revision])

  useEffect(() => {
    if (onlineOpen) return
    function shortcut(event: KeyboardEvent) {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
        event.preventDefault()
        setDrawer((previous) => previous?.kind === "search" ? null : previous ?? { kind: "search" })
      }
    }
    window.addEventListener("keydown", shortcut)
    return () => window.removeEventListener("keydown", shortcut)
  }, [onlineOpen])
  useEffect(() => {
    if (!toast) return
    const timer = window.setTimeout(() => setToast(""), 4800)
    return () => window.clearTimeout(timer)
  }, [toast])
  useEffect(() => { document.getElementById("main-content")?.scrollTo(0, 0) }, [view])
  useEffect(() => {
    if (sample || view !== "overview") return
    let active = true
    setDueQuoteFollowUps(0)
    setDueCustomerFollowUps(0)
    const refresh = () => {
      void call<number>("count_due_quotation_follow_ups").then(
        count => { if (active) setDueQuoteFollowUps(count) },
        () => { if (active) setDueQuoteFollowUps(0) },
      )
      void call<unknown[]>("list_customer_follow_ups", { customer: null, dueOnly: true }).then(
        rows => { if (active) setDueCustomerFollowUps(rows?.length ?? 0) },
        () => { if (active) setDueCustomerFollowUps(0) },
      )
    }
    refresh()
    const interval = window.setInterval(refresh, 60_000)
    return () => { active = false; window.clearInterval(interval) }
  }, [sample, view, account.companyId])

  const transactionClose = useRef<(() => Promise<boolean>) | null>(null)
  useEffect(() => {
    if (!native) return
    let closing = false
    const listener = getCurrentWindow().onCloseRequested(async event => {
      if (closing) { event.preventDefault(); return }
      closing = true
      if (transactionClose.current && !await transactionClose.current()) {
        event.preventDefault()
        closing = false
      }
    })
    void listener.catch(console.error)
    return () => { void listener.then(unlisten => unlisten()).catch(() => {}) }
  }, [])

  function close() { setDrawer(null) }
  async function closeTransaction(after = close) {
    if (!transactionClose.current || await transactionClose.current()) after()
  }
  function open(row: RegisterRow) { setDrawer({ kind: "document", row }) }
  function changeView(target: View, report: ReportKind = "trial_balance") {
    setInitialReport(report)
    navigate(target)
    close()
  }
  async function editDocument(row: RegisterRow) {
    const pending: Drawer = { kind: "edit-document", row }
    setDrawer(pending)
    try {
      const snapshot = await call<RecordData>(detailCommands[row.kind], { id: row.id })
      const cancellation = snapshot.cancellation as { date: string } | undefined
      const corrected = snapshot.replacedBy as CorrectionSide | undefined
      if (corrected) {
        setDrawer(current => current === pending ? { kind: "document", row } : current)
        return
      }
      setDrawer(current => current !== pending ? current
        : { kind: "replacement", row: { ...row, cancellationDate: cancellation?.date }, snapshot,
          correctionOriginalId: cancellation ? undefined : row.id })
    } catch (reason) {
      setDrawer(current => current === pending ? { ...pending, error: errorText(reason) } : current)
    }
  }
  function master(kind: MasterKind, productId?: string) { setDrawer({ kind: "master", master: kind, productId }) }
  function finish(message: string, row?: RegisterRow, net = 0) {
    close()
    setToast(message)
    setError("")
    if (sample && row) {
      setChanges((previous) => [{ row, net }, ...previous])
      setMonth(row.date.slice(0, 7))
    } else if (!sample) setRevision((value) => value + 1)
  }
  function enterLocal(user: Account, name: string, recoveryCode?: string) {
    setAccount(user)
    setCompanyName(name)
    setWorkspace(null)
    setLocalPeriod(null)
    setError("")
    setSample(false)
    setMonth(today().slice(0, 7))
    changeView("overview")
    if (recoveryCode) setDrawer({ kind: "owner-recovery-code", code: recoveryCode })
  }
  async function enterSample() {
    try { if (native && !sample) await call("sign_out") }
    catch (reason) { setError(errorText(reason)); return }
    setAccount(sampleAccount)
    setCompanyName(sampleWorkspace.name)
    setMonth(sampleMonth)
    setError("")
    setSample(true)
    setLoading(false)
    changeView("overview")
  }
  async function openFilingDocument(id: string) {
    const row = period.rows.find((item) => item.id === id)
    if (row) { open(row); return }
    if (sample) { setToast("Choose October 2026 to see this sample document"); return }
    try {
      const [invoice, note] = await Promise.allSettled([call<RecordData>("get_sales_invoice", { id }), call<RecordData>("get_sales_credit_note", { id })])
      const record = invoice.status === "fulfilled" ? invoice.value : note.status === "fulfilled" ? note.value : null
      if (!record) throw new Error("The document could not be opened.")
      const party = record.customer as RecordData | undefined
      open({ id, kind: invoice.status === "fulfilled" ? "sale" : "credit",
        reference: String(record.invoiceNumber ?? record.noteNumber ?? "Document"), date: String(record.noteDate ?? record.invoiceDate),
        totalPaise: Number(record.totalPaise ?? 0), party: String(party?.name ?? "Customer") })
    } catch (reason) { setError(errorText(reason)) }
  }
  async function openGstr3bDocument(id: string, kind: Exclude<RegisterRow["kind"], "payment">) {
    const row = period.rows.find(item => item.id === id && item.kind === kind)
    if (row) { open(row); return }
    const record = await call<RecordData>(detailCommands[kind], { id })
    const party = (record.customer ?? record.supplier) as RecordData | undefined
    open({ id, kind, reference: String(record.invoiceNumber ?? record.noteNumber ?? record.supplierReference),
      date: String(record.invoiceDate ?? record.noteDate ?? record.billDate),
      totalPaise: Number(record.totalPaise ?? record.payablePaise ?? 0), party: String(party?.name ?? "—") })
  }

  function openBillHistory(row: RegisterRow, entry: HistoryEntry) {
    if (entry.kind === "payment" || entry.kind === "payment_reversal") {
      setDrawer({ kind: "document", row: { id: entry.recordId, kind: "payment", reference: entry.reference || "Payment",
        date: entry.recordDate, party: row.party, totalPaise: entry.documentTotalPaise }, returnTo: row })
    } else if (entry.kind === "sales_credit") {
      void openGstr3bDocument(entry.recordId, "credit").catch(reason => setError(errorText(reason)))
    } else if (entry.kind === "advance_applied") {
      setDrawer({ kind: "customer-advances" })
    } else {
      setDrawer({ kind: "supplier-credit-record", id: entry.recordId, returnTo: row })
    }
  }

  const page = allPages.find((item) => item.id === view)!
  const pageDescription: Record<View, string> = {
    overview: `${companyName} · ${monthLabel(month)}`, sales: "Invoices and sales credit notes", quotations: "Customer quotations and revisions",
    orders: "Confirmed orders and warehouse reservations",
    purchases: "Supplier bills and inventory receipts", inventory: "Current FIFO stock balances",
    parties: "Customers and suppliers", payments: "Customer receipts and supplier payments",
    "payment-calendar": `Unpaid invoices and supplier bills · ${dayLabel(day)}`,
    accounting: "Journal summaries and cash and bank books", analytics: "Sales, purchases and customer performance", gst: "Filing checks and books reconciliation",
    audit: "Recorded changes in this company", settings: "Company and access preferences",
  }
  const rangeViews: View[] = ["overview", "sales", "purchases", "payments", "accounting", "gst"]
  const headerAction = canWrite ? {
    overview: <Button variant="primary" onClick={() => setDrawer({ kind: "sale" })}><Plus />New invoice</Button>,
    sales: <>{!sample && <Button onClick={() => setDrawer({ kind: "transaction-drafts", documentKind: "sale" })}>Drafts</Button>}
      <Button variant="primary" onClick={() => setDrawer({ kind: "sale" })}><Plus />New invoice</Button></>,
    purchases: <>{!sample && <Button onClick={() => setDrawer({ kind: "transaction-drafts", documentKind: "purchase" })}>Drafts</Button>}
      <Button variant="primary" onClick={() => setDrawer({ kind: "purchase" })}><Plus />New purchase</Button></>,
    inventory: <>{!sample && <Button onClick={() => setDrawer({ kind: "master-import", entity: "products" })}>Import products</Button>}{!sample && <Button onClick={() => master("location")}><Plus />Add location</Button>}
      <Button variant="primary" onClick={() => master("product")}><Plus />Add item</Button></>,
    parties: <>{!sample && <Button onClick={() => setDrawer({ kind: "master-import", entity: "customers" })}>Import customers</Button>}<Button onClick={() => master("supplier")}>Add supplier</Button><Button variant="primary" onClick={() => master("customer")}><Plus />Add customer</Button></>,
    payments: <>{!sample && <Button onClick={() => setDrawer({ kind: "customer-advances" })}>Customer advances</Button>}
      <Button variant="primary" onClick={() => setDrawer({ kind: "payment" })}><Plus />Record payment</Button></>,
    quotations: null, orders: null, "payment-calendar": null, accounting: null, analytics: null, gst: null, audit: null, settings: null,
  }[view] : null

  if (native && sample) return <Overlay center locked title={loginRestore ? "Restore your books" : "Sign in to LedgerLit"} onClose={() => {}}>
    {loginRestore ? <><BackupSettings signedIn={false} onRestored={() => setLoginRestore(false)} />
      <div className="drawer-actions"><Button onClick={() => setLoginRestore(false)}>Back to sign in</Button></div></> :
      <AccessForm sample day={today()} account={account} onLocal={enterLocal} onSample={() => {}} close={() => {}} requiredLogin openRestore={() => setLoginRestore(true)} />}
  </Overlay>

  if (onlineOpen) return <OnlineDemo origin={ownerWorkspaceOrigin || onlineWorkspaceOrigin} ownerWorkspace={Boolean(ownerWorkspaceOrigin)} onBack={() => setOnlineOpen(false)} />

  return <div className="desktop-shell">
    <aside className="sidebar" aria-label="Main navigation">
      <div className="brand"><span className="brand-mark"><BookOpen weight="duotone" /></span><span className="brand-name">LedgerLit<span>.</span></span></div>
      <button className="company-switch" aria-label="Switch workspace" onClick={() => setDrawer({ kind: "access" })}>
        <span className="company-avatar">{initials(companyName.replace(/ Co\.$/, ""))}</span>
        <span className="company-text"><strong>{companyName}</strong><small>{sample ? "Sample workspace" : "Local workspace"}</small></span><ChevronsUpDown />
      </button>
      <nav className="navigation">{menus.map((group) => <div className="nav-group" key={group.name}>
        <span className="nav-heading">{group.name}</span>
        {group.items.map(({ id, label, icon: Icon }) => <button key={id} className={view === id ? "nav-item current" : "nav-item"}
          aria-current={view === id ? "page" : undefined} aria-label={label} title={label} onClick={() => changeView(id)}><Icon weight={view === id ? "duotone" : "regular"} /><span>{label}</span></button>)}
      </div>)}</nav>
      <div className="sidebar-bottom">
        {native && <button className="nav-item" aria-label="Online workspace" title="Online workspace"
          onClick={() => void closeTransaction(() => { close(); setOnlineOpen(true) })}><GlobeHemisphereEastIcon /><span>Online workspace</span></button>}
        <button className={view === "settings" ? "nav-item current" : "nav-item"} aria-label="Settings" title="Settings" aria-current={view === "settings" ? "page" : undefined} onClick={() => changeView("settings")}><Settings2 /><span>Settings</span></button>
        <button className="account-switch" onClick={() => setDrawer({ kind: "access" })} title="Switch account"><span className="person-avatar">{initials(account.displayName)}</span>
          <span className="account-text"><strong>{account.displayName}</strong><small>{titleCase(account.role)}</small></span><ChevronDown /></button>
      </div>
    </aside>
    <div className="desktop-main">
      <header className="topbar">
        <div className="breadcrumbs"><Building2 /><button onClick={() => changeView("overview")}>Workspace</button><ChevronRight /><span>{page.label}</span></div>
        <div className="topbar-actions">
          <button className="search-trigger" onClick={() => setDrawer({ kind: "search" })} aria-label="Search workspace"><Search /><span>Search</span><kbd>Ctrl K</kbd></button>
          <button type="button" className="icon-button theme-button" aria-label={theme === "light" ? "Switch to dark theme" : "Switch to light theme"}
            title={theme === "light" ? "Switch to dark theme" : "Switch to light theme"} onClick={() => chooseAppearance(theme === "light" ? "dark" : "light")}>
            <span key={theme}>{theme === "light" ? <MoonStarsIcon /> : <SunIcon />}</span>
          </button>
          <button className="mode-button" onClick={() => setDrawer({ kind: "access" })}><i /><span>{sample ? "Sample data" : "Local books"}</span><ChevronDown /></button>
        </div>
      </header>
      <main ref={mainContent} className="main-content" id="main-content">
        <div key={`heading-${view}`} className="page-heading"><div><h1>{page.label}</h1><p>{pageDescription[view]}</p></div>
          <div className="page-actions">
            {rangeViews.includes(view) && <Button className="month-button" onClick={() => setDrawer({ kind: "month" })}><CalendarDays />{monthLabel(month)}<ChevronDown /></Button>}
            {headerAction}
            {!sample && (view === "sales" || view === "purchases") && <Button onClick={() => setDrawer({ kind: "document-search", initialKind: view === "sales" ? "sale" : "purchase" })}>Search all dates</Button>}
            {view === "accounting" && !sample && <Button onClick={() => setDrawer({ kind: "year-end-close" })}>Year-end close</Button>}
            {view === "accounting" && !sample && <Button onClick={() => setDrawer({ kind: "bank-reconciliation", month })}>Bank reconciliation</Button>}
            {view === "gst" && !sample && workspace && <Button onClick={() => setDrawer({ kind: "auditor-pack", month })}>
              <ArchiveBoxIcon />Auditor pack
            </Button>}
            {view === "gst" && !sample && workspace && <Button onClick={() => setDrawer({ kind: "gstr2b", month })}>Reconcile GSTR-2B</Button>}
            {view === "gst" && !sample && workspace && <Button onClick={() => setDrawer({ kind: "gstr3b-report", month })}>GSTR-3B report</Button>}
            {view === "gst" && !sample && workspace && <Button onClick={() => setDrawer({ kind: "reverse-charge" })}>Reverse-charge GST</Button>}
            {view === "gst" && !sample && workspace && <Button onClick={() => setDrawer({ kind: "purchase-itc" })}>ITC register</Button>}
          </div>
        </div>
        {error && <Notice danger>{error}</Notice>}
        {!sample && view === "overview" && dueQuoteFollowUps > 0 && <Notice>
          <Button onClick={() => changeView("quotations")}>{dueQuoteFollowUps} quotation {dueQuoteFollowUps === 1 ? "follow-up" : "follow-ups"} due</Button>
        </Notice>}
        {!sample && view === "overview" && dueCustomerFollowUps > 0 && <Notice>
          <Button onClick={() => setDrawer({ kind: "customer-follow-ups", dueOnly: true })}>{dueCustomerFollowUps} customer {dueCustomerFollowUps === 1 ? "follow-up" : "follow-ups"} due</Button>
        </Notice>}
        {!sample && (!workspace || (loading && rangeViews.includes(view)))
          ? <section className="panel panel-body subtle" role="status">Loading company books…</section>
          : <div key={view} className="view-content">
            {view === "overview" && <Overview period={period} month={month} sample={sample} theme={theme} open={open} openRegister={changeView}
              openBalanceSheet={() => changeView("accounting", "balance_sheet")} openGst={() => changeView("gst")}
              backupStatus={!sample && native && canWrite ? <OverviewBackupStatus day={day} onSettings={() => changeView("settings")} /> : undefined} />}
            {view === "sales" && <Register kind="sale" onEdit={canWrite && !sample ? row => void editDocument(row) : undefined} period={period} month={month} context={reportContext} open={open} canWrite={canWrite} onCreate={() => setDrawer({ kind: "sale" })} />}
            {view === "quotations" && (sample ? <Empty title="Quotations are available in your local books" />
              : <Quotations key={account.companyId} workspace={currentWorkspace} day={day} canWrite={canWrite} booksRevision={revision}
                onInvoice={quote => setDrawer({ kind: "quotation-invoice", quote })}
                onOrder={quote => setDrawer({ kind: "confirm-sales-order", quote })}
                openOrder={id => { setSelectedOrderId(id); changeView("orders") }} />)}
            {view === "orders" && (sample ? <Empty title="Sales orders are available in your local books" />
              : <SalesOrders key={account.companyId} selectedId={selectedOrderId} onSelect={setSelectedOrderId}
                revision={revision} canWrite={canWrite} onChanged={() => setRevision(value => value + 1)}
                onInvoice={order => setDrawer({ kind: "sales-order-invoice", order })} />)}
            {view === "purchases" && <Register kind="purchase" onEdit={canWrite && !sample ? row => void editDocument(row) : undefined}
              onPurchaseOrderDrafts={!sample ? () => setDrawer({ kind: "purchase-order-drafts" }) : undefined}
              period={period} month={month} context={reportContext} open={open} canWrite={canWrite} onCreate={() => setDrawer({ kind: "purchase" })} />}
            {view === "payments" && <Register kind="payment" period={period} month={month} context={reportContext} open={open} canWrite={canWrite} onCreate={() => setDrawer({ kind: "payment" })} />}
            {view === "payment-calendar" && (sample ? <Empty title="The payment calendar uses your local books" /> :
              <PaymentCalendar key={account.companyId} day={day} revision={revision} onOpen={open}
                onRecordPayment={canWrite ? initial => setDrawer({ kind: "payment", initial, fromCalendar: true }) : undefined} />)}
            {view === "inventory" && <Inventory workspace={currentWorkspace} context={reportContext}
              onReorder={!sample ? () => setDrawer({ kind: "reorder-planner" }) : undefined}
              onStockActivity={!sample ? (deadOnly) => setDrawer({ kind: "stock-activity", initialFilter: deadOnly ? "dead" : "all" }) : undefined}
              onStockValuation={!sample ? () => setDrawer({ kind: "stock-valuation" }) : undefined}
              onStockExpiry={!sample ? () => setDrawer({ kind: "stock-expiry" }) : undefined}
              onBatchStockCounts={!sample ? () => setDrawer({ kind: "batch-stock-counts" }) : undefined}
              onWarehouseCounts={!sample ? () => setDrawer({ kind: "warehouse-counts" }) : undefined}
              expiryAlerts={expiryAlerts}
              onProductMargins={!sample ? initialLow => setDrawer({ kind: "product-margins", initialLow }) : undefined}
              lowMarginAlerts={lowMarginAlerts}
              deadStockAlerts={deadStockAlerts}
              onAdjust={canWrite && !sample ? (stock, adjustment) => setDrawer({ kind: "stock-count", stock, adjustment }) : undefined} openProduct={(id) => {
              const stock = currentWorkspace.products.find((item) => item.id === id)
              if (stock) setDrawer({ kind: "stock", stock })
            }} />}
            {view === "parties" && <Parties workspace={currentWorkspace} onReminder={!sample && canWrite ? setReminderParty : undefined} onEdit={canWrite && !sample ? (party) => setDrawer({ kind: "master", master: party.kind, editingParty: party }) : undefined}
              onStatement={sample ? undefined : (party) => setDrawer({ kind: "party-statement", party })}
              onCustomer={sample ? undefined : (party) => setDrawer({ kind: "customer-workspace", party })}
              onSupplier={sample ? undefined : (party) => setDrawer({ kind: "supplier-account", party })}
              onFollowUps={sample ? undefined : () => setDrawer({ kind: "customer-follow-ups" })}
              onOutstanding={sample ? undefined : () => setDrawer({ kind: "outstanding" })} />}
            {view === "accounting" && <Accounting month={month} sample={sample} period={period} context={reportContext} initialReport={initialReport} />}
            {view === "analytics" && (sample ? <Empty title="Business analytics use your local books" /> :
              <BusinessAnalytics key={account.companyId} day={day} periodStart={`${month}-01`} context={reportContext} revision={revision} onCustomer={id => {
                const party = currentWorkspace.parties.find(entry => entry.kind === "customer" && entry.id === id)
                if (party) setDrawer({ kind: "customer-workspace", party })
              }} />)}
            {view === "gst" && <GstWorkspace key={`${account.companyId}/${month}`} month={month} sample={sample} canWrite={canWrite} context={reportContext} openDocument={(id) => void openFilingDocument(id)} />}
            {view === "audit" && <AuditLog sample={sample} revision={revision} open={(event) => setDrawer({ kind: "audit", event })} />}
            {view === "settings" && <div className="stack"><AppearanceSettings value={preference} onChange={chooseAppearance} />
              {native && <AppVersion />}
              {native && !sample && canWrite && <OwnerRecoverySettings key={account.companyId} />}
              {native && !sample && canWrite && <OnlineMigration key={account.companyId} />}
              {!sample && canWrite && <BusinessLabels key={account.companyId} products={currentWorkspace.products} />}
              {!sample && canWrite && <InvoiceDesignSettings key={account.companyId} design={currentWorkspace.invoiceDesign}
                onSaved={() => setRevision(value => value + 1)} />}
              {native && (sample || canWrite) && <BackupSettings signedIn={!sample} onRestored={() => {
                setAccount(sampleAccount)
                setCompanyName(sampleWorkspace.name)
                setMonth(sampleMonth)
                setWorkspace(null)
                setLocalPeriod(null)
                setSample(true)
                setError("")
                setLoading(false)
              }} />}
              <section className="panel"><div className="panel-head"><div><h2>Company</h2><p>{companyName}</p></div><Button onClick={() => setDrawer({ kind: "access" })}>Switch workspace</Button></div>
              <div className="panel-body"><dl className="detail-grid"><div><dt>Taxpayer type</dt><dd>{titleCase(currentWorkspace.taxpayerType ?? "unregistered")}</dd></div><div><dt>State code</dt><dd>{currentWorkspace.stateCode || "—"}</dd></div><div><dt>GSTIN</dt><dd>{currentWorkspace.gstin ?? "—"}</dd></div><div><dt>Access</dt><dd>{titleCase(account.role)}</dd></div></dl></div></section>
              <section className="panel"><div className="panel-head"><div><h2>Invoice series</h2><p>Document numbering by financial year</p></div>{canWrite && <Button onClick={() => master("series")}><Plus />Add series</Button>}</div>
                <div className="panel-body">{currentWorkspace.series.length ? currentWorkspace.series.map((series) => <div className="simple-row" key={series.id}><strong>{series.prefix}</strong><span className="subtle">From {dayLabel(series.startsOn)}</span></div>) : <p className="subtle">No open invoice series</p>}</div>
              </section>
              <section className="panel"><div className="panel-head"><div><h2>Auditor access</h2><p>Read-only account for this company</p></div>{canWrite && <Button onClick={() => master("auditor")}>Grant access</Button>}</div></section>
            </div>}
          </div>}
      </main>
    </div>
    {drawer?.kind === "owner-recovery-code" && <Overlay center locked title="Save your owner recovery code" onClose={close}>
      <RecoveryCodeView code={drawer.code} onDone={close} />
    </Overlay>}
    {drawer?.kind === "access" && <Overlay title={sample ? "Open your company" : "Manage workspace"} subtitle={sample ? "Switch from sample data to your local books" : undefined} onClose={close}>
      <AccessForm sample={sample} day={today()} account={account} onLocal={enterLocal} onSample={() => void enterSample()} close={close} />
    </Overlay>}
    {drawer?.kind === "month" && <Overlay center title="Reporting month" onClose={close}><div className="drawer-body month-dialog">
      <div className="month-step"><button className="icon-button" disabled={month <= "2017-07"} onClick={() => setMonth(shiftMonth(month, -1))} aria-label="Previous month"><ChevronLeft /></button><strong>{monthLabel(month)}</strong><button className="icon-button" disabled={month >= "9999-12"} onClick={() => setMonth(shiftMonth(month, 1))} aria-label="Next month"><ChevronRight /></button></div>
      <Field label="Choose month"><input type="month" min="2017-07" max="9999-12" value={month} onChange={(event) => { if (event.target.validity.valid && /^\d{4}-(0[1-9]|1[0-2])$/.test(event.target.value)) setMonth(event.target.value) }} /></Field>
      <Button variant="primary" onClick={close}>Done</Button>
    </div></Overlay>}
    {drawer?.kind === "search" && <Overlay center title="Search workspace" onClose={close}><SearchWorkspace period={period} navigate={changeView} open={open} />
      {!sample && <div className="drawer-actions"><Button onClick={() => setDrawer({ kind: "document-search" })}>Search all dates</Button></div>}
    </Overlay>}
    {drawer?.kind === "document-search" && <Overlay wide title="Search sales and purchases" onClose={close}>
      <DocumentSearch initialKind={drawer.initialKind} onOpen={open} />
    </Overlay>}
    {drawer?.kind === "transaction-drafts" && <Overlay wide title={drawer.documentKind === "sale" ? "Sales drafts" : "Purchase drafts"} busy={transactionBusy} onClose={close}>
      <TransactionDrafts kind={drawer.documentKind} onOpen={draft => setDrawer({ kind: "resume-draft", draft })} onBusy={setTransactionBusy} />
    </Overlay>}
    {drawer?.kind === "resume-draft" && <Overlay key={drawer.draft.id} wide preserve title={drawer.draft.kind === "sale" ? "Sales invoice draft" : "Purchase bill draft"}
      subtitle={companyName} busy={transactionBusy} onClose={() => void closeTransaction()}>
      <TransactionForm kind={drawer.draft.kind} sample={sample} day={day} workspace={currentWorkspace} draft={drawer.draft}
        finish={finish} onClose={close} addMaster={setInlineMaster} onBusy={setTransactionBusy} closeGuard={transactionClose} />
    </Overlay>}
    {(drawer?.kind === "sale" || drawer?.kind === "purchase") && <Overlay wide preserve busy={transactionBusy} title={drawer.kind === "sale" ? "New invoice" : "New purchase"} subtitle={companyName} onClose={() => void closeTransaction()}>
      <TransactionForm kind={drawer.kind} sample={sample} day={day} workspace={currentWorkspace} finish={finish} onClose={close}
        addMaster={setInlineMaster} onBusy={setTransactionBusy} closeGuard={transactionClose} />
    </Overlay>}
    {drawer?.kind === "replacement" && <Overlay wide preserve busy={transactionBusy} title={drawer.correctionOriginalId ? "Correct posted bill" : drawer.row.kind === "sale" ? "Replacement invoice" : "Replacement purchase bill"}
      subtitle={companyName} onClose={() => void closeTransaction(() => open(drawer.row))}>
      <TransactionForm kind={drawer.row.kind === "sale" ? "sale" : "purchase"} sample={sample} day={day} workspace={currentWorkspace}
        finish={finish} onClose={() => open(drawer.row)} addMaster={setInlineMaster} replacement={drawer} onBusy={setTransactionBusy} closeGuard={transactionClose} />
    </Overlay>}
    {drawer?.kind === "quotation-invoice" && <Overlay wide preserve busy={transactionBusy} title="Invoice from quotation"
      subtitle={drawer.quote.reference} onClose={() => void closeTransaction()}>
      <TransactionForm kind="sale" sample={false} day={day} workspace={currentWorkspace} quotation={drawer.quote}
        finish={finish} onClose={close} addMaster={setInlineMaster} onBusy={setTransactionBusy} closeGuard={transactionClose} />
    </Overlay>}
    {drawer?.kind === "confirm-sales-order" && <ConfirmSalesOrder quote={drawer.quote} locations={locations} day={day}
      onClose={close} onConfirmed={order => {
        setSelectedOrderId(order.id)
        changeView("orders")
        finish(`${order.reference} confirmed. Stock reserved at ${order.locationName}.`)
      }} />}
    {drawer?.kind === "sales-order-invoice" && <Overlay wide preserve busy={transactionBusy} title="Invoice from sales order"
      subtitle={drawer.order.reference} onClose={() => void closeTransaction()}>
      <TransactionForm kind="sale" sample={false} day={day} workspace={currentWorkspace} quotation={drawer.order.quotation} salesOrder={drawer.order}
        finish={finish} onClose={close} addMaster={setInlineMaster} onBusy={setTransactionBusy} closeGuard={transactionClose} />
    </Overlay>}
    {inlineMaster && <Overlay key={inlineMaster} preserve title={masterTitle[inlineMaster]} onClose={() => setInlineMaster(null)}>
      <MasterForm onAddAnother={() => { setRevision(value => value + 1); setToast("Stock item saved") }} kind={inlineMaster} sample={sample} workspace={currentWorkspace} day={day} onClose={() => setInlineMaster(null)}
        finish={message => { setInlineMaster(null); setRevision(value => value + 1); setToast(message) }} />
    </Overlay>}
    {drawer?.kind === "master-import" && <Overlay preserve title={`Import ${drawer.entity}`} onClose={close}>
      <MasterImport kind={drawer.entity} day={day} onDone={finish} />
    </Overlay>}
    {drawer?.kind === "master" && <Overlay key={drawer.master} title={drawer.editingParty ? `Edit ${drawer.editingParty.kind}` : masterTitle[drawer.master]} onClose={close}>
      <MasterForm onAddAnother={() => { setRevision(value => value + 1); setToast("Stock item saved") }} kind={drawer.master} sample={sample} day={day} workspace={currentWorkspace} productId={drawer.productId} editingParty={drawer.editingParty} finish={finish} onClose={close} />
    </Overlay>}
    {drawer?.kind === "payment" && <Overlay wide title="Record payment" subtitle={companyName} busy={transactionBusy} onClose={close}>
      <PaymentForm day={day} sample={sample} workspace={currentWorkspace} initial={drawer.initial} finish={finish} close={close}
        onBusy={setTransactionBusy} onReceipt={drawer.fromCalendar ? undefined : open} />
    </Overlay>}
    {drawer?.kind === "customer-advances" && <Overlay title="Customer advances" subtitle={companyName} busy={advanceBusy} onClose={close}>
      <CustomerAdvances parties={currentWorkspace.parties} day={day} busy={advanceBusy} setBusy={setAdvanceBusy}
        onClose={close} onPosted={(message) => finish(message)} />
    </Overlay>}
    {drawer?.kind === "year-end-close" && <YearEndClose day={day} canWrite={canWrite} onClose={close}
      onPosted={() => finish("Financial year closed")} />}
    {drawer?.kind === "bank-reconciliation" && <Overlay wide preserve title="Bank reconciliation" subtitle={monthLabel(drawer.month)} onClose={close}>
      <BankReconciliation month={drawer.month} canWrite={canWrite} />
    </Overlay>}
    {drawer?.kind === "reverse-charge" && <ReverseCharge day={day} canWrite={canWrite} context={reportContext}
      onClose={close} onPosted={() => setRevision(value => value + 1)} />}
    {drawer?.kind === "purchase-itc" && <PurchaseItc day={day} canWrite={canWrite} context={reportContext}
      onClose={close} onPosted={() => setRevision(value => value + 1)} />}
    {drawer?.kind === "party-statement" && <Overlay key={drawer.party.id} wide title="Party statement" subtitle={drawer.party.name}
      onClose={() => drawer.supplierTab ? setDrawer({ kind: "supplier-account", party: drawer.party, tab: drawer.supplierTab }) : close()}>
      {canWrite && <div className="drawer-body"><OpeningBalanceForm party={drawer.party} day={day}
        onPosted={() => { finish("Opening balance posted"); setDrawer(drawer) }} /></div>}
      {canWrite && drawer.party.kind === "customer" && <div className="drawer-body"><Button onClick={() => setReminderParty(drawer.party)}>Payment reminder</Button></div>}
      <PartyStatement key={revision} party={drawer.party} day={day} context={reportContext} />
    </Overlay>}
    {drawer?.kind === "customer-workspace" && <Overlay key={drawer.party.id} wide title={drawer.party.name} subtitle="Customer account" onClose={close}>
      <CustomerWorkspace party={drawer.party} products={currentWorkspace.products} parties={currentWorkspace.parties}
        canWrite={canWrite} day={day} context={reportContext} onDocument={id => void openFilingDocument(id)}
        onStatement={() => setDrawer({ kind: "party-statement", party: drawer.party })} onAdvances={() => setDrawer({ kind: "customer-advances" })} />
    </Overlay>}
    {drawer?.kind === "supplier-account" && <Overlay key={drawer.party.id} wide title={drawer.party.name} subtitle="Supplier account" onClose={close}>
      <SupplierAccount party={drawer.party} day={day} initialTab={drawer.tab}
        context={reportContext}
        onDocument={(row, tab) => setDrawer({ kind: "document", row, supplierAccount: { party: drawer.party, tab } })}
        onStatement={(tab) => setDrawer({ kind: "party-statement", party: drawer.party, supplierTab: tab })} />
    </Overlay>}
    {drawer?.kind === "customer-follow-ups" && <Overlay wide title="Customer follow-ups" subtitle={companyName} onClose={close}>
      <div className="drawer-body"><CustomerFollowUps parties={currentWorkspace.parties} canWrite={canWrite} day={day} dueInitially={drawer.dueOnly} /></div>
    </Overlay>}
    {drawer?.kind === "outstanding" && <Overlay wide title="Outstanding report" subtitle={companyName} onClose={close}>
      <OutstandingReport day={day} context={reportContext} onReminder={canWrite ? id => {
        const party = currentWorkspace.parties.find(entry => entry.kind === "customer" && entry.id === id)
        if (party) setReminderParty(party)
      } : undefined} />
    </Overlay>}
    {reminderParty && <Overlay key={reminderParty.id} title="WhatsApp payment reminder" subtitle={reminderParty.name} preserve onClose={() => setReminderParty(null)}>
      <PaymentReminder party={reminderParty} companyName={companyName} day={day} />
    </Overlay>}
    {drawer?.kind === "auditor-pack" && <Overlay title="Monthly auditor pack" subtitle={companyName} busy={packBusy} onClose={close}>
      <AuditorPackForm companyId={account.companyId} gstin={currentWorkspace.gstin} month={drawer.month} busy={packBusy} setBusy={setPackBusy} onClose={close} />
    </Overlay>}
    {drawer?.kind === "gstr2b" && <Overlay wide title="GSTR-2B reconciliation" subtitle={companyName} busy={gstr2bBusy} onClose={close}>
      <Gstr2bReconciliation companyId={account.companyId} month={drawer.month} context={reportContext} busy={gstr2bBusy} setBusy={setGstr2bBusy} />
    </Overlay>}
    {drawer?.kind === "gstr3b-report" && <Gstr3bWorkingReport month={drawer.month} context={reportContext}
      onClose={close} openDocument={openGstr3bDocument} canWrite={canWrite} />}
    {drawer?.kind === "document" && <Overlay key={drawer.row.id} wide title={drawer.row.reference} subtitle={documentName[drawer.row.kind]} onClose={() => {
      if (drawer.returnTo) open(drawer.returnTo)
      else if (drawer.supplierAccount) setDrawer({ kind: "supplier-account", ...drawer.supplierAccount })
      else close()
    }}>
      <DocumentDetail sample={sample} row={drawer.row} workspace={currentWorkspace} canClassify={canWrite} day={day}
        onCorrectionOpen={side => open({ id: side.id, kind: drawer.row.kind, reference: side.reference,
          date: side.date, party: side.party.name, totalPaise: side.totalPaise })}
        onDueDateSaved={() => setRevision(value => value + 1)} historyRevision={revision} onHistoryOpen={entry => openBillHistory(drawer.row, entry)}
        onReversePayment={canWrite && !sample && drawer.row.kind === "payment" ? paymentDate => setDrawer({ kind: "reverse-payment", row: { ...drawer.row, date: paymentDate }, returnTo: drawer.returnTo }) : undefined}
        onRecordPayment={canWrite && !sample ? initial => setDrawer({ kind: "payment", initial }) : undefined}
        onSupplierSettlement={() => { setRevision(value => value + 1); setToast("Supplier credit settlement posted") }}
        purchaseReturn={!sample && canWrite && drawer.row.kind === "purchase"
          ? (lines) => setDrawer({ kind: "purchase-credit", row: drawer.row, lines }) : undefined}
        refundCustomer={!sample && canWrite && drawer.row.kind === "credit"
          ? (maximum) => setDrawer({ kind: "customer-refund", row: drawer.row, maximum }) : undefined}
        cancelInvoice={!sample && canWrite && (drawer.row.kind === "sale" || drawer.row.kind === "purchase") ? () => setDrawer({ kind: "cancel-invoice", row: drawer.row }) : undefined}
        editDocument={!sample && canWrite && (drawer.row.kind === "sale" || drawer.row.kind === "purchase") ? () => void editDocument(drawer.row) : undefined}
        repeatPurchase={!sample && canWrite && drawer.row.kind === "purchase" ? async () => {
          const draft = await call<SavedDraft>("repeat_purchase_draft", { id: drawer.row.id })
          setDrawer(current => current === drawer ? { kind: "resume-draft", draft } : current)
        } : undefined}
        replaceDocument={!sample && canWrite && (drawer.row.kind === "sale" || drawer.row.kind === "purchase")
          ? (snapshot, date) => setDrawer({ kind: "replacement", row: { ...drawer.row, cancellationDate: date }, snapshot }) : undefined}
        createCreditNote={!sample && canWrite && drawer.row.kind === "sale"
        ? (snapshot) => setDrawer({ kind: "credit-note", row: drawer.row, snapshot }) : undefined} />
    </Overlay>}
    {drawer?.kind === "reverse-payment" && <Overlay preserve title="Reverse payment" subtitle={drawer.row.reference} busy={reversalBusy}
      onClose={() => setDrawer({ kind: "document", row: drawer.row, returnTo: drawer.returnTo })}>
      <ReversePaymentForm row={drawer.row} today={day} busy={reversalBusy} onBusy={setReversalBusy}
        onBack={() => setDrawer({ kind: "document", row: drawer.row, returnTo: drawer.returnTo })}
        onPosted={() => { finish("Payment reversed"); setDrawer({ kind: "document", row: drawer.row, returnTo: drawer.returnTo }) }} />
    </Overlay>}
    {drawer?.kind === "supplier-credit-record" && <Overlay title="Supplier credit note" onClose={() => open(drawer.returnTo)}>
      <SupplierCreditRecord id={drawer.id} />
    </Overlay>}
    {drawer?.kind === "purchase-credit" && <PurchaseCreditForm row={drawer.row} lines={drawer.lines} day={day}
      onClose={() => open(drawer.row)} onPosted={() => { finish("Supplier credit note posted"); open(drawer.row) }} />}
    {drawer?.kind === "customer-refund" && <Overlay key={`refund-${drawer.row.id}`} title="Record customer refund"
      subtitle={drawer.row.reference} busy={refundBusy} onClose={() => open(drawer.row)}>
      <CustomerRefundForm row={drawer.row} maximum={drawer.maximum} day={day} busy={refundBusy} setBusy={setRefundBusy}
        onBack={() => open(drawer.row)} onPosted={() => { finish("Customer refund posted"); open(drawer.row) }} />
    </Overlay>}
    {drawer?.kind === "edit-document" && <Overlay title="Edit document" subtitle={drawer.row.reference} onClose={close}>
      <div className="drawer-body">{drawer.error ? <Notice danger>{drawer.error}</Notice> : <p role="status">Loading document…</p>}</div>
    </Overlay>}
    {drawer?.kind === "cancel-invoice" && <Overlay key={`cancel-${drawer.row.id}`} title={drawer.row.kind === "purchase" ? "Cancel purchase bill" : "Cancel invoice"} subtitle={drawer.row.reference}
      busy={cancelBusy} onClose={() => open(drawer.row)}>
      <InvoiceCancellationForm row={drawer.row} today={day} busy={cancelBusy} setBusy={setCancelBusy}
        onBack={() => open(drawer.row)} onCancelled={() => {
          finish(drawer.row.kind === "purchase" ? "Purchase bill cancelled" : "Invoice cancelled")
          open(drawer.row)
        }} />
    </Overlay>}
    {drawer?.kind === "credit-note" && <Overlay key={`credit-${drawer.row.id}`} wide title="Create credit note" subtitle={companyName} busy={creditBusy}
      onClose={() => open(drawer.row)}>
      <CreditNoteForm row={drawer.row} snapshot={drawer.snapshot} day={day} workspace={currentWorkspace} onBack={() => open(drawer.row)} busy={creditBusy} setBusy={setCreditBusy}
        refreshWorkspace={async () => setWorkspace(await call<Workspace>("get_workspace"))}
        onPosted={(note) => {
          setMonth(note.noteDate.slice(0, 7))
          changeView("sales")
          finish(`${note.noteNumber} posted`)
        }} />
    </Overlay>}
    {drawer?.kind === "stock" && <Overlay wide title={drawer.stock.name} subtitle="Stock item" onClose={close}><div className="drawer-body">
      <dl className="detail-grid"><div><dt>In stock</dt><dd>{quantity(drawer.stock.quantityMilli)}</dd></div><div><dt>Minimum stock</dt><dd>{drawer.stock.minimumStockMilli == null ? "—" : quantity(drawer.stock.minimumStockMilli)}</dd></div><div><dt>Stock value</dt><dd>{money(drawer.stock.stockValuePaise)}</dd></div><div><dt>Sale price</dt><dd>{money(drawer.stock.pricePaise)}</dd></div><div><dt>GST rate</dt><dd>{drawer.stock.gstBps / 100}%</dd></div><div><dt>HSN</dt><dd>{drawer.stock.hsn ?? "—"}</dd></div><div><dt>UQC</dt><dd>{drawer.stock.uqc ?? "—"}</dd></div></dl>
      <dl className="detail-grid"><div><dt>Barcode</dt><dd>{drawer.stock.barcode ?? "—"}</dd></div></dl>
      {canWrite && <div className="page-actions"><Button onClick={() => master("edit-product", drawer.stock.id)}>Edit item</Button>
        {!sample && locations.length > 1 && <Button onClick={() => setDrawer({ kind: "stock-transfer", stock: drawer.stock })}>Transfer stock</Button>}
        {!sample && <Button variant="primary" onClick={() => setDrawer({ kind: "stock-count", stock: drawer.stock })}>Record stock count</Button>}
      </div>}
      {!sample && <StockByLocation productId={drawer.stock.id} locations={locations} />}
      {!sample && <div className="page-actions"><Button onClick={() => setDrawer({ kind: "reorder-planner", productId: drawer.stock.id })}>
        Warehouse reorder planner
      </Button><Button onClick={() => setDrawer({ kind: "stock-activity", productId: drawer.stock.id })}>
        Stock movement report
      </Button><Button onClick={() => setDrawer({ kind: "stock-valuation", productId: drawer.stock.id })}>
        Stock valuation
      </Button><Button onClick={() => setDrawer({ kind: "product-margins", productId: drawer.stock.id })}>
        Profit margins
      </Button></div>}
      {!sample && <StockLedger productId={drawer.stock.id} itemName={drawer.stock.name} context={reportContext} />}
    </div></Overlay>}
    {drawer?.kind === "reorder-planner" && <Overlay wide preserve busy={purchaseOrderBusy} title="Warehouse reorder planner" subtitle={companyName} onClose={close}>
      <ReorderPlanner workspace={currentWorkspace} productId={drawer.productId} canWrite={canWrite} context={reportContext}
        onDrafts={createdIds => setDrawer({ kind: "purchase-order-drafts", createdIds })} onDraftBusy={setPurchaseOrderBusy} />
    </Overlay>}
    {drawer?.kind === "purchase-order-drafts" && <Overlay wide preserve busy={purchaseOrderBusy} title="Draft purchase orders" subtitle={companyName} onClose={close}>
      <PurchaseOrderDrafts createdIds={drawer.createdIds} canWrite={canWrite} onBusy={setPurchaseOrderBusy} />
    </Overlay>}
    {drawer?.kind === "stock-activity" && <Overlay wide preserve title="Warehouse stock activity" subtitle={companyName} onClose={close}>
      <StockActivity locations={locations} productId={drawer.productId} initialFilter={drawer.initialFilter}
        canWrite={canWrite} context={reportContext} onSettingsSaved={() => setRevision(value => value + 1)} />
    </Overlay>}
    {drawer?.kind === "stock-valuation" && <Overlay wide title="Stock valuation" subtitle={companyName} onClose={close}>
      <StockValuationReport locations={locations} productId={drawer.productId} context={reportContext} />
    </Overlay>}
    {drawer?.kind === "stock-expiry" && <Overlay wide title="Batch expiry alerts" subtitle={companyName} onClose={close}>
      <StockExpiryReport locations={locations} context={reportContext}
        onAdjust={canWrite ? initial => setDrawer({ kind: "batch-stock-counts", initial }) : undefined} />
    </Overlay>}
    {drawer?.kind === "batch-stock-counts" && <Overlay wide preserve busy={stockBusy} title="Batch stock counts" subtitle={companyName} onClose={close}>
      <BatchStockCounts locations={locations} initial={drawer.initial} canWrite={canWrite} onBusy={setStockBusy}
        onPosted={() => setRevision(value => value + 1)} />
    </Overlay>}
    {drawer?.kind === "warehouse-counts" && <Overlay wide preserve busy={stockBusy} title="Warehouse stock counts" subtitle={companyName}
      onClose={() => void closeTransaction()}>
      <WarehouseCounts locations={locations} canWrite={canWrite} onBusy={setStockBusy}
        closeGuard={transactionClose} onPosted={() => setRevision(value => value + 1)} />
    </Overlay>}
    {drawer?.kind === "product-margins" && <Overlay wide preserve title="Product profit margins" subtitle={companyName} onClose={close}>
      <ProductMarginReport productId={drawer.productId} initialLow={drawer.initialLow} canWrite={canWrite}
        context={reportContext} onChange={() => setRevision(value => value + 1)} />
    </Overlay>}
    {drawer?.kind === "stock-count" && <Overlay title={drawer.adjustment === "add" ? "Add stock" : drawer.adjustment === "subtract" ? "Subtract stock" : "Record stock count"} subtitle={drawer.stock.name} busy={stockBusy}
      onClose={() => setDrawer({ kind: "stock", stock: drawer.stock })}>
      <StockCountForm adjustment={drawer.adjustment} stock={drawer.stock} locations={locations} day={day} busy={stockBusy} setBusy={setStockBusy}
        onBack={() => setDrawer({ kind: "stock", stock: drawer.stock })} onPosted={() => finish("Stock adjustment posted")} />
    </Overlay>}
    {drawer?.kind === "stock-transfer" && <Overlay title="Transfer stock" subtitle={drawer.stock.name} busy={stockBusy}
      onClose={() => setDrawer({ kind: "stock", stock: drawer.stock })}>
      <StockTransferForm stock={drawer.stock} locations={locations} day={day} busy={stockBusy} setBusy={setStockBusy}
        onBack={() => setDrawer({ kind: "stock", stock: drawer.stock })} onPosted={() => finish("Stock transfer posted")} />
    </Overlay>}
    {drawer?.kind === "audit" && <Overlay title={titleCase(drawer.event.entityType)} subtitle={`${titleCase(drawer.event.action)} · ${dayLabel(drawer.event.createdAt)}`} onClose={close}><div className="drawer-body">
      <dl className="detail-grid"><div><dt>Record ID</dt><dd>{drawer.event.entityId}</dd></div><div><dt>Reason</dt><dd>{drawer.event.reason ?? "—"}</dd></div></dl>
      {drawer.event.oldValuesJson && <><h3>Before</h3><pre>{pretty(drawer.event.oldValuesJson)}</pre></>}
      {drawer.event.newValuesJson && <><h3>After</h3><pre>{pretty(drawer.event.newValuesJson)}</pre></>}
    </div></Overlay>}
    {toast && <div className="toast" role="status"><Check /><span>{toast}</span><button className="icon-button" onClick={() => setToast("")} aria-label="Dismiss message"><X /></button></div>}
  </div>
}

function pretty(value: string) {
  try { return JSON.stringify(JSON.parse(value), null, 2) } catch { return value }
}

function SearchWorkspace({ period, navigate, open }: { period: Period; navigate: (page: View) => void; open: (row: RegisterRow) => void }) {
  const [query, setQuery] = useState("")
  const term = query.trim().toLowerCase()
  const pages = allPages.filter((page) => page.label.toLowerCase().includes(term))
  const docs = term ? period.rows.filter((row) => `${row.reference} ${row.party}`.toLowerCase().includes(term)).slice(0, 7) : []
  return <div className="search-palette">
    <div className="filter-input palette-input"><Search /><input autoFocus placeholder="Find pages or documents" aria-label="Search pages or documents" value={query} onChange={(event) => setQuery(event.target.value)} onKeyDown={(event) => {
      if (event.key !== "Enter") return
      if (pages[0]) navigate(pages[0].id)
      else if (docs[0]) open(docs[0])
    }} /></div>
    <div className="search-results">{pages.map(({ id, label, icon: Icon }) => <button className="search-result" key={id} onClick={() => navigate(id)}><Icon /><span>{label}</span><ArrowRight /></button>)}
      {docs.map((row) => <button className="search-result" key={row.id} onClick={() => open(row)}><FileText /><span>{row.reference}<small>{row.party}</small></span><ArrowRight /></button>)}
      {!pages.length && !docs.length && <Empty title="No matches">Try a page name, document number, or party.</Empty>}
    </div>
  </div>
}

function DocumentDetail({ sample, row, workspace, createCreditNote, canClassify, cancelInvoice, refundCustomer, purchaseReturn, onSupplierSettlement, replaceDocument, editDocument, repeatPurchase, day, onDueDateSaved, onRecordPayment, historyRevision, onHistoryOpen, onReversePayment, onCorrectionOpen }: {
  sample: boolean; row: RegisterRow; workspace: Workspace; createCreditNote?: (snapshot: RecordData) => void
  canClassify: boolean; cancelInvoice?: () => void
  day: string; onDueDateSaved: () => void; onRecordPayment?: (initial: PaymentStart) => void
  historyRevision: number; onHistoryOpen: (entry: HistoryEntry) => void; onReversePayment?: (paymentDate: string) => void
  refundCustomer?: (maximum: number) => void
  purchaseReturn?: (lines: RecordData[]) => void
  onSupplierSettlement: () => void
  editDocument?: () => void
  repeatPurchase?: () => Promise<void>
  replaceDocument?: (snapshot: RecordData, date: string) => void
  onCorrectionOpen: (side: CorrectionSide) => void
}) {
  const [snapshot, setSnapshot] = useState<RecordData | null>(null)
  const [error, setError] = useState("")
  const [repeating, setRepeating] = useState(false)
  const [printing, setPrinting] = useState(false)
  const [sharing, setSharing] = useState(false)
  const [savedPdf, setSavedPdf] = useState("")
  const [template, setTemplate] = useState<DocumentTemplate>(workspace.invoiceDesign?.invoiceTemplate ?? "classic")
  const [openingChat, setOpeningChat] = useState(false)
  const [printContent, setPrintContent] = useState<{ original?: RecordData } | null>(null)
  useEffect(() => {
    if (sample) return
    let active = true
    call<RecordData>(detailCommands[row.kind], { id: row.id }).then((data) => { if (active) setSnapshot(data) },
      (reason) => { if (active) setError(errorText(reason)) })
    return () => { active = false }
  }, [row.id, row.kind, sample])
  const lines = Array.isArray(snapshot?.lines) ? snapshot.lines as RecordData[] : []
  const taxPaise = Number(snapshot?.taxPaise ?? snapshot?.gstPaise ?? 0)
  const netPaise = snapshot?.netPaise
  const refundRemaining = Number(snapshot?.refundRemainingPaise ?? 0)
  const reversal = snapshot?.reversal as { date: string; reason: string } | undefined
  const cancellation = snapshot?.cancellation as { date: string; reason: string } | undefined
  const replacedBy = snapshot?.replacedBy as CorrectionSide | undefined
  const replaces = snapshot?.replaces as CorrectionSide | undefined
  const stockLocation = snapshot && row.kind !== "payment" && (workspace.locations?.length ?? 0) > 1
    ? workspace.locations?.find((location) => location.id === (snapshot.locationId ?? null))?.name : undefined
  async function printDocument() {
    if (!snapshot || printing) return
    setPrinting(true)
    setError("")
    try {
      const original = row.kind === "credit" && typeof snapshot.invoiceId === "string"
        ? await call<RecordData>("get_sales_invoice", { id: snapshot.invoiceId }) : undefined
      flushSync(() => setPrintContent({ original }))
      window.print()
    } catch (reason) { setError(errorText(reason)) }
    finally { setPrinting(false) }
  }
  async function saveInvoicePdf() {
    if (!snapshot || sharing) return
    setSharing(true); setError(""); setSavedPdf("")
    try {
      const { makeInvoicePdf } = await import("./auditor-invoice-pdf")
      const bytes = await makeInvoicePdf({ ...invoicePrintData(row, snapshot, workspace), template })
      const path = await invoke<string>("save_invoice_pdf", bytes, { headers: { "x-ledgerlit-invoice-id": row.id } })
      setSavedPdf(path)
    } catch (reason) { setError(errorText(reason)) }
    finally { setSharing(false) }
  }
  async function openWhatsApp() {
    if (openingChat) return
    setOpeningChat(true); setError("")
    try { await call("open_invoice_whatsapp", { id: row.id }) }
    catch (reason) { setError(errorText(reason)) }
    finally { setOpeningChat(false) }
  }
  return <div className="drawer-body">
    {sample && <Notice><ListChecks />Sample document</Notice>}
    {error && <Notice danger>{error}</Notice>}
    {!sample && !snapshot && !error && <p role="status" className="subtle">Loading document…</p>}
    <dl className="detail-grid"><div><dt>Party</dt><dd>{row.party}</dd></div><div><dt>Date</dt><dd>{dayLabel(row.date)}</dd></div>
      {stockLocation && <div><dt>Stock location</dt><dd>{stockLocation}</dd></div>}
      {typeof snapshot?.branchName === "string" && <div><dt>Branch</dt><dd>{snapshot.branchName}</dd></div>}
      {typeof snapshot?.salespersonName === "string" && <div><dt>Salesperson</dt><dd>{snapshot.salespersonName}</dd></div>}
      {row.kind === "credit" && typeof snapshot?.invoiceNumber === "string" && <div><dt>Original invoice</dt><dd>{snapshot.invoiceNumber}</dd></div>}
      {typeof snapshot?.quotationReference === "string" && <div><dt>Quotation</dt><dd>{snapshot.quotationReference}</dd></div>}
      {typeof snapshot?.salesOrderReference === "string" && <div><dt>Sales order</dt><dd>{snapshot.salesOrderReference}</dd></div>}
    </dl>
    {snapshot && !sample && row.kind === "purchase" && <PurchaseCredits row={row} supplierId={String(snapshot.supplierId)} onSettled={onSupplierSettlement}
      onReturn={!cancellation && lines.length && snapshot.reverseCharge === false && purchaseReturn ? () => purchaseReturn(lines) : undefined} />}
    {snapshot?.reason != null && <Notice>{String(snapshot.reason)}</Notice>}
    {cancellation && <Notice><strong>Cancelled effective {dayLabel(cancellation.date)}</strong><p>{cancellation.reason}</p></Notice>}
    {replaces && <Button onClick={() => onCorrectionOpen(replaces)}>Original {replaces.reference}</Button>}
    {replacedBy && <Button onClick={() => onCorrectionOpen(replacedBy)}>Replacement {replacedBy.reference}</Button>}
    {snapshot && !cancellation && (row.kind === "sale" || row.kind === "purchase") &&
      <BillPaymentTerms row={{ ...row, kind: row.kind }} initialDue={typeof snapshot.dueDate === "string" ? snapshot.dueDate : ""} day={day}
        editable={canClassify && !sample} onRecordPayment={onRecordPayment} onSaved={dueDate => {
          setSnapshot(current => current ? { ...current, dueDate } : current)
          onDueDateSaved()
        }} />}
    {!cancellation && snapshot && editDocument && <Button onClick={editDocument}>Edit</Button>}
    {!cancellation && snapshot && repeatPurchase && <Button disabled={repeating} onClick={async () => {
      setRepeating(true)
      setError("")
      try { await repeatPurchase() }
      catch (reason) { setError(errorText(reason)) }
      finally { setRepeating(false) }
    }}>{repeating ? "Saving draft…" : "Repeat as draft"}</Button>}
    {cancellation && !replacedBy && snapshot && replaceDocument && <Button onClick={() => replaceDocument(snapshot, cancellation.date)}>Edit as replacement</Button>}
    {snapshot && row.kind === "purchase" && !cancellation && cancelInvoice && <Button onClick={cancelInvoice}>Cancel purchase bill</Button>}
    {lines.length > 0 && <div className="table-scroll detail-table"><table className="ledger-table"><thead><tr><th>Item</th><th>HSN / SAC</th><th className="numeric">Quantity</th><th className="numeric">Net value</th></tr></thead>
      <tbody>{lines.map((line, index) => <tr key={String(line.id ?? index)}><td>{String(line.productName ?? "Item")}
        {row.kind === "purchase" && typeof line.supplierBatchNumber === "string" && <div className="subtle">Batch {line.supplierBatchNumber}</div>}
        {row.kind === "purchase" && typeof line.expiryDate === "string" && <div className="subtle">Expiry {dayLabel(line.expiryDate)}</div>}
        {row.kind === "sale" && Array.isArray(line.pickedLots) && (line.pickedLots as RecordData[]).map(lot =>
          <div className="subtle" key={String(lot.lotId)}>
            {typeof lot.supplierBatchNumber === "string" ? `Batch ${lot.supplierBatchNumber} · ` : ""}
            Lot {String(lot.lotNumber)} · {quantity(Number(lot.quantityMilli))}
            {typeof lot.expiryDate === "string" && ` · Expiry ${dayLabel(lot.expiryDate)}`}
          </div>)}
      </td><td>{String(line.hsnSac ?? "—")}</td><td className="numeric">{quantity(Number(line.quantityMilli ?? line.returnedMilli ?? 0))}</td><td className="numeric">{money(Number(line.netPaise ?? 0))}</td></tr>)}</tbody></table></div>}
    <dl className="document-totals">{typeof netPaise === "number" && <><div><dt>Net value</dt><dd>{money(netPaise)}</dd></div><div><dt>GST</dt><dd>{money(taxPaise)}</dd></div></>}
      {row.kind === "credit" && Number(snapshot?.refundPayablePaise) > 0 && <div><dt>Refund balance</dt><dd>{money(refundRemaining)}</dd></div>}
      <div className="document-grand"><dt>Total</dt><dd>{money(row.totalPaise)}</dd></div>
    </dl>
    {snapshot && lines.length > 0 && (row.kind === "sale" || row.kind === "credit") && <div className="page-actions">
      <TemplateSelect label="Invoice template" value={template} onChange={value => { setTemplate(value); setSavedPdf("") }} disabled={printing || sharing} />
      {createCreditNote && !cancellation && <Button onClick={() => createCreditNote(snapshot)}>Create credit note</Button>}
      {cancelInvoice && !cancellation && <Button onClick={cancelInvoice}>Cancel invoice</Button>}
      {refundCustomer && refundRemaining > 0 && <Button onClick={() => refundCustomer(refundRemaining)}>Record refund</Button>}
      <Button onClick={() => void printDocument()} disabled={printing}>{printing ? "Preparing…" : "Print / Save PDF"}</Button>
      {row.kind === "sale" && <Button onClick={() => void saveInvoicePdf()} disabled={sharing}>{sharing ? "Saving PDF…" : "Save invoice PDF"}</Button>}
      {row.kind === "sale" && canClassify && !cancellation && Boolean((snapshot.customer as RecordData | undefined)?.phone) &&
        <Button onClick={() => void openWhatsApp()} disabled={openingChat}>{openingChat ? "Opening…" : "Open WhatsApp chat"}</Button>}
    </div>}
    {snapshot && !sample && (row.kind === "sale" || row.kind === "purchase") &&
      <BillPaymentHistory row={{ ...row, kind: row.kind }} revision={historyRevision} onOpen={onHistoryOpen} />}
    {reversal && <Notice><strong>Reversed on {dayLabel(reversal.date)}</strong><p>{reversal.reason}</p></Notice>}
    {snapshot && !reversal && onReversePayment && <div><Button variant="danger" onClick={() => onReversePayment(String(snapshot.paymentDate ?? row.date))}>Reverse payment</Button></div>}
    {row.kind === "payment" && snapshot?.direction === "customer_receipt" && !reversal && <CustomerReceiptExport paymentId={row.id} />}
    {savedPdf && <Notice><div><strong>PDF saved</strong><p style={{ overflowWrap: "anywhere" }}>{savedPdf}</p><p>In WhatsApp, choose Attach → Document, select this file, then send it.</p></div></Notice>}
    {snapshot && !cancellation && <EInvoiceExport key={row.id} row={row} snapshot={snapshot} canClassify={canClassify} />}
    {snapshot && printContent && createPortal(<PrintDocument row={row} snapshot={snapshot} workspace={workspace} original={printContent.original} template={template} />, document.body)}
  </div>
}

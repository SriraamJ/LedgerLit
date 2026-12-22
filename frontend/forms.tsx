import { useEffect, useLayoutEffect, useRef, useState, type FormEvent, type RefObject } from "react"
import { ArrowRightIcon as ArrowRight, LockKeyIcon as LockKeyhole, PlusIcon as Plus, TrashIcon as Trash2 } from "@phosphor-icons/react"
import { calculateInvoiceTax } from "@ledgerlit/gst-tax"
import { Button, Field, Notice } from "./components"
import { call, dayLabel, decimalUnits, errorText, fiscalStart, money, native, saleTreatments, type Account, type Company, type RegisterRow, type SaleTreatment, type Workspace } from "./data"
import type { DraftData, DraftLine, SavedDraft } from "./transaction-drafts"
import { ResetOwnerPassword } from "./owner-recovery"
import { defaultLocalTax, gstStateLabel, gstStates } from "./gst-states"
import { useDraftAutosave } from "./draft-autosave"
import { CorrectionReview, type Correction } from "./correction-review"
import type { Quotation } from "./quotations"
import type { SalesOrder } from "./sales-orders"
import { StockPicking, stockPickInput, useStockPicking } from "./stock-picking"
import { billingRule, dueFromPolicy, type Billing, type BusinessLabel } from "./customer-business"

type Finish = (message: string, row?: RegisterRow, netPaise?: number) => void
type Entry = DraftLine
const newLine = (): Entry => ({ key: crypto.randomUUID(), productId: "", search: "", quantity: "1", price: "", rate: "", discount: "0", treatment: "taxable", itcStatus: "eligible" })
function StateOptions() {
  return <>{Object.keys(gstStates).sort().map(code => <option key={code} value={code}>{gstStateLabel(code)}</option>)}</>
}

function Buttons({ busy, label, onClose, addAnother = false }: { busy: boolean; label: string; onClose: () => void; addAnother?: boolean }) {
  return <div className="drawer-actions"><Button onClick={onClose}>Cancel</Button>{addAnother && <Button name="action" value="add-another" type="submit" disabled={busy}>Save and add another</Button>}<Button variant="primary" type="submit" disabled={busy}>{busy ? "Saving…" : label}<ArrowRight /></Button></div>
}

export function AccessForm({ sample, day, onSample, onLocal, account, close, requiredLogin = false, openRestore }: {
  sample: boolean; day: string; onSample: () => void; onLocal: (account: Account, name: string, recoveryCode?: string) => void; account: Account; close: () => void; requiredLogin?: boolean; openRestore?: () => void
}) {
  const [companies, setCompanies] = useState<Company[] | null>(null)
  const [companyId, setCompanyId] = useState("")
  const [people, setPeople] = useState<Account[]>([])
  const [creating, setCreating] = useState(false)
  const [recovering, setRecovering] = useState(false)
  const [passwordChanged, setPasswordChanged] = useState(false)
  const [taxpayer, setTaxpayer] = useState<Workspace["taxpayerType"]>("unregistered")
  const [companyState, setCompanyState] = useState("")
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")

  useEffect(() => {
    if (!native) return
    let active = true
    call<Company[]>("list_companies").then((data) => {
      if (!active) return
      setCompanies(data)
      setCompanyId(data[0]?.id ?? "")
      setCreating(data.length === 0)
    }, (reason) => { if (active) setError(errorText(reason)) })
    return () => { active = false }
  }, [])

  useEffect(() => {
    if (!companyId || creating || !native) return
    let active = true
    setPeople([])
    call<Account[]>("list_company_accounts", { companyId }).then((data) => { if (active) setPeople(data) },
      (reason) => { if (active) setError(errorText(reason)) })
    return () => { active = false }
  }, [companyId, creating])

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const form = new FormData(event.currentTarget)
    setBusy(true)
    setError("")
    try {
      const text = (key: string) => String(form.get(key) ?? "")
      if (creating) {
        const input = {
          legalName: text("legalName"), tradeName: text("tradeName") || null, gstin: text("gstin") || null,
          stateCode: text("stateCode"), address: text("address"), taxpayerType: taxpayer,
          effectiveOn: text("effectiveOn"), financialYearStartsOn: text("financialYearStartsOn"),
          ownerName: text("ownerName"), ownerPassword: text("credential"),
        }
        const result = await call<{ account: Account; recoveryCode: string }>("create_company", { input })
        onLocal(result.account, input.tradeName || input.legalName, result.recoveryCode)
      } else {
        const user = await call<Account>("sign_in", { companyId, userId: text("userId"), credential: text("credential") })
        onLocal(user, companies?.find((company) => company.id === companyId)?.name ?? "Company")
      }
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  if (!native) return <div className="drawer-body">
    <Notice><LockKeyhole />Company setup and sign-in are available in the LedgerLit Windows app.</Notice>
    <Button onClick={close}>Continue exploring the sample</Button>
  </div>
  const company = companies?.find(item => item.id === companyId)
  if (recovering && company) return <ResetOwnerPassword key={company.id} companyId={company.id} companyName={company.name}
    onBack={changed => { setRecovering(false); setPasswordChanged(Boolean(changed)) }} />
  const canCreateMore = !sample && account.role === "owner"
  return <>
    {!sample && <div className="drawer-body access-sample"><span className="subtle">Lock this workspace</span><Button onClick={onSample}>Sign out</Button></div>}
    {companies === null ? <div className="drawer-body">{error ? <Notice danger>{error}</Notice> : <p role="status">Loading companies…</p>}</div>
      : <form className="drawer-form" key={creating ? "create" : "sign-in"} onSubmit={(event) => void submit(event)}>
        <div className="drawer-body">
          {error && <Notice danger>{error}</Notice>}
          {passwordChanged && <Notice>Sign in as Owner with your new password.</Notice>}
          {companies.length > 0 && canCreateMore && <div className="table-tabs access-tabs">
            <button type="button" className={creating ? "" : "selected"} onClick={() => setCreating(false)}>Sign in</button>
            <button type="button" className={creating ? "selected" : ""} onClick={() => setCreating(true)}>Create company</button>
          </div>}
          {creating ? <>
            <h3>Company details</h3>
            <div className="fields-two">
              <Field label="Legal name"><input name="legalName" required autoFocus /></Field>
              <Field label="Trade name"><input name="tradeName" /></Field>
              <Field label="Registration"><select value={taxpayer} onChange={(event) => setTaxpayer(event.target.value as Workspace["taxpayerType"])}><option value="unregistered">Unregistered</option><option value="regular">Regular GST</option><option value="composition">Composition</option></select></Field>
              <Field label="GSTIN"><input name="gstin" maxLength={15} required={taxpayer !== "unregistered"} onChange={event => {
                const code = event.target.value.trim().slice(0, 2)
                if (gstStates[code]) setCompanyState(code)
              }} /></Field>
              <Field label="State"><select name="stateCode" value={companyState} onChange={event => setCompanyState(event.target.value)} required><option value="">Select a state</option><StateOptions /></select></Field>
              <Field label="Effective from"><input name="effectiveOn" type="date" defaultValue={day} min="2017-07-01" max={day} required /></Field>
              <Field label="Financial year starts on"><input name="financialYearStartsOn" type="date" defaultValue={fiscalStart(day)} max={day} required /></Field>
            </div>
            <Field label="Business address"><textarea name="address" rows={2} required /></Field>
            <h3>Owner account</h3>
            <div className="fields-two"><Field label="Full name"><input name="ownerName" required /></Field><Field label="Password" hint="At least 8 characters"><input name="credential" type="password" minLength={8} required autoComplete="new-password" /></Field></div>
          </> : <>
            <Field label="Company"><select value={companyId} onChange={(event) => setCompanyId(event.target.value)} required>{companies.map((company) => <option key={company.id} value={company.id}>{company.name}</option>)}</select></Field>
            <Field label="Account"><select name="userId" required disabled={!people.length}>{people.map((person) => <option key={person.userId} value={person.userId}>{person.displayName} · {person.role}</option>)}</select></Field>
            <Field label="Password or PIN"><input name="credential" type="password" autoComplete="current-password" required /></Field>
            {requiredLogin && company && <div><Button variant="quiet" disabled={busy} onClick={() => { setRecovering(true); setError("") }}>Forgot owner password?</Button></div>}
          </>}
        </div>
        {requiredLogin ? <div className="drawer-actions"><Button type="submit" variant="primary" disabled={busy || (!creating && !people.length)}>{busy ? "Working…" : creating ? "Create company" : "Sign in"}</Button></div> : <Buttons busy={busy || (!creating && !people.length)} label={creating ? "Create company" : "Sign in"} onClose={close} />}
      </form>}
    {openRestore && <div className="drawer-actions"><Button disabled={busy} onClick={openRestore}>Restore a backup</Button></div>}
  </>
}

export type MasterKind = "customer" | "supplier" | "product" | "edit-product" | "series" | "auditor" | "codes" | "barcode" | "location"
export const masterTitle: Record<MasterKind, string> = { customer: "Add customer", supplier: "Add supplier", product: "Add stock item", "edit-product": "Edit stock item", series: "Add invoice series", auditor: "Grant auditor access", codes: "Edit filing codes", barcode: "Edit barcode", location: "Add stock location" }

export function MasterForm({ kind, sample, workspace, day, productId, editingParty, finish, onClose, onAddAnother }: {
  kind: MasterKind; sample: boolean; workspace: Workspace; day: string; productId?: string; editingParty?: import("./data").Party; finish: Finish; onClose: () => void; onAddAnother?: () => void
}) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const party = kind === "customer" || kind === "supplier"
  const product = workspace.products.find((item) => item.id === productId)
  const [formKey, setFormKey] = useState(0)
  const label = { customer: "Save customer", supplier: "Save supplier", product: "Save item", "edit-product": "Save item", series: "Create series", auditor: "Grant access", codes: "Save codes", barcode: "Save barcode", location: "Save location" }[kind]
  const [partyState, setPartyState] = useState(editingParty?.stateCode ?? workspace.stateCode)
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const form = new FormData(event.currentTarget)
    const text = (key: string) => String(form.get(key) ?? "").trim()
    const addAnother = kind === "product" && (event.nativeEvent as SubmitEvent).submitter?.getAttribute("value") === "add-another"
    setBusy(true)
    setError("")
    try {
      if (sample) {
        finish("Sample form completed. Open a local company to save changes.")
        return
      }
      if (party) await call("save_party_details", { kind, id: editingParty?.id ?? null, input: { name: text("name"), stateCode: text("stateCode"), gstin: text("gstin") || null, billingAddress: text("billingAddress"), phone: text("phone") } })
      if (kind === "product" || kind === "edit-product") {
        const details = { name: text("name"), barcode: text("barcode") || null, salePricePaise: decimalUnits(text("price"), 2, "sale price"),
          gstBps: decimalUnits(text("rate"), 2, "GST rate") }
        const minimumStockMilli = text("minimumStock") ? decimalUnits(text("minimumStock"), 3, "minimum stock quantity") : null
        const hsn = text("hsn") || null
        const uqc = text("uqc") || null
        if (kind === "edit-product") await call("update_product_details", { productId, input: { ...details, hsn, uqc, minimumStock: { quantityMilli: minimumStockMilli } } })
        else await call("create_product", { hsn, uqc, minimumStockMilli, input: { ...details, openingDate: text("date"),
          openingMilli: decimalUnits(text("opening"), 3, "opening stock"), openingUnitCostPaise: decimalUnits(text("cost"), 2, "unit cost") }
        })
      }
      if (kind === "series") await call("create_invoice_series", { date: text("date"), prefix: text("prefix") })
      if (kind === "auditor") await call("grant_auditor", { name: text("name"), credential: String(form.get("credential") ?? "") })
      if (kind === "codes") await call("set_product_filing_codes", { productId, hsn: text("hsn"), uqc: text("uqc") })
      if (kind === "barcode") await call("set_product_barcode", { productId, barcode: text("barcode") || null })
      if (kind === "location") await call("add_stock_location", { name: text("name") })
      if (addAnother && onAddAnother) {
        setFormKey(key => key + 1)
        onAddAnother()
        return
      }
      finish({ customer: "Customer saved", supplier: "Supplier saved", product: "Stock item saved", "edit-product": "Stock item updated", series: "Invoice series created", auditor: "Auditor access granted", codes: "Filing codes saved", barcode: "Barcode saved", location: "Stock location added" }[kind])
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }
  return <form key={formKey} className="drawer-form" onSubmit={(event) => void submit(event)}>
    <div className="drawer-body">
      {sample && <Notice>Sample changes stay in this preview.</Notice>}
      {error && <Notice danger>{error}</Notice>}
      {party && <>
        <Field label={kind === "customer" ? "Customer name" : "Supplier name"}><input name="name" defaultValue={editingParty?.name} maxLength={200} required autoFocus /></Field>
        <div className="fields-two"><Field label="GSTIN" hint="Optional for unregistered parties"><input name="gstin" defaultValue={editingParty?.gstin ?? ""} maxLength={15} pattern="[0-9]{2}[A-Za-z0-9]{13}" onChange={(event) => {
          const code = event.target.value.trim().slice(0, 2)
          if (gstStates[code]) setPartyState(code)
        }} /></Field><Field label="State"><select name="stateCode" value={partyState} onChange={event => setPartyState(event.target.value)} required><StateOptions /></select></Field></div>
        <Field label="Phone number" hint="10 digits, with optional +91"><input name="phone" type="tel" required defaultValue={editingParty?.phone ?? ""} pattern="(?:\+91[ ]?)?[0-9]{10}" /></Field>
        <Field label="Billing address"><textarea name="billingAddress" rows={3} maxLength={1000} defaultValue={editingParty?.billingAddress} required /></Field>
      </>}
      {(kind === "product" || kind === "edit-product") && <>
        <Field label="Item name"><input name="name" defaultValue={product?.name} required autoFocus /></Field>
        <Field label="Minimum stock quantity" hint="Leave blank to turn off the alert."><input name="minimumStock" inputMode="decimal" defaultValue={product?.minimumStockMilli == null ? "" : product.minimumStockMilli / 1000} /></Field>
        <Field label="Barcode" hint="Optional. Scan or type the item’s code"><input name="barcode" defaultValue={product?.barcode ?? ""} autoComplete="off" spellCheck={false} onKeyDown={(event) => {
          if (event.key === "Enter") event.preventDefault()
        }} /></Field>
        <div className="fields-two"><Field label="Sale price (₹)"><input name="price" inputMode="decimal" defaultValue={product ? product.pricePaise / 100 : ""} required /></Field><Field label="GST rate (%)"><input name="rate" list="product-gst-rates" inputMode="decimal" defaultValue={product ? product.gstBps / 100 : ""} required />
          <datalist id="product-gst-rates">{[0, 5, 12, 18, 28, 40].map(rate => <option key={rate} value={rate} />)}</datalist></Field></div>
        <div className="fields-two"><Field label="Goods HSN"><input name="hsn" defaultValue={product?.hsn ?? ""} inputMode="numeric" maxLength={8} /></Field>
          <Field label="UQC" hint="For example, NOS or BOX"><input name="uqc" defaultValue={product?.uqc ?? ""} maxLength={3} /></Field></div>
      </>}
      {kind === "product" && <>
        <h3>Opening stock</h3>
        <Field label="Opening date"><input name="date" type="date" defaultValue={day} max={day} required /></Field>
        <div className="fields-two"><Field label="Opening quantity"><input name="opening" inputMode="decimal" defaultValue="0" required /></Field><Field label="Unit cost (₹)"><input name="cost" inputMode="decimal" defaultValue="0" required /></Field></div>
      </>}
      {kind === "series" && <>
        <Field label="Series prefix" hint="For example, SALE becomes SALE/000001"><input name="prefix" maxLength={8} placeholder="SALE" required autoFocus /></Field>
        <Field label="Date in the financial year"><input name="date" type="date" defaultValue={day} max={day} required /></Field>
      </>}
      {kind === "auditor" && <>
        <Field label="Auditor name"><input name="name" autoFocus required /></Field>
        <Field label="Password or PIN" hint="Use a password of at least 8 characters or a PIN of at least 6 digits"><input type="password" name="credential" minLength={6} required autoComplete="new-password" /></Field>
      </>}
      {kind === "codes" && <>
        <h3>{product?.name}</h3>
        <div className="fields-two"><Field label="Goods HSN"><input name="hsn" defaultValue={product?.hsn ?? ""} inputMode="numeric" required autoFocus /></Field><Field label="UQC" hint="For example, NOS or BOX"><input name="uqc" defaultValue={product?.uqc ?? ""} maxLength={3} required /></Field></div>
      </>}
      {kind === "barcode" && <>
        <h3>{product?.name}</h3>
        <Field label="Barcode" hint="Leave blank to remove the barcode"><input name="barcode" defaultValue={product?.barcode ?? ""} autoFocus autoComplete="off" spellCheck={false}
          onKeyDown={(event) => { if (event.key === "Enter") event.preventDefault() }} /></Field>
      </>}
      {kind === "location" && <Field label="Location name" hint="Use a name such as Shop floor or Warehouse"><input name="name" required maxLength={100} autoFocus /></Field>}
    </div>
    <Buttons busy={busy} label={label} onClose={onClose} addAnother={kind === "product" && Boolean(onAddAnother) && !sample} />
  </form>
}

export function TransactionForm({ kind, workspace, day, sample, finish, onClose, addMaster, replacement, quotation, salesOrder, draft, onBusy, closeGuard }: {
  kind: "sale" | "purchase"; workspace: Workspace; day: string; sample: boolean
  finish: Finish; onClose: () => void; addMaster: (kind: MasterKind) => void
  replacement?: { row: RegisterRow; snapshot: Record<string, unknown>; correctionOriginalId?: string }
  quotation?: Quotation
  salesOrder?: SalesOrder
  draft?: SavedDraft; onBusy: (busy: boolean) => void
  closeGuard: RefObject<(() => Promise<boolean>) | null>
}) {
  const sale = kind === "sale"
  const parties = workspace.parties.filter((party) => party.kind === (sale ? "customer" : "supplier"))
  const saved = quotation ? { ...quotation } as Record<string, unknown> : replacement?.snapshot
  const restored = draft?.data
  const savedParty = parties.find(entry => entry.id === (restored?.partyId || (sale ? saved?.customerId : saved?.supplierId)))
  const savedCustomer = saved?.customer as { phone?: string } | undefined
  const [partyId, setPartyId] = useState(restored?.partyId ?? quotation?.customerId ?? savedParty?.id ?? "")
  const [saleType, setSaleType] = useState(restored?.saleType ?? (savedParty?.gstin ? "b2b" : "b2c"))
  const [customerName, setCustomerName] = useState(restored?.customerName ?? "")
  const [customerPhone, setCustomerPhone] = useState(restored?.customerPhone ?? savedCustomer?.phone ?? savedParty?.phone ?? "")
  const [customerGstin, setCustomerGstin] = useState(restored?.customerGstin ?? "")
  const [customerState, setCustomerState] = useState(restored?.customerState ?? workspace.stateCode)
  const [customerAddress, setCustomerAddress] = useState(restored?.customerAddress ?? "")
  const supplierLabel = (entry: typeof parties[number]) => parties.filter(other => other.name.toLowerCase() === entry.name.toLowerCase()).length > 1
    ? `${entry.name} · ${entry.gstin ?? entry.stateCode + " · " + entry.id.slice(0, 8)}` : entry.name
  const [supplierName, setSupplierName] = useState(savedParty && !sale ? supplierLabel(savedParty) : restored?.supplierName ?? "")
  const [paymentMode, setPaymentMode] = useState(restored?.paymentMode ?? "credit")
  const [cash, setCash] = useState(restored?.cash ?? "")
  const [bank, setBank] = useState(restored?.bank ?? "")
  const [partySearch, setPartySearch] = useState(restored?.partySearch ?? "")
  const [date, setDate] = useState(restored?.date ?? replacement?.row.cancellationDate ?? replacement?.row.date ?? day)
  const [dueDate, setDueDate] = useState(restored?.dueDate ?? (typeof saved?.dueDate === "string" ? saved.dueDate : ""))
  const [branchId, setBranchId] = useState(restored?.branchId ?? String(saved?.branchId ?? ""))
  const [salespersonId, setSalespersonId] = useState(restored?.salespersonId ?? String(saved?.salespersonId ?? ""))
  const [customerPricing, setCustomerPricing] = useState(restored?.customerPricing ?? saved?.customerPricing !== false)
  const [overrideReason, setOverrideReason] = useState(restored?.creditOverrideReason ?? "")
  const [labels, setLabels] = useState<BusinessLabel[]>([])
  const [policyResult, setPolicyResult] = useState<{ id: string; billing?: Billing; error?: string }>()
  const [policyRefresh, refreshPolicy] = useState(0)
  useEffect(() => {
    if (sample || !native) return
    let active = true
    void call<BusinessLabel[]>("list_business_labels").then(rows => { if (active) setLabels(rows ?? []) }).catch(() => {})
    return () => { active = false }
  }, [sample])
  const policyId = !sample && native && sale && partyId !== "new" ? partyId : ""
  useEffect(() => {
    if (!policyId) return
    let active = true
    void call<Billing>("get_customer_billing", { id: policyId }).then(billing => {
      if (active) setPolicyResult({ id: policyId, billing })
    }).catch(reason => {
      if (active) setPolicyResult({ id: policyId, error: errorText(reason) })
    })
    return () => { active = false }
  }, [policyId, policyRefresh])
  const policy = policyResult?.id === policyId ? policyResult : undefined
  const billing = policy?.billing
  const suggestedDue = dueFromPolicy(date, billing)
  const [pos, setPos] = useState(restored?.pos ?? (typeof saved?.placeOfSupply === "string" ? saved.placeOfSupply : workspace.stateCode))
  const [seriesId, setSeriesId] = useState(restored?.seriesId ?? (typeof saved?.seriesId === "string" ? saved.seriesId : ""))
  const [reference, setReference] = useState(restored?.reference ?? (!sale && replacement ? replacement.row.reference : ""))
  const [rcm, setRcm] = useState(restored?.rcm ?? (saved?.reverseCharge === true))
  const [locationId, setLocationId] = useState(restored?.locationId ?? salesOrder?.locationId ?? (typeof saved?.locationId === "string" ? saved.locationId : ""))
  const [lines, setLines] = useState(() => {
    if (restored) return restored.lines
    if (!Array.isArray(saved?.lines) || !saved.lines.length) return [newLine()]
    return (saved.lines as Record<string, unknown>[]).map(line => ({
      ...newLine(), productId: String(line.productId ?? ""), quantity: String(Number(line.quantityMilli ?? 0) / 1000),
      price: String(Number(line.unitPricePaise ?? 0) / 100), rate: String(Number(line.gstBps ?? 0) / 100),
      discount: String(Number(line.manualDiscountPaise ?? line.discountPaise ?? 0) / 100),
      treatment: (line.treatment ?? "taxable") as SaleTreatment,
      itcStatus: (line.itcStatus ?? "eligible") as Entry["itcStatus"],
      supplierBatchNumber: typeof line.supplierBatchNumber === "string" ? line.supplierBatchNumber : undefined,
      expiryDate: typeof line.expiryDate === "string" ? line.expiryDate : undefined,
    }))
  })
  const focusLine = useRef<string | null>(null)
  function insertLine(after: string) {
    const entry = newLine()
    focusLine.current = entry.key
    setLines(previous => previous.flatMap(line => line.key === after ? [line, entry] : [line]))
  }
  const [scan, setScan] = useState("")
  const [scanMessage, setScanMessage] = useState<{ text: string; error?: boolean } | null>(null)
  const scanner = useRef<HTMLInputElement>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const request = useRef({ payload: "", id: crypto.randomUUID(), cashId: crypto.randomUUID(), bankId: crypto.randomUUID() })
  const availableSeries = workspace.series.filter((series) => date >= series.startsOn && date < series.endsBefore)
  const party = sale ? parties.find(entry => entry.id === partyId) : parties.find(entry => supplierLabel(entry).toLowerCase() === supplierName.trim().toLowerCase())
  const directCustomer = sale && partyId === "new"
  const savedId = useRef(draft?.id ?? crypto.randomUUID())
  const draftPayment = useRef({
    cashRequestId: restored?.cashRequestId ?? crypto.randomUUID(),
    bankRequestId: restored?.bankRequestId ?? crypto.randomUUID(),
  })
  const replacementReference = restored?.replacementReference ?? replacement?.row.reference ?? null
  const correctionOriginalId = restored?.correctionOriginalId ?? replacement?.correctionOriginalId
  const quotationId = restored?.quotationId ?? quotation?.id
  const quotationReference = restored?.quotationReference ?? quotation?.reference
  const salesOrderId = restored?.salesOrderId ?? salesOrder?.id
  const salesOrderReference = restored?.salesOrderReference ?? salesOrder?.reference
  const picking = useStockPicking(sale && !sample ? stockPickInput(date, locationId, lines, salesOrderId) : null)
  const draftData: DraftData = {
    partyId: sale ? partyId : party?.id ?? "", saleType, customerName, customerPhone, customerGstin,
    customerState, customerAddress, supplierName, paymentMode, cash, bank, partySearch, date, dueDate, pos,
    seriesId, reference, rcm, locationId, lines, replacementReference, correctionOriginalId, quotationId, quotationReference, salesOrderId, salesOrderReference,
    ...(branchId ? { branchId } : {}), ...(salespersonId ? { salespersonId } : {}),
    ...(sale && !customerPricing ? { customerPricing } : {}), ...(overrideReason ? { creditOverrideReason: overrideReason } : {}),
    ...draftPayment.current,
  }
  const draftSignature = JSON.stringify(draftData)
  const autosave = useDraftAutosave({
    enabled: !sample, busy, kind, id: savedId.current, initialRevision: draft?.revision,
    partyName: party?.name ?? (sale ? customerName : supplierName), data: draftData,
  })
  const [review, setReview] = useState<{ signature: string; result: Correction } | null>(null)
  const reviewSignature = JSON.stringify([draftSignature, picking.picks])
  const currentReview = review?.signature === reviewSignature ? review.result : null
  const prepareClose = useRef<() => Promise<boolean>>(async () => true)
  prepareClose.current = async () => {
    if (busy) return false
    try { await autosave.flush(); return true } catch { return false }
  }
  useLayoutEffect(() => {
    closeGuard.current = () => prepareClose.current()
    return () => { closeGuard.current = null }
  }, [closeGuard])

  async function closeForm() {
    if (await prepareClose.current()) onClose()
  }
  const supplierState = sale ? workspace.stateCode : party?.stateCode ?? workspace.stateCode
  const localTax = defaultLocalTax(supplierState)
  const visibleParties = parties.filter(entry => !sale || Boolean(entry.gstin) === (saleType === "b2b"))
    .filter(entry => entry.id === partyId || entry.name.toLowerCase().includes(partySearch.trim().toLowerCase())
      || entry.gstin?.includes(partySearch.trim().toUpperCase()))
  function change(key: string, patch: Partial<Entry>) {
    setLines((previous) => previous.map((line) => line.key === key ? { ...line, ...patch } : line))
  }

  function addScannedItem() {
    const code = scan.trim()
    if (busy || !code) return
    const product = workspace.products.find((item) => item.barcode === code)
    if (!product) {
      setScanMessage({ text: "No item has that barcode. Check the code or choose an item manually.", error: true })
      scanner.current?.focus()
      scanner.current?.select()
      return
    }
    try {
      const current = lines.find((line) => line.productId === product.id && line.treatment === "taxable")
      if (current) {
        const milli = decimalUnits(current.quantity, 3, "quantity") + 1000
        if (!Number.isSafeInteger(milli)) throw new Error("The quantity is too large.")
        const remainder = milli % 1000
        const fraction = String(remainder).padStart(3, "0").replace(/0+$/, "")
        const quantity = `${(milli - remainder) / 1000}${fraction ? "." + fraction : ""}`
        change(current.key, { quantity })
        setScanMessage({ text: `${product.name} quantity is now ${quantity}.` })
      } else {
        const blank = lines.find((line) => !line.productId && line.quantity === "1" && line.discount === "0" && line.treatment === "taxable")
        if (blank) change(blank.key, { productId: product.id })
        else {
          if (lines.length >= 500) throw new Error("An invoice can have up to 500 lines.")
          setLines((previous) => [...previous, { ...newLine(), productId: product.id }])
        }
        setScanMessage({ text: `${product.name} added.` })
      }
      setScan("")
      scanner.current?.focus()
    } catch (reason) { setScanMessage({ text: errorText(reason), error: true }) }
  }

  function lineAmounts() {
    const quantities = new Map<string, number>()
    const parsed = lines.map(line => {
      const quantityMilli = decimalUnits(line.quantity, 3, "quantity")
      quantities.set(line.productId, (quantities.get(line.productId) ?? 0) + quantityMilli)
      return { line, quantityMilli }
    })
    return parsed.map(({ line, quantityMilli }) => {
      const product = workspace.products.find((item) => item.id === line.productId)
      if (!product) throw new Error("Choose an item on each line.")
      const rule = customerPricing && sale && !quotationId && billing
        ? billingRule(billing.pricing, product.id, quantities.get(product.id) ?? 0) : undefined
      const manualDiscountPaise = decimalUnits(line.discount || "0", 2, "discount")
      const unitPricePaise = sale && !quotationId ? rule?.unitPricePaise ?? product.pricePaise : decimalUnits(line.price, 2, "unit price")
      const gross = (BigInt(quantityMilli) * BigInt(unitPricePaise) + 500n) / 1000n
      const automaticDiscount = Number((gross * BigInt(rule?.discountBps ?? 0) + 5000n) / 10000n)
      return { productId: product.id, quantityMilli, manualDiscountPaise, unitPricePaise,
        discountPaise: manualDiscountPaise + automaticDiscount,
        gstBps: sale && !quotationId ? product.gstBps : decimalUnits(line.rate, 2, "GST rate"),
        itcStatus: line.itcStatus,
        ...(!sale ? { supplierBatchNumber: line.supplierBatchNumber?.trim() || null, expiryDate: line.expiryDate || null } : {}) }
    })
  }
  function calculate() {
    const result = calculateInvoiceTax({
      taxpayer: sale ? workspace.taxpayerType ?? "regular" : "regular",
      supplierStateCode: sale ? workspace.stateCode : party?.stateCode ?? workspace.stateCode,
      placeOfSupply: { kind: "domestic", stateCode: pos, localTax },
      lines: lineAmounts().map(({ quantityMilli, discountPaise, unitPricePaise, gstBps }, index) =>
        ({ quantityMilli, discountPaise, unitPricePaise, gstRateBps: gstBps, treatment: lines[index].treatment, reverseCharge: !sale && rcm })),
    })
    return { ...result.totals, taxableValuePaise: !sale || workspace.taxpayerType === "regular"
      ? result.lines.reduce((net, line) => net + (line.treatment === "taxable" ? line.netValuePaise : 0), 0) : 0 }
  }
  let totals: ReturnType<typeof calculate> | undefined
  let previewLines: ReturnType<typeof lineAmounts> = []
  let paidNow = 0
  try { previewLines = lineAmounts(); totals = calculate() } catch { /* Incomplete drafts remain editable. */ }
  try {
    if (paymentMode === "cash" || paymentMode === "mixed") paidNow += decimalUnits(cash, 2, "cash amount")
    if (paymentMode === "bank" || paymentMode === "mixed") paidNow += decimalUnits(bank, 2, "bank amount")
  } catch { /* Incomplete payment amounts are validated before posting. */ }
  const addedCredit = Math.max(0, (totals?.amountDuePaise ?? 0) - paidNow)
  const exceedsLimit = Boolean(billing && billing.creditLimitPaise != null && addedCredit > 0
    && billing.usedCreditPaise + addedCredit > billing.creditLimitPaise)

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    setBusy(true)
    onBusy(true)
    setError("")
    try {
      if (!party && !directCustomer) throw new Error(sale ? "Choose a customer for this invoice." : "Enter a saved supplier’s name.")
      if (policyId && !policy) throw new Error("Wait for the customer’s billing settings to load.")
      if (policy?.error) throw new Error(policy.error)
      if (picking.needsReview) throw new Error("Review the batch picks again before posting.")
      const amounts = calculate()
      const inputs = lineAmounts()
      if (sale && (workspace.taxpayerType ?? "regular") === "regular" &&
        inputs.some((line, index) => line.gstBps === 0 && lines[index].treatment === "taxable")) {
        throw new Error("Choose nil-rated, exempt or non-GST for items with a 0% GST rate.")
      }
      const payload = sale
        ? { customerId: directCustomer ? "00000000-0000-0000-0000-000000000000" : partyId,
          customerPhone: customerPhone.replace(/\s/g, ""),
          newCustomer: directCustomer ? { name: customerName, stateCode: customerState, gstin: saleType === "b2b" ? customerGstin : null, billingAddress: customerAddress } : null,
          seriesId: seriesId || availableSeries[0]?.id, invoiceDate: date, dueDate: dueDate || null, placeOfSupply: pos, localTax, locationId: locationId || null,
          lines: inputs.map(({ productId, quantityMilli, manualDiscountPaise }, index) =>
            ({ productId, quantityMilli, discountPaise: manualDiscountPaise, treatment: lines[index].treatment })),
          ...(branchId ? { branchId } : {}), ...(salespersonId ? { salespersonId } : {}),
          ...(!customerPricing ? { customerPricing } : {}),
          ...(billing ? { billingPolicyRevision: billing.revision } : {}),
          ...(overrideReason.trim() ? { creditOverrideReason: overrideReason.trim() } : {}),
          ...(picking.picks ? { expiryPicks: picking.picks } : {}) }
        : { supplierId: party?.id ?? "", supplierReference: reference, billDate: date, dueDate: dueDate || null, placeOfSupply: pos, localTax, reverseCharge: rcm, locationId: locationId || null,
          ...(branchId ? { branchId } : {}),
          lines: inputs.map(({ manualDiscountPaise: _manualDiscount, ...line }) => line) }
      const cashPaise = sale && (paymentMode === "cash" || paymentMode === "mixed") ? decimalUnits(cash, 2, "cash amount") : 0
      const bankPaise = sale && (paymentMode === "bank" || paymentMode === "mixed") ? decimalUnits(bank, 2, "bank amount") : 0
      if (sale && paymentMode !== "credit" &&
          ((paymentMode !== "bank" && cashPaise <= 0) || (paymentMode !== "cash" && bankPaise <= 0) || cashPaise + bankPaise > amounts.amountDuePaise)) {
        throw new Error("Enter positive payment amounts within the invoice total.")
      }
      const signature = JSON.stringify([payload, cashPaise, bankPaise])
      if (request.current.payload !== signature) request.current = { payload: signature, id: crypto.randomUUID(), cashId: crypto.randomUUID(), bankId: crypto.randomUUID() }
      const draftRevision = sample ? null : await autosave.flush()
      const requestId = draftRevision != null ? savedId.current : request.current.id
      if (sample) {
        if (sale && inputs.some((line) => line.quantityMilli > (workspace.products.find((item) => item.id === line.productId)?.quantityMilli ?? 0))) throw new Error("A line exceeds available stock.")
        finish(`${sale ? "Invoice" : "Purchase"} added to the sample workspace`,
          { id: requestId, kind, reference: sale ? `DEMO/${requestId.slice(0, 6).toUpperCase()}` : reference,
            date, party: party?.name ?? customerName, totalPaise: amounts.amountDuePaise }, amounts.netValuePaise)
        return
      }
      const args = { input: { requestId, ...payload }, draftRevision,
        ...(sale ? { payment: paymentMode === "credit" ? null : { cashPaise, bankPaise,
          ...(draftRevision != null ? draftPayment.current : { cashRequestId: request.current.cashId, bankRequestId: request.current.bankId }) } } : {}) }
      if (correctionOriginalId) {
        const result = await call<Correction>(sale ? "correct_sale" : "correct_purchase", {
          ...args, correction: { originalId: correctionOriginalId, reviewToken: currentReview?.reviewToken ?? null },
        })
        if (result.posted) finish(`Correction posted as ${result.replacement.reference}`)
        else setReview({ signature: reviewSignature, result })
        return
      }
      const result = await call<{ invoiceNumber?: string; supplierReference?: string }>(
        salesOrderId ? "post_sales_order_invoice" : quotationId ? "post_quotation_invoice" : sale ? "post_sale" : "post_purchase",
        salesOrderId ? { ...args, orderId: salesOrderId } : quotationId ? { ...args, quotationId } : args,
      )
      finish(`${result.invoiceNumber ?? result.supplierReference ?? "Document"} posted`)
    } catch (reason) {
      setReview(null)
      const message = errorText(reason)
      if (message.includes("Review the batch picks again")) picking.invalidate()
      if (message.includes("Customer billing settings changed")) {
        setPolicyResult(undefined)
        refreshPolicy(value => value + 1)
      }
      setError(message)
    }
    finally { setBusy(false); onBusy(false) }
  }
  const missing = (!sale && !parties.length) || !workspace.products.length || (sale && !availableSeries.length)
  return <form className="drawer-form" onSubmit={(event) => void submit(event)}>
    <div className="drawer-body" inert={busy}>
      {sample && <Notice>Sample transactions stay in this preview.</Notice>}
      {quotationReference && <Notice>Invoice from {quotationReference}. The accepted customer, items and prices are carried into this invoice.</Notice>}
      {salesOrderReference && <Notice>Reserved stock for {salesOrderReference} will be used when you post.</Notice>}
      {replacementReference && <Notice>{correctionOriginalId
        ? `Correction for ${replacementReference}. The original stays active until you post the correction.`
        : `Replacement for ${replacementReference}. Review the date, prices and tax before posting.`}</Notice>}
      {error && <Notice danger>{error}</Notice>}
      {autosave.failed && <Notice danger>Could not save this draft. {autosave.failed}</Notice>}
      {missing && <div className="setup-needed"><h3>Before posting</h3>
        {!parties.length && <Button onClick={() => addMaster(sale ? "customer" : "supplier")}><Plus />{sale ? "Add customer" : "Add supplier"}</Button>}
        {!workspace.products.length && <Button onClick={() => addMaster("product")}><Plus />Add stock item</Button>}
        {sale && !availableSeries.length && <Button onClick={() => addMaster("series")}><Plus />Add invoice series</Button>}
      </div>}
      {sale && !quotationId && <div className="fields-two">
        <Field label="Sale type"><select value={saleType} onChange={(event) => {
          setSaleType(event.target.value); setPartyId(""); setPartySearch(""); setCustomerGstin("")
        }}><option value="b2c">B2C · Consumer sale</option><option value="b2b">B2B · GST-registered customer</option></select></Field>
        <Field label="Find customer by name or GSTIN"><input value={partySearch} onChange={event => {
          const value = event.target.value
          setPartySearch(value)
          const existing = parties.find(entry => entry.gstin === value.trim().toUpperCase())
          if (existing) { setSaleType("b2b"); setPartyId(existing.id); setPos(existing.stateCode); setCustomerPhone(existing.phone ?? "") }
        }} /></Field>
      </div>}
      <div className="fields-two">
        {sale ? <Field label="Customer"><select required disabled={Boolean(quotationId)} value={partyId} onChange={(event) => {
          setPartyId(event.target.value)
          const state = parties.find((entry) => entry.id === event.target.value)?.stateCode
          if (state) setPos(state)
          setCustomerPhone(parties.find(entry => entry.id === event.target.value)?.phone ?? "")
          if (sale && event.target.value === "new") setPos(customerState)
        }}><option value="">Choose a party</option>{visibleParties.map((entry) => <option key={entry.id} value={entry.id}>{entry.name}{entry.gstin ? ` · ${entry.gstin}` : ""}</option>)}
          <option value="new">Enter customer on this invoice</option></select></Field> :
          <Field label="Supplier name" hint="Type a saved supplier’s name."><input required list="purchase-supplier-names" value={supplierName}
            onChange={event => { setSupplierName(event.target.value); event.target.setCustomValidity("") }}
            onBlur={event => event.target.setCustomValidity(!supplierName.trim() || party ? "" : "Enter a saved supplier’s name.")} /><datalist id="purchase-supplier-names">{parties.map(entry => <option key={entry.id} value={supplierLabel(entry)} />)}</datalist></Field>}
        {!sale && parties.length > 0 && <div><Button onClick={() => addMaster("supplier")}>Add supplier</Button></div>}
        {directCustomer && <>
          <Field label="Customer name"><input required maxLength={200} value={customerName} onChange={event => setCustomerName(event.target.value)} /></Field>
          {saleType === "b2b" && <Field label="Customer GSTIN"><input required minLength={15} maxLength={15} value={customerGstin}
            onChange={(event) => {
              const gstin = event.target.value.toUpperCase()
              setCustomerGstin(gstin)
              const code = gstin.slice(0, 2)
              if (gstStates[code]) { setCustomerState(code); setPos(code) }
            }} /></Field>}
          <Field label="Customer state"><select value={customerState} onChange={(event) => {
            setCustomerState(event.target.value); setPos(event.target.value)
          }} required><StateOptions /></select></Field>
          <Field label="Customer billing address"><input required maxLength={1000} value={customerAddress} onChange={event => setCustomerAddress(event.target.value)} /></Field>
        </>}
        {sale && <Field label="Customer phone"><input type="tel" inputMode="tel" autoComplete="tel" pattern="(?:\+91[ ]?)?[0-9]{10}"
          required value={customerPhone} onChange={event => setCustomerPhone(event.target.value)} /></Field>}
        <Field label={sale ? "Invoice date" : "Bill date"}><input type="date" value={date} onChange={(event) => { setDate(event.target.value); setSeriesId("") }} required /></Field>
        <Field label="Due date" hint={suggestedDue && !dueDate ? "Suggested from the customer’s payment terms" : "Optional"}><input type="date" min={date || undefined} value={dueDate || suggestedDue} onChange={event => setDueDate(event.target.value)} /></Field>
        {(labels.some(label => label.kind === "branch") || branchId) && <Field label="Branch"><select value={branchId} onChange={event => setBranchId(event.target.value)}>
          <option value="">Unassigned</option>{labels.filter(label => label.kind === "branch").map(label => <option key={label.id} value={label.id}>{label.name}</option>)}
        </select></Field>}
        {sale && (labels.some(label => label.kind === "employee") || salespersonId) && <Field label="Salesperson"><select value={salespersonId} onChange={event => setSalespersonId(event.target.value)}>
          <option value="">Unassigned</option>{labels.filter(label => label.kind === "employee").map(label => <option key={label.id} value={label.id}>{label.name}</option>)}
        </select></Field>}
        {sale ? <Field label="Invoice series"><select required value={seriesId || availableSeries[0]?.id || ""} onChange={(event) => setSeriesId(event.target.value)}><option value="">Choose a series</option>{availableSeries.map((entry) => <option key={entry.id} value={entry.id}>{entry.prefix}</option>)}</select></Field>
          : <Field label="Supplier reference"><input maxLength={120} value={reference} onChange={(event) => setReference(event.target.value)} required /></Field>}
        <Field label="Place of supply"><select value={pos} onChange={event => setPos(event.target.value)} required disabled={Boolean(quotationId)}><StateOptions /></select></Field>
        <p className="subtle">GST split {pos === supplierState ? `CGST and ${localTax.toUpperCase()}` : "IGST"}</p>
        {((workspace.locations?.length ?? 0) > 1 || salesOrderId) && <Field label={sale ? "Sell from location" : "Receive into location"}><select value={locationId} disabled={Boolean(salesOrderId)} onChange={(event) => setLocationId(event.target.value)}>
          {workspace.locations?.map((location) => <option key={location.id ?? "main"} value={location.id ?? ""}>{location.name}</option>)}
        </select></Field>}
        {!sale && <label className="check-field"><input type="checkbox" checked={rcm} onChange={(event) => setRcm(event.target.checked)} />Reverse charge</label>}
      </div>
      {policy?.error && <Notice danger>{policy.error} <Button onClick={() => {
        setPolicyResult(undefined)
        refreshPolicy(value => value + 1)
      }}>Retry billing settings</Button></Notice>}
      {billing && <div className="stack">
        {billing.paymentTerm === "advance" && <Notice>Advance payment terms · {money(billing.advanceAvailablePaise)} in recorded customer advances.</Notice>}
        {billing.creditLimitPaise != null && <Notice danger={exceedsLimit}>
          Credit used {money(billing.usedCreditPaise)} of {money(billing.creditLimitPaise)} · Available {money(Math.max(0, billing.creditLimitPaise - billing.usedCreditPaise))}
          {exceedsLimit && " · This invoice exceeds the credit limit."}
        </Notice>}
        {exceedsLimit && billing.enforceLimit && <Field label="Owner credit override reason" hint="Post an exception with an audit record.">
          <input value={overrideReason} maxLength={500} required onChange={event => setOverrideReason(event.target.value)} />
        </Field>}
        {!quotationId && billing.pricing.length > 0 && <label className="check-field"><input type="checkbox" checked={customerPricing} onChange={event => setCustomerPricing(event.target.checked)} />Apply customer pricing</label>}
      </div>}
      <div className="line-heading"><h3>Line items</h3></div>
      {sale && !quotationId && <div>
        <div className="inline-form">
          <Field label="Scan or enter barcode" hint={sample ? "Try 000000000001" : undefined}>
            <input ref={scanner} value={scan} autoComplete="off" spellCheck={false} disabled={busy}
              onChange={(event) => { setScan(event.target.value); setScanMessage(null) }} onKeyDown={(event) => {
                if (event.key === "Enter" && !event.nativeEvent.isComposing) {
                  event.preventDefault()
                  addScannedItem()
                }
              }} />
          </Field>
          <Button onClick={addScannedItem} disabled={busy || !scan.trim()}>Add by barcode</Button>
        </div>
        {scanMessage && <Notice danger={scanMessage.error}>{scanMessage.text}</Notice>}
      </div>}
      {lines.map((line, index) => <div className="entry-line" key={line.key}>
        {!quotationId && <Field label={`Find item ${index + 1} by name or HSN`}><input ref={element => {
          if (element && focusLine.current === line.key) {
            focusLine.current = null
            element.focus()
          }
        }} value={line.search} autoComplete="off"
          onChange={event => change(line.key, { search: event.target.value })} /></Field>}
        <div className="entry-line-top">
          <Field label={`Item ${index + 1}`}><select value={line.productId} required disabled={Boolean(quotationId)} onChange={(event) => {
            const item = workspace.products.find((candidate) => candidate.id === event.target.value)
            change(line.key, { productId: event.target.value, rate: item ? String(item.gstBps / 100) : "", ...(!sale ? { price: item?.purchasePricePaise == null ? "" : String(item.purchasePricePaise / 100) } : {}) })
          }}><option value="">Choose an item</option>{workspace.products.filter(item => {
            const query = line.search.trim().toLowerCase()
            return item.id === line.productId || item.name.toLowerCase().includes(query) || item.hsn?.startsWith(query)
          }).map((item) => <option key={item.id} value={item.id}>{item.name}{item.hsn ? ` · HSN ${item.hsn}` : ""}</option>)}</select></Field>
          {!quotationId && lines.length > 1 && <button className="icon-button" type="button" aria-label={`Remove line ${index + 1}`} onClick={() => setLines((previous) => previous.filter((item) => item.key !== line.key))}><Trash2 /></button>}
        </div>
        <div className="fields-three">
          <Field label="Quantity"><input inputMode="decimal" readOnly={Boolean(quotationId)} value={line.quantity} onChange={(event) => change(line.key, { quantity: event.target.value })} required /></Field>
          {(!sale || quotationId) && <Field label="Unit price (₹)"><input inputMode="decimal" readOnly={Boolean(quotationId)} value={line.price} onChange={(event) => change(line.key, { price: event.target.value })} required /></Field>}
          <Field label="Discount (₹)"><input inputMode="decimal" readOnly={Boolean(quotationId)} value={line.discount} onChange={(event) => change(line.key, { discount: event.target.value })} /></Field>
          {sale && <Field label="GST treatment"><select value={line.treatment} disabled={Boolean(quotationId)} onChange={(event) => change(line.key, { treatment: event.target.value as SaleTreatment })}>
            {Object.entries(saleTreatments).map(([value, label]) => <option key={value} value={value}>{label}</option>)}
          </select></Field>}
          {!sale && <><Field label="GST rate (%)"><input inputMode="decimal" value={line.rate} onChange={(event) => change(line.key, { rate: event.target.value })} required /></Field>
            <Field label="ITC eligibility"><select value={line.itcStatus} onChange={(event) => change(line.key, { itcStatus: event.target.value as Entry["itcStatus"] })}><option value="eligible">Eligible</option><option value="ineligible">Ineligible</option><option value="blocked">Blocked</option></select></Field></>}
        </div>
        {sale && !quotationId && previewLines[index] && <p className="subtle">
          {money(previewLines[index].unitPricePaise)} per unit
          {previewLines[index].discountPaise > previewLines[index].manualDiscountPaise && ` · Customer discount ${money(previewLines[index].discountPaise - previewLines[index].manualDiscountPaise)}`}
        </p>}
        {!sale && <div className="fields-two">
          <Field label="Supplier batch number (optional)"><input value={line.supplierBatchNumber ?? ""} maxLength={100} autoComplete="off"
            onChange={event => change(line.key, { supplierBatchNumber: event.target.value })} /></Field>
          <Field label="Expiry date (optional)"><input type="date" min="0001-01-01" max="9999-12-31" value={line.expiryDate ?? ""}
            onChange={event => change(line.key, { expiryDate: event.target.value })} /></Field>
        </div>}
        {!quotationId && <Button onClick={() => insertLine(line.key)} disabled={busy || lines.length >= 500} aria-label={`Add product after item ${index + 1}`}><Plus />Add product</Button>}
      </div>)}
      {sale && !sample && <StockPicking picking={picking} busy={busy}
        productNames={lines.map(line => workspace.products.find(product => product.id === line.productId)?.name ?? "Item")} />}
      {sale && <div className="fields-three">
        <Field label="Payment mode"><select value={paymentMode} onChange={event => setPaymentMode(event.target.value)}>
          <option value="credit">Pay later</option><option value="cash">Cash</option><option value="bank">Bank</option><option value="mixed">Mixed · Cash and bank</option>
        </select></Field>
        {(paymentMode === "cash" || paymentMode === "mixed") && <Field label="Cash amount (₹)"><input type="number" step="0.01" min="0.01" required value={cash} onChange={event => setCash(event.target.value)} /></Field>}
        {(paymentMode === "bank" || paymentMode === "mixed") && <Field label="Bank amount (₹)"><input type="number" step="0.01" min="0.01" required value={bank} onChange={event => setBank(event.target.value)} /></Field>}
      </div>}
      <dl className="document-totals"><div><dt>Net value</dt><dd>{totals ? money(totals.netValuePaise) : "—"}</dd></div>
        {sale && <div><dt>Taxable value</dt><dd>{totals ? money(totals.taxableValuePaise) : "—"}</dd></div>}
        <div><dt>{rcm ? "Recipient GST" : "GST"}</dt><dd>{totals ? money(rcm ? totals.recipientReverseChargePaise : totals.supplierTaxPaise) : "—"}</dd></div>
        <div className="document-grand"><dt>{sale ? "Invoice total" : "Supplier payable"}</dt><dd>{totals ? money(totals.amountDuePaise) : "—"}</dd></div></dl>
      {currentReview && <CorrectionReview correction={currentReview} />}
    </div>
    <div className="drawer-actions">
      {!sample && (autosave.saved || autosave.dirty) && <span role="status" className="subtle">{autosave.saving
        ? "Saving draft…" : autosave.dirty ? "Draft changes pending" : "Draft saved"}</span>}
      <Button disabled={busy} onClick={() => void closeForm()}>Close</Button>
      {autosave.failed && <Button disabled={busy} onClick={onClose}>Close without saving</Button>}
      {!sample && <Button disabled={busy || autosave.saving || (autosave.saved && !autosave.dirty)}
        onClick={() => void autosave.flush(true).catch(() => {})}>Save draft</Button>}
      <Button type="submit" variant="primary" disabled={busy || missing}>{busy ? "Working…" : correctionOriginalId
        ? currentReview ? "Post correction" : "Review correction" : sale ? "Post invoice" : "Post purchase"}</Button>
    </div>
  </form>
}

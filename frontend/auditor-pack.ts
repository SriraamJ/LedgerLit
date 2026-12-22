import { strToU8, zipSync } from "fflate"
import type { AuditEvent, FilingReview, InvoiceDesign, RegisterRow } from "./data"
import { invoicePrintData, type Snapshot } from "./invoice-print-data"
import { accountingExport, hsnExport, reconciliationExport, registerExport, reports, type ReportKind, type ReportResponse } from "./report-data"
import { reportWorkbookBytes } from "./report-workbook"
import type { ExportReport, ReportContext } from "./report-export"
import { gstr3bExport, type Gstr3bReport } from "./gstr3b-working-report"
import type { GstFilingStatus } from "./gst-filing-record"
import type { Statement } from "./gstr2b-import"
import { matchPurchases, reconciliationReport, validateStatementIdentity, type PurchaseForMatch } from "./gstr2b-match"

type SupplierCredit = {
  reference: string; noteDate: string; supplier: string; supplierGstin: string | null; billReference: string
  billDate: string; reason: string; netPaise: number; totalPaise: number; stockCostPaise: number
  receivablePaise: number
  tax: { igstPaise: number; cgstPaise: number; sgstPaise: number; utgstPaise: number }
}

type StatementInput = { data: Statement; filename: string; tolerancePaise: number; confirmed: boolean }

export type AuditorPackData = {
  company: { name: string; legalName: string; address: string | null; gstin: string | null; invoiceDesign?: InvoiceDesign }
  from: string
  through: string
  generatedAt: string
  appVersion: string
  register: RegisterRow[]
  invoices: { id: string; snapshot: Snapshot; original: Snapshot | null }[]
  auditLog: (AuditEvent & { deviceId: string })[]
  preflight: FilingReview
  gstr3b: Gstr3bReport | null
  gstr1Filing: GstFilingStatus
  gstr3bFiling: GstFilingStatus
  gstr2bPurchases: PurchaseForMatch[] | null
  supplierCredits: SupplierCredit[]
  trialBalance: ReportResponse
  profitAndLoss: ReportResponse
  balanceSheet: ReportResponse
  cash: ReportResponse
  bank: ReportResponse
}

function filingRecords(data: AuditorPackData, context: ReportContext, month: string): ExportReport {
  const statuses = [["GSTR-1", data.gstr1Filing], ["GSTR-3B", data.gstr3bFiling]] as const
  return {
    ...context, id: "filing-records", title: "GST filing records", filePeriod: month,
    details: { Coverage: "Acknowledgements entered in LedgerLit for the selected filing period." },
    columns: [["form", "Return"], ["from", "First filing month"], ["through", "Last filing month"], ["arn", "Acknowledgement reference"],
      ["filed", "Filed on"], ["lock", "GSTR-1 posting lock"], ["outward", "Filed outward tax", "paise"],
      ["rcm", "Filed reverse-charge liability", "paise"], ["itc", "Filed net ITC", "paise"],
      ["cash", "Paid through cash ledger", "paise"], ["credit", "Paid through credit ledger", "paise"]],
    rows: statuses.flatMap(([label, status]) => {
      if (!status.record) return []
      const { reference, filedOn, figures } = status.record
      return [[label, status.from.slice(0, 7), status.filingMonth.slice(0, 7), reference, filedOn,
        label === "GSTR-1" ? status.lockedMonths > 0 ? "Locked" : "Reopened" : null,
        figures?.outwardTaxPaise ?? null, figures?.reverseChargePaise ?? null, figures?.netItcPaise ?? null,
        figures?.paidCashPaise ?? null, figures?.paidItcPaise ?? null]]
    }),
  }
}

function supplierCredits(data: AuditorPackData, context: ReportContext, month: string): ExportReport {
  return {
    ...context, id: "supplier-credit-note-register", title: "Supplier credit note register", filePeriod: month,
    details: { From: data.from, Through: data.through },
    columns: [["reference", "Credit note number"], ["date", "Credit note date"], ["supplier", "Supplier"], ["gstin", "Supplier GSTIN"],
      ["bill", "Original bill number"], ["billDate", "Original bill date"], ["reason", "Reason"],
      ["net", "Net credit", "paise"], ["igst", "IGST", "paise"], ["cgst", "CGST", "paise"],
      ["sgst", "SGST / UTGST", "paise"], ["total", "Total supplier credit", "paise"],
      ["applied", "Applied to original bill", "paise"], ["receivable", "Supplier credit receivable at posting", "paise"], ["stock", "Stock value removed", "paise"]],
    rows: data.supplierCredits.map(row => [row.reference, row.noteDate, row.supplier, row.supplierGstin, row.billReference,
      row.billDate, row.reason, row.netPaise, row.tax.igstPaise, row.tax.cgstPaise, row.tax.sgstPaise + row.tax.utgstPaise,
      row.totalPaise, row.totalPaise - row.receivablePaise, row.receivablePaise, row.stockCostPaise]),
  }
}

const jsonBytes = (data: unknown) => strToU8(JSON.stringify(data, null, 2) + "\n")
const registerKinds = ["sale", "purchase", "payment"] as const
const accountKeys = {
  trial_balance: "trialBalance", profit_and_loss: "profitAndLoss", balance_sheet: "balanceSheet", cash: "cash", bank: "bank",
} as const satisfies Record<ReportKind, keyof AuditorPackData>

function documentPath(row: RegisterRow) {
  // The UUID keeps names unique across financial years and series after sanitizing references.
  const safe = (value: string) => value.replace(/[^A-Za-z0-9_-]+/g, "-").slice(0, 100)
  return `documents/${row.kind === "credit" ? "credit-note" : "invoice"}-${safe(row.reference)}-${safe(row.id)}.pdf`
}

async function checksum(bytes: Uint8Array<ArrayBuffer>) {
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes))
  return Array.from(hash, (value) => value.toString(16).padStart(2, "0")).join("")
}

export async function buildAuditorPack(data: AuditorPackData, onProgress: (progress: string) => void, statement?: StatementInput) {
  const { company, preflight, register } = data
  const month = data.from.slice(0, 7)
  const context: ReportContext = { companyName: company.name, gstin: company.gstin }
  const documents = register.filter((row) => row.kind === "sale" || row.kind === "credit")
  const entries = new Map<string, Uint8Array<ArrayBuffer>>()
  const add = (path: string, bytes: Uint8Array<ArrayBuffer>) => {
    if (entries.has(path)) throw new Error("The auditor pack has two files with the same name.")
    entries.set(path, bytes)
  }
  if (documents.length > 65_000) throw new Error("This month has too many documents for one ZIP file.")
  onProgress("Preparing report workbooks…")
  for (const kind of registerKinds) {
    const report = registerExport(kind, month, context, register.filter((row) => row.kind === kind || (kind === "sale" && row.kind === "credit")))
    add(`reports/${report.id}.xlsx`, reportWorkbookBytes(report))
  }
  for (const [kind] of reports) {
    const report = accountingExport(kind, data[accountKeys[kind]], month, context)
    add(`reports/${report.id}.xlsx`, reportWorkbookBytes(report))
  }
  const reconciliation = reconciliationExport(preflight, month, context)
  const hsn = hsnExport(preflight, month, context)
  add(`gst/${reconciliation.id}.xlsx`, reportWorkbookBytes(reconciliation))
  add(`gst/${hsn.id}.xlsx`, reportWorkbookBytes(hsn))
  add("gst/preflight-issues.json", jsonBytes(preflight.issues))
  const previewPath = preflight.previewJson ? "gst/gstr1-preview.json" : null
  if (previewPath && preflight.previewJson) add(previewPath, strToU8(preflight.previewJson))
  const credits = supplierCredits(data, context, month)
  add(`reports/${credits.id}.xlsx`, reportWorkbookBytes(credits))
  if (data.gstr3b) {
    const report = gstr3bExport(data.gstr3b, context)
    add(`gst/${report.id}.xlsx`, reportWorkbookBytes(report))
  }
  const filed = filingRecords(data, context, month)
  if (filed.rows.length) add(`gst/${filed.id}.xlsx`, reportWorkbookBytes(filed))
  if (statement) {
    validateStatementIdentity(statement.data, company.gstin, month)
    if ((!statement.data.gstin || !statement.data.month) && !statement.confirmed) {
      throw new Error("Confirm the GSTIN and reporting month for this statement.")
    }
    if (!data.gstr2bPurchases) throw new Error("The purchase records for GSTR-2B are missing from the pack.")
    const result = matchPurchases(statement.data, data.gstr2bPurchases, month, statement.tolerancePaise)
    const report = reconciliationReport(result, statement.data, context, month, statement.tolerancePaise, statement.filename)
    add(`gst/${report.id}.xlsx`, reportWorkbookBytes(report))
  }
  add("audit/audit-log.json", jsonBytes(data.auditLog))

  if (documents.length) {
    const { makeInvoicePdf } = await import("./auditor-invoice-pdf")
    const snapshots = new Map(data.invoices.map((row) => [row.id, row]))
    for (const [index, document] of documents.entries()) {
      onProgress(`Generating PDF ${index + 1} of ${documents.length}…`)
      const saved = snapshots.get(document.id)
      if (!saved) throw new Error(`The saved document ${document.reference} is missing from this report.`)
      const invoice = invoicePrintData(document, saved.snapshot, company, saved.original ?? undefined)
      add(documentPath(document), await makeInvoicePdf(invoice))
    }
  }

  onProgress("Checking files and compressing ZIP…")
  const files = await Promise.all([...entries].map(async ([path, bytes]) => ({
    path, bytes: bytes.byteLength, sha256: await checksum(bytes),
  })))
  const gstr1 = previewPath
    ? { status: "preview", path: previewPath, note: "For review only. Portal acceptance is pending." }
    : { status: "unavailable", path: null, note: "The selected month has no eligible LedgerLit GSTR-1 preview. See gst/preflight-issues.json." }
  const manifest = {
    formatVersion: 1,
    companyName: company.name,
    gstin: company.gstin,
    period: { month, from: data.from, through: data.through },
    generatedAt: data.generatedAt,
    appVersion: data.appVersion,
    gstr1,
    gstr3b: { path: data.gstr3b ? "gst/gstr-3b-working-report.xlsx" : null,
      period: data.gstr3b ? { from: data.gstr3b.from, through: data.gstr3b.through } : null,
      note: data.gstr3b ? null : "The selected filing period does not have regular taxpayer status." },
    filingRecords: filed.rows.length ? "gst/filing-records.xlsx" : null,
    gstr2bReconciliation: statement ? "gst/gstr2b-reconciliation.xlsx" : null,
    auditTimeZone: "Asia/Kolkata",
    files,
  }
  add("manifest.json", jsonBytes(manifest))
  const bytes = zipSync(Object.fromEntries(entries), { level: 1 })
  return {
    bytes,
    filename: `ledgerlit-auditor-pack-${company.gstin && /^[A-Z0-9]{15}$/.test(company.gstin) ? company.gstin + "-" : ""}${month}.zip`,
    documentCount: documents.length,
    previewIncluded: Boolean(previewPath),
  }
}

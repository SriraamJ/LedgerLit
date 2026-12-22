import { invoke, isTauri } from "@tauri-apps/api/core"
import type { IffDocument } from "./gstr1-iff"
import type { DocumentTemplate } from "./document-templates"

export const native = isTauri()
export const call = <T>(command: string, args?: Record<string, unknown>) => invoke<T>(command, args)

export interface Account {
  userId: string
  companyId: string
  displayName: string
  role: "owner" | "auditor"
}
export interface Company { id: string; name: string }
export interface Party { id: string; name: string; stateCode: string; gstin: string | null; kind: "customer" | "supplier"; phone?: string | null; billingAddress?: string }
export interface Product {
  id: string; name: string; pricePaise: number; gstBps: number; quantityMilli: number
  onHandMilli?: number; reservedMilli?: number; availableMilli?: number
  stockValuePaise: number; hsn: string | null; uqc: string | null; barcode?: string | null; purchasePricePaise?: number | null; minimumStockMilli?: number | null
}
export interface Series { id: string; prefix: string; startsOn: string; endsBefore: string }
export interface StockLocation { id: string | null; name: string }
export const mainStockLocation: StockLocation = { id: null, name: "Main" }
export interface InvoiceDesign {
  displayName: string; logo: string | null; bankName: string; accountName: string; accountNumber: string; ifsc: string
  invoiceTemplate?: DocumentTemplate; quotationTemplate?: DocumentTemplate
}
export interface Workspace {
  name: string; stateCode: string; gstin: string | null; taxpayerType: "regular" | "composition" | "unregistered"
  legalName?: string; address?: string | null
  parties: Party[]; products: Product[]; series: Series[]; creditSeries?: Series[]
  locations?: StockLocation[]
  invoiceDesign?: InvoiceDesign
}
export type DocumentKind = "sale" | "purchase" | "credit" | "payment"
export interface RegisterRow {
  id: string; kind: DocumentKind; reference: string; date: string; party: string; totalPaise: number
  netPaise?: number | null; taxPaise?: number | null; partyGstin?: string | null
  hsnCodes?: string | null
  cancelledAt?: string | null; cancellationDate?: string | null; dueDate?: string | null
}
export interface Point { date: string; salesPaise: number; purchasesPaise: number }
export interface Period {
  salesPaise: number; purchasesPaise: number; receivablePaise: number; payablePaise: number
  documents: number; rows: RegisterRow[]; trend: Point[]
}
export interface Outstanding {
  documentId: string; partyId: string; partyName: string; documentDate: string
  documentReference: string; outstandingPaise: number; paidPaise: number; creditedPaise: number; totalPaise: number
  openingBalance?: boolean; dueDate?: string | null
}
export interface Amounts { netPaise: number; cgstPaise: number; sgstPaise: number; utgstPaise: number; igstPaise: number }
export interface FilingIssue { code: string; documentId: string | null; documentNumber: string | null; linePosition: number | null; message: string }
export type FilingFrequency = "monthly" | "quarterly"
export interface FilingReview {
  month: string; documentsReviewed: number; splitB2bB2c: boolean; portalExportAvailable: boolean
  filingMonth?: string; from?: string; through?: string; frequency?: FilingFrequency
  iffBooks?: IffDocument[]
  cancelledInvoices?: number
  previewJson?: string | null
  issues: FilingIssue[]; books: Amounts; journal: Amounts; difference: Amounts
  hsnPreview?: { recipientGroup: string; hsnSac: string; uqc: string; rateBps: number; quantityMilli: number; amounts: Amounts }[]
}
export interface AuditEvent {
  id: string; actorUserId: string; action: string; entityType: string; entityId: string
  createdAt: string; reason: string | null; oldValuesJson: string | null; newValuesJson: string | null
}

const currency = new Intl.NumberFormat("en-IN", { style: "currency", currency: "INR", maximumFractionDigits: 2, minimumFractionDigits: 0 })
const currencyWithPaise = new Intl.NumberFormat("en-IN", { style: "currency", currency: "INR", maximumFractionDigits: 2, minimumFractionDigits: 2 })
const dateFormat = new Intl.DateTimeFormat("en-IN", { timeZone: "UTC", day: "2-digit", month: "short", year: "numeric" })
const monthFormat = new Intl.DateTimeFormat("en-IN", { timeZone: "UTC", month: "long", year: "numeric" })
export const money = (paise: number) => (paise % 100 === 0 ? currency : currencyWithPaise).format(paise / 100)
export const quantity = (milli: number) => new Intl.NumberFormat("en-IN", { maximumFractionDigits: 3 }).format(milli / 1000)
export const dayLabel = (date: string) => dateFormat.format(new Date(date))
export const monthLabel = (month: string) => monthFormat.format(new Date(month + "-01"))
export const titleCase = (word: string) => word.replaceAll("_", " ").replace(/^./, (letter) => letter.toUpperCase())
export const errorText = (error: unknown) => typeof error === "string" ? error : error instanceof Error ? error.message : "The operation could not be completed."
export const today = () => new Intl.DateTimeFormat("sv-SE", { timeZone: "Asia/Kolkata", dateStyle: "short" }).format(new Date())
export const documentName: Record<DocumentKind, string> = { sale: "Sales invoice", purchase: "Purchase bill", credit: "Credit note", payment: "Payment" }

export function monthRange(month: string) {
  const [year, number] = month.split("-").map(Number)
  const end = new Date(Date.UTC(year, number, 0)).toISOString().slice(0, 10)
  return { from: month + "-01", through: end }
}

export function shiftMonth(month: string, offset: number) {
  const [year, number] = month.split("-").map(Number)
  return new Date(Date.UTC(year, number - 1 + offset, 1)).toISOString().slice(0, 7)
}

export function fiscalStart(date: string) {
  const [year, month] = date.split("-").map(Number)
  return `${month < 4 ? year - 1 : year}-04-01`
}

export function decimalUnits(input: string, digits: number, label: string) {
  const match = /^(\d+)(?:\.(\d+))?$/.exec(input.trim())
  if (!match || (match[2]?.length ?? 0) > digits) throw new Error(`Enter a valid ${label} with up to ${digits} decimal places.`)
  const result = BigInt(match[1] + (match[2] ?? "").padEnd(digits, "0"))
  if (result > BigInt(Number.MAX_SAFE_INTEGER)) throw new Error(`The ${label} is too large.`)
  return Number(result)
}
export const saleTreatments = {
  taxable: "Taxable",
  "nil-rated": "Nil-rated",
  exempt: "Exempt",
  "non-gst": "Non-GST",
} as const
export type SaleTreatment = keyof typeof saleTreatments

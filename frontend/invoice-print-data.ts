import { dayLabel, quantity, type InvoiceDesign, type RegisterRow } from "./data"
import { gstStateLabel } from "./gst-states"
import type { DocumentTemplate } from "./document-templates"
import type { Quotation } from "./quotations"
import type { Workspace } from "./data"

export type Snapshot = Record<string, unknown>
const text = (value: unknown) => typeof value === "string" ? value : ""
const number = (value: unknown) => typeof value === "number" ? value : 0
const record = (value: unknown): Snapshot => value && typeof value === "object" ? value as Snapshot : {}
const lines = (value: unknown): Snapshot[] => Array.isArray(value) ? value.map(record) : []
const wholeRupees = new Intl.NumberFormat("en-IN")
function rupees(paise: number) {
  const magnitude = BigInt(Math.abs(paise))
  const sign = paise < 0 ? "-" : ""
  return `${sign}${wholeRupees.format(magnitude / 100n)}.${String(magnitude % 100n).padStart(2, "0")}`
}

const units = ["", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
  "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen"]
const tens = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"]
const groups = [[10_000_000, "crore"], [100_000, "lakh"], [1_000, "thousand"], [100, "hundred"]] as const

function words(value: number): string {
  for (const [divisor, label] of groups) {
    if (value >= divisor) {
      const remainder = value % divisor
      return `${words(Math.floor(value / divisor))} ${label}${remainder ? ` ${words(remainder)}` : ""}`
    }
  }
  if (value < 20) return units[value] || "zero"
  return [tens[Math.floor(value / 10)], units[value % 10]].filter(Boolean).join(" ")
}

function amountInWords(paise: number) {
  const whole = Math.floor(paise / 100)
  const fraction = paise % 100
  const main = `${whole === 1 ? "One rupee" : `Rupees ${words(whole)}`}`
  return `${main}${fraction ? ` and ${words(fraction)} ${fraction === 1 ? "paisa" : "paise"}` : ""} only`
}

const taxComponents = [
  ["CGST", "cgstPaise"], ["SGST", "sgstPaise"], ["UTGST", "utgstPaise"], ["IGST", "igstPaise"],
] as const

export function invoicePrintData(
  row: RegisterRow, snapshot: Snapshot, company: { name: string; legalName?: string; address?: string | null; invoiceDesign?: InvoiceDesign }, original?: Snapshot,
) {
  const credit = row.kind === "credit"
  const invoiceType = snapshot.documentType === "bill_of_supply" ? "Bill of supply"
    : snapshot.documentType === "invoice_cum_bill_of_supply" ? "Invoice-cum-bill of supply"
    : snapshot.documentType === "tax_invoice" ? "Tax invoice" : "Sales invoice"
  const cancellation = record(snapshot.cancellation)
  const cancellationDate = text(cancellation.date)
  const title = credit ? (record(snapshot.taxTreatment).kind === "commercial" ? "Commercial credit note" : "Credit note")
    : cancellationDate ? `Cancelled ${invoiceType.toLowerCase()}` : invoiceType
  const supplierName = text(snapshot.supplierName) || company.legalName || company.name
  const supplierAddress = text(snapshot.supplierAddress) || company.address
  const customer = record(snapshot.customer)
  const originalLines = lines(original?.lines)
  const tax = record(snapshot.tax)
  const payment = record(snapshot.payment)
  const cash = number(payment.cashPaise)
  const bank = number(payment.bankPaise)
  const gstin = text(snapshot.supplierGstin)
  const gstInvoice = credit ? record(snapshot.taxTreatment).kind === "gst"
    : snapshot.taxpayerType === "regular" && snapshot.documentType !== "bill_of_supply"
  const printLines = lines(snapshot.lines)
  const taxable = (line: Snapshot) => gstInvoice && (credit || !line.treatment || line.treatment === "taxable")
    ? number(line.netPaise) : 0
  const supply = text(snapshot.placeOfSupply)
  const design = company.invoiceDesign
  return {
    template: design?.invoiceTemplate ?? "classic" as DocumentTemplate,
    quotation: false,
    terms: "",
    status: "",
    credit, title, supplierName, supplierAddress, gstin,
    displayName: design?.displayName && design.displayName !== supplierName ? design.displayName : "",
    logo: design?.logo ?? null,
    bank: !credit && design?.accountNumber ? design : null,
    customerName: text(customer.name) || row.party, customerAddress: text(customer.billingAddress), customerGstin: text(customer.gstin),
    customerPhone: text(customer.phone),
    dueDate: !credit && typeof snapshot.dueDate === "string" ? dayLabel(snapshot.dueDate) : "",
    reference: row.reference, date: dayLabel(row.date), placeOfSupply: gstStateLabel(supply),
    originalReference: text(snapshot.invoiceNumber), originalDate: snapshot.invoiceDate ? dayLabel(text(snapshot.invoiceDate)) : "",
    reason: text(snapshot.reason),
    cancellationDate: cancellationDate ? dayLabel(cancellationDate) : "",
    cancellationReason: text(cancellation.reason),
    labels: ["Item", "HSN / SAC", credit ? "Returned" : "Quantity", ...(!credit ? ["Unit price (INR)"] : []), "Net value (INR)", "Taxable value (INR)", "GST (INR)"],
    items: printLines.map((line) => {
      const source = credit ? originalLines[number(line.linePosition) - 1] : line
      const lineTax = record(line.tax)
      const taxTotal = taxComponents.reduce((total, [, key]) => total + number(lineTax[key]), 0)
      const count = number(credit ? line.returnedMilli : line.quantityMilli)
      const unit = text(source?.uqc)
      const discount = number(line.discountPaise)
      return {
        name: text(line.productName), discount: !credit && discount > 0 ? rupees(discount) : "",
        hsnSac: text(source?.hsnSac), quantity: count ? quantity(count) + (unit ? " " + unit : "") : "",
        price: rupees(number(line.unitPricePaise)), net: rupees(number(line.netPaise)), taxable: rupees(taxable(line)), gst: rupees(taxTotal),
        rate: credit ? "" : line.treatment === "nil-rated" ? "Nil-rated"
          : line.treatment === "exempt" ? "Exempt"
          : line.treatment === "non-gst" ? "Non-GST"
          : typeof line.gstBps === "number" ? line.gstBps / 100 + "%" : "",
      }
    }),
    amountInWords: amountInWords(row.totalPaise),
    totals: [
      ["Net value", rupees(number(snapshot.netPaise))],
      ["Taxable value", rupees(printLines.reduce((sum, line) => sum + taxable(line), 0))],
      ...taxComponents.filter(([, key]) => number(tax[key]) !== 0).map(([label, key]) => [label, rupees(number(tax[key]))]),
      ...(cash ? [["Paid at issue · Cash", rupees(cash)]] : []),
      ...(bank ? [["Paid at issue · Bank", rupees(bank)]] : []),
      [credit ? "Total credit" : "Invoice total", rupees(row.totalPaise)],
    ],
  }
}

export function quotationPrintData(quote: Quotation, workspace: Workspace, template: DocumentTemplate): ReturnType<typeof invoicePrintData> {
  const design = workspace.invoiceDesign
  const supplierName = workspace.legalName || workspace.name
  const customer = workspace.parties.find(party => party.id === quote.customerId)
  return {
    template, quotation: true, terms: quote.terms, status: quote.status === "cancelled" ? "Cancelled" : quote.status === "expired" ? "Expired" : "",
    credit: false, title: "Quotation", supplierName, supplierAddress: workspace.address ?? null, gstin: workspace.gstin ?? "",
    displayName: design?.displayName && design.displayName !== supplierName ? design.displayName : "",
    logo: design?.logo ?? null, bank: null,
    customerName: quote.customerName, customerAddress: quote.customerAddress ?? customer?.billingAddress ?? "",
    customerGstin: quote.customerGstin === undefined ? customer?.gstin ?? "" : quote.customerGstin ?? "",
    customerPhone: "", dueDate: dayLabel(quote.validUntil),
    reference: quote.reference, date: dayLabel(quote.issuedOn), placeOfSupply: gstStateLabel(quote.placeOfSupply),
    originalReference: "", originalDate: "", reason: "", cancellationDate: "", cancellationReason: "",
    labels: ["Item", "HSN / SAC", "Quantity", "Unit price (INR)", "Net value (INR)", "Taxable value (INR)", "GST (INR)"],
    items: quote.lines.map(line => ({
      name: line.productName, discount: line.discountPaise ? rupees(line.discountPaise) : "",
      hsnSac: line.hsnSac ?? "", quantity: quantity(line.quantityMilli) + (line.uqc ? " " + line.uqc : ""),
      price: rupees(line.unitPricePaise), net: rupees(line.netPaise),
      taxable: rupees(line.treatment === "taxable" && workspace.taxpayerType === "regular" ? line.netPaise : 0),
      gst: rupees(line.gstPaise), rate: line.treatment === "taxable" ? `${line.gstBps / 100}%` : line.treatment,
    })),
    amountInWords: amountInWords(quote.totalPaise),
    totals: [["Net value", rupees(quote.netPaise)], ["GST", rupees(quote.gstPaise)], ["Quotation total", rupees(quote.totalPaise)]],
  }
}

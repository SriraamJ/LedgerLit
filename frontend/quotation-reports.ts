import { dayLabel, titleCase } from "./data"
import type { Quotation } from "./quotations"
import type { ExportReport, ReportContext } from "./report-export"

export type QuoteReportKind = "pending" | "conversion"

export function quotationReport({
  quotes, kind, from, through, customerId, today, context,
}: {
  quotes: Quotation[]; kind: QuoteReportKind; from: string; through: string
  customerId: string; today: string; context: ReportContext
}): ExportReport {
  if (from && through && from > through) throw new Error("Choose an end date on or after the start date.")
  const cohort = quotes.filter(quote => (!customerId || quote.customerId === customerId)
    && (!from || quote.issuedOn >= from) && (!through || quote.issuedOn <= through))
  const pending = cohort.filter(quote => !quote.invoiceId && quote.validUntil >= today
    && ["draft", "sent", "accepted"].includes(quote.status))
  const converted = cohort.filter(quote => Boolean(quote.invoiceId))
  const amount = (rows: Quotation[]) => rows.reduce((total, row) => {
    const sum = total + row.totalPaise
    if (!Number.isSafeInteger(sum)) throw new Error("The quotation report total is too large. Choose a smaller date range.")
    return sum
  }, 0)
  const details = {
    "Issued from": from ? dayLabel(from) : "All dates",
    "Issued through": through ? dayLabel(through) : "All dates",
    ...(customerId ? { Customer: cohort[0]?.customerName ?? "Selected customer" } : {}),
  }
  const commonColumns: ExportReport["columns"] = [
    ["reference", "Quotation"], ["customer", "Customer"], ["issued", "Issued"], ["validUntil", "Valid until"],
    ["status", "Status"], ["total", "Quoted total (INR)", "paise"],
  ]
  const commonRow = (quote: Quotation) => [quote.reference, quote.customerName, quote.issuedOn, quote.validUntil,
    quote.invoiceId ? "Invoiced" : titleCase(quote.status), quote.totalPaise]
  if (kind === "pending") return {
    ...context, id: "pending-quotations", title: "Pending quotations", details,
    totals: [
      { key: "pending", label: "Pending quotes", value: pending.length },
      { key: "pendingValue", label: "Pending quoted value (INR)", value: amount(pending), unit: "paise" },
    ],
    columns: [...commonColumns, ["followUp", "Follow-up date"]],
    rows: pending.map(quote => [...commonRow(quote), quote.followUpOn ?? null]),
  }
  return {
    ...context, id: "quotation-conversion", title: "Quotation conversion",
    details: { ...details, Basis: "Quotes issued in the selected range. A conversion is a linked posted invoice." },
    totals: [
      { key: "issued", label: "Quotes issued", value: cohort.length },
      { key: "converted", label: "Quotes converted", value: converted.length },
      { key: "conversionRate", label: "Conversion rate (%)", value: cohort.length ? Math.round(converted.length * 10000 / cohort.length) : 0, unit: "bps" },
      { key: "convertedQuoteValue", label: "Converted quoted value (INR)", value: amount(converted), unit: "paise" },
    ],
    columns: [...commonColumns, ["invoice", "Invoice number"], ["invoiceDate", "Invoice date"]],
    rows: cohort.map(quote => [...commonRow(quote), quote.invoiceNumber, quote.invoiceDate ?? null]),
  }
}

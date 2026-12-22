import { dayLabel, documentName, monthLabel, monthRange, titleCase, type Amounts, type FilingReview, type Product, type RegisterRow } from "./data"
import type { ExportReport, ReportContext } from "./report-export"

export function isLowStock(product: Product) {
  return product.minimumStockMilli != null && product.quantityMilli <= product.minimumStockMilli
}

export function reorderWorksheet(products: Product[], day: string, context: ReportContext): ExportReport {
  return {
    ...context, id: "reorder-worksheet", title: "Reorder worksheet", filePeriod: day,
    details: { "As of": day },
    columns: [["item", "Item"], ["barcode", "Barcode"], ["hsn", "HSN"], ["uqc", "Units (UQC)"],
      ["quantityMilli", "In stock", "milli"], ["minimumStockMilli", "Minimum stock", "milli"],
      ["shortfallMilli", "Shortfall to minimum", "milli"]],
    rows: products.filter(isLowStock).map(item => {
      const minimum = item.minimumStockMilli ?? 0
      return [item.name, item.barcode ?? null, item.hsn, item.uqc, item.quantityMilli, minimum,
        Math.max(0, minimum - item.quantityMilli)]
    }),
  }
}

export function registerExport(kind: "sale" | "purchase" | "payment", month: string, context: ReportContext, rows: RegisterRow[], filters: Record<string, string> = {}): ExportReport {
  const titles = { sale: "Sales register", purchase: "Purchase register", payment: "Payment register" }
  const range = monthRange(month)
  return {
    ...context, id: titles[kind].toLowerCase().replace(" ", "-"), title: titles[kind], filePeriod: month, details: { From: range.from, Through: range.through, ...filters },
    columns: [
      ["date", "Date"], ["kind", "Document type"], ["reference", "Reference"], ["party", "Party"],
      ...(kind === "payment" ? [] : [
        ["dueDate", "Due date"], ["partyGstin", "Party GSTIN"], ["hsn", "HSN / SAC"], ["netPaise", "Net amount (INR)", "paise"], ["taxPaise", "GST (INR)", "paise"],
      ] satisfies ExportReport["columns"]),
      ["totalPaise", kind === "purchase" ? "Payable (INR)" : "Amount (INR)", "paise"],
      ...(kind !== "payment" ? [["status", "Status"], ["cancellationDate", "Cancellation effective date"], ["cancelledAt", "Cancelled at (UTC)"]] satisfies ExportReport["columns"] : []),
    ],
    rows: rows.map((row) => [
      row.date, documentName[row.kind], row.reference, row.party,
      ...(kind === "payment" ? [] : [row.dueDate ?? null, row.partyGstin ?? null, row.hsnCodes ?? null, row.netPaise ?? null, row.taxPaise ?? null]),
      row.totalPaise,
      ...(kind !== "payment" ? [row.cancelledAt ? "Cancelled" : "Posted", row.cancellationDate ?? null, row.cancelledAt ?? null] : []),
    ]),
  }
}

export type ReportKind = "trial_balance" | "profit_and_loss" | "balance_sheet" | "cash" | "bank"
export const reports = [
  ["trial_balance", "Trial balance"], ["profit_and_loss", "Profit & loss"], ["balance_sheet", "Balance sheet"], ["cash", "Cash book"], ["bank", "Bank book"],
] as const
type DebitCredit = { debitPaise: number; creditPaise: number }
type ReportRow = {
  accountName?: string; accountCode?: string; accountClass?: string; amountPaise?: number
  opening?: DebitCredit; closing?: DebitCredit; movement?: DebitCredit
  postingDate?: string; sourceId?: string; sourceType?: string; reference?: string | null
  receiptsPaise?: number; paymentsPaise?: number; runningBalancePaise?: number
}
export type ReportResponse = {
  rows: ReportRow[]; balanced?: boolean; opening?: DebitCredit; movement?: DebitCredit; closing?: DebitCredit
  openingPaise?: number; receiptsPaise?: number; paymentsPaise?: number; closingPaise?: number; entryCount?: number
  revenuePaise?: number; costOfSalesPaise?: number; grossProfitPaise?: number; expensesPaise?: number; netProfitPaise?: number
  assetsPaise?: number; liabilitiesPaise?: number; equityPaise?: number; accumulatedEarningsPaise?: number
  liabilitiesAndEquityPaise?: number; differencePaise?: number
}

const accountingTotals = [
  ["openingPaise", "Opening balance"], ["receiptsPaise", "Receipts"], ["paymentsPaise", "Payments"], ["closingPaise", "Closing balance"],
  ["revenuePaise", "Revenue"], ["costOfSalesPaise", "Cost of sales"], ["grossProfitPaise", "Gross profit"], ["expensesPaise", "Expenses"],
  ["netProfitPaise", "Net profit"], ["assetsPaise", "Assets"], ["liabilitiesPaise", "Liabilities"], ["equityPaise", "Equity"],
  ["accumulatedEarningsPaise", "Accumulated earnings"], ["liabilitiesAndEquityPaise", "Liabilities and equity"], ["differencePaise", "Difference"],
] as const

const debitCreditColumns = [["opening", "Opening"], ["movement", "Period"], ["closing", "Closing"]] as const

export function accountingExport(type: ReportKind, report: ReportResponse, month: string, context: ReportContext): ExportReport {
  const { from, through } = monthRange(month)
  const title = reports.find(([key]) => key === type)![1]
  const details: Record<string, string> = type === "balance_sheet" ? { "As of": through } : { From: from, Through: through }
  if (report.balanced !== undefined) details.Balanced = report.balanced ? "Yes" : "No"
  const base: ExportReport = { ...context, id: title.toLowerCase().replace(" & ", "-and-").replaceAll(" ", "-"), title,
    filePeriod: month, details, columns: [], rows: [] }
  const totals: NonNullable<ExportReport["totals"]> = accountingTotals.flatMap(([key, label]) => {
    const value = report[key]
    return value === undefined ? [] : [{ key, label: label + " (INR)", value, unit: "paise" as const }]
  })
  if (type === "cash" || type === "bank") return {
    ...base, totals,
    columns: [["postingDate", "Date"], ["reference", "Reference"], ["sourceType", "Source"],
      ["receiptsPaise", "Receipts (INR)", "paise"], ["paymentsPaise", "Payments (INR)", "paise"], ["runningBalancePaise", "Balance (INR)", "paise"]],
    rows: report.rows.map((row) => [row.postingDate ?? null, row.reference ?? null, row.sourceType ? titleCase(row.sourceType) : null,
      row.receiptsPaise ?? null, row.paymentsPaise ?? null, row.runningBalancePaise ?? null]),
  }
  const columns: ExportReport["columns"] = [["accountCode", "Account code"], ["accountName", "Account"], ["accountClass", "Class"]]
  const keys = (row: ReportRow) => [row.accountCode ?? null, row.accountName ?? null, row.accountClass ? titleCase(row.accountClass) : null]
  if (type === "trial_balance") {
    const balanceColumns = debitCreditColumns.flatMap<ExportReport["columns"][number]>(([key, label]) => [
      [key + "DebitPaise", label + " debit (INR)", "paise"], [key + "CreditPaise", label + " credit (INR)", "paise"],
    ])
    const balances = (row: ReportRow) => debitCreditColumns.flatMap(([key]) => [row[key]?.debitPaise ?? null, row[key]?.creditPaise ?? null])
    const amounts = balances(report)
    balanceColumns.forEach(([key, label, unit], i) => {
      const value = amounts[i]
      if (value !== null) totals.push({ key, label, unit, value })
    })
    return { ...base, totals, columns: [...columns, ...balanceColumns], rows: report.rows.map((row) => [...keys(row), ...balances(row)]) }
  }
  return { ...base, totals, columns: [...columns, ["amountPaise", "Amount (INR)", "paise"]],
    rows: report.rows.map((row) => [...keys(row), row.amountPaise ?? null]) }
}

const outwardColumns: ExportReport["columns"] = [
  ["netPaise", "Net value (INR)", "paise"], ["cgstPaise", "CGST (INR)", "paise"], ["sgstPaise", "SGST (INR)", "paise"],
  ["utgstPaise", "UTGST (INR)", "paise"], ["igstPaise", "IGST (INR)", "paise"],
]
function outwardAmounts(row: Amounts) {
  return [row.netPaise, row.cgstPaise, row.sgstPaise, row.utgstPaise, row.igstPaise]
}

export function reconciliationRows(review: FilingReview) {
  return [["Books", review.books], ["Journal", review.journal], ["Difference", review.difference]] as const
}

export function reconciliationExport(review: FilingReview, month: string, context: ReportContext): ExportReport {
  return {
    ...context, id: "books-reconciliation", title: "Books reconciliation", filePeriod: month,
    details: { Period: review.from && review.through ? `${dayLabel(review.from)} to ${dayLabel(review.through)}` : monthLabel(month), "Documents reviewed": String(review.documentsReviewed), ...(review.cancelledInvoices
      ? { "Cancelled invoices": String(review.cancelledInvoices) } : {}) },
    columns: [["source", "Source"], ...outwardColumns],
    rows: reconciliationRows(review).map(([label, row]) => [label, ...outwardAmounts(row)]),
  }
}
export function hsnExport(review: FilingReview, month: string, context: ReportContext): ExportReport {
  return {
    ...context, id: "hsn-summary-preview", title: "HSN/SAC summary preview", filePeriod: month,
    details: { Period: review.from && review.through ? `${dayLabel(review.from)} to ${dayLabel(review.through)}` : monthLabel(month), Coverage: "Lines with verified codes in GSTR-1 preflight" },
    columns: [["recipientGroup", "Buyer group"], ["hsnSac", "HSN/SAC"], ["uqc", "UQC"],
      ["rateBps", "GST rate (%)", "bps"], ["quantityMilli", "Quantity", "milli"], ...outwardColumns],
    rows: (review.hsnPreview ?? []).map((row) => [row.recipientGroup === "combined" ? "Combined" : row.recipientGroup.toUpperCase(),
      row.hsnSac, row.uqc, row.rateBps, row.quantityMilli, ...outwardAmounts(row.amounts)]),
  }
}

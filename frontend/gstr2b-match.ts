import { monthLabel, monthRange } from "./data"
import { addPaise, taxKeys, type InvoiceAmounts, type Statement, type StatementInvoice } from "./gstr2b-import"
import type { ExportReport, ReportContext } from "./report-export"

export type PurchaseForMatch = InvoiceAmounts & {
  id: string; gstin: string | null; supplier: string; reference: string; date: string; reverseCharge: boolean
  kind?: StatementInvoice["kind"]
}
export const statusLabels = {
  matched: "Matched", mismatch: "Value mismatch", books_only: "Only in books",
  statement_only: "Only in GSTR-2B", review: "Needs review",
} as const
export type MatchStatus = keyof typeof statusLabels
export type MatchRow = { status: MatchStatus; statement: StatementInvoice | null; purchase: PurchaseForMatch | null; detail: string }
type Totals = { count: number; statementTaxable: number; booksTaxable: number; statementTax: number; booksTax: number }
export type Reconciliation = { rows: MatchRow[]; totals: Record<MatchStatus, Totals>; excludedBills: number }

const moneyKeys = ["taxablePaise", ...taxKeys] as const
const componentLabels = ["Taxable value", "IGST", "CGST", "SGST/UTGST", "Cess"]

type DocumentAmounts = InvoiceAmounts & { kind?: StatementInvoice["kind"] }
export function signedDocumentAmount(row: DocumentAmounts, value: number) {
  return row.kind === "credit_note" ? -value : value
}
export function invoiceTax(row: DocumentAmounts | null) {
  return row ? signedDocumentAmount(row, taxKeys.reduce((total, key) => addPaise(total, row[key]), 0)) : 0
}
export function matchDocumentName(row: DocumentAmounts) {
  return row.kind === "credit_note" ? "Credit note" : row.kind === "debit_note" ? "Debit note" : "Invoice"
}

export function validateStatementIdentity(statement: Statement, gstin: string | null | undefined, month: string) {
  if (!gstin) throw new Error("Add the company GSTIN before matching a GSTR-2B statement.")
  if (statement.gstin && statement.gstin !== gstin) throw new Error("The statement GSTIN differs from the active company’s GSTIN.")
  if (statement.month && statement.month !== month) {
    throw new Error(`The statement is for ${monthLabel(statement.month)}. Select that reporting month and try again.`)
  }
}

export function statementBooksFrom(statement: Statement, month: string) {
  return statement.invoices.reduce((earliest, row) => {
    const originalDate = row.original?.date ?? row.date
    const first = row.date < originalDate ? row.date : originalDate
    return first < earliest ? first : earliest
  }, month + "-01")
}

function documentKey(row: StatementInvoice | PurchaseForMatch) {
  return JSON.stringify([row.kind ?? "invoice", row.gstin?.toUpperCase(), row.reference.replace(/\s+/gu, "").toUpperCase(), row.date])
}

function groupByDocument<T extends StatementInvoice | PurchaseForMatch>(rows: T[]) {
  const groups = new Map<string, T[]>()
  for (const row of rows) {
    const key = documentKey(row)
    const group = groups.get(key)
    if (group) group.push(row)
    else groups.set(key, [row])
  }
  return groups
}

export function matchPurchases(statement: Statement, purchases: PurchaseForMatch[], month: string, tolerancePaise: number): Reconciliation {
  const { from, through } = monthRange(month)
  const inPeriod = (row: PurchaseForMatch) => row.date >= from && row.date <= through
  const eligible = purchases.filter((row) => row.gstin && row.date <= through)
  const books = groupByDocument(eligible)
  const incoming = groupByDocument(statement.invoices.filter(row => !row.original))
  const rows: MatchRow[] = []
  for (const amendment of statement.invoices.filter(row => row.original)) {
    const original = amendment.original!
    const candidates = books.get(documentKey({ ...amendment, ...original })) ?? []
    const detail = `Amendment of ${original.reference} dated ${original.date}. `
    rows.push({ status: "review", statement: amendment, purchase: candidates.length === 1 ? candidates[0] : null,
      detail: detail + (candidates.length === 1 ? "Compare the revised values with the original books entry."
        : candidates.length ? "Multiple original books entries share the same identity." : "No original books entry found.") })
  }
  for (const [key, invoices] of incoming) {
    const candidates = books.get(key) ?? []
    books.delete(key)
    if (invoices.length > 1 || candidates.length > 1) {
      const detail = "Multiple entries share the same GSTIN, document number, type and date."
      for (const invoice of invoices) rows.push({ status: "review", statement: invoice, purchase: null, detail })
      for (const bill of candidates) rows.push({ status: "review", statement: null, purchase: bill, detail })
    } else if (candidates.length === 0) {
      rows.push({ status: "statement_only", statement: invoices[0], purchase: null, detail: "No books entry with the same GSTIN, document number, type and date." })
    } else {
      const invoice = invoices[0]
      const purchase = candidates[0]
      const differences = moneyKeys.flatMap((field, i) => Math.abs(invoice[field] - purchase[field]) > tolerancePaise ? [componentLabels[i]] : [])
      if (Math.abs(invoiceTax(invoice) - invoiceTax(purchase)) > tolerancePaise) differences.push("Total GST")
      const reverseChargeDiffers = invoice.reverseCharge !== null && invoice.reverseCharge !== purchase.reverseCharge
      rows.push({
        status: differences.length ? "mismatch" : reverseChargeDiffers ? "review" : "matched",
        statement: invoice, purchase, detail: [...differences, ...(reverseChargeDiffers ? ["Reverse-charge flag"] : [])].join(", "),
      })
    }
  }
  for (const bills of books.values()) {
    for (const purchase of bills.filter(inPeriod)) {
      rows.push({ status: bills.length > 1 ? "review" : "books_only", statement: null, purchase,
        detail: bills.length > 1 ? "Multiple books entries share this document identity." : "No original GSTR-2B entry with the same GSTIN, document number, type and date." })
    }
  }
  const statuses = Object.keys(statusLabels) as MatchStatus[]
  const totals = Object.fromEntries(statuses.map((status) =>
    [status, { count: 0, statementTaxable: 0, booksTaxable: 0, statementTax: 0, booksTax: 0 }])) as Record<MatchStatus, Totals>
  for (const row of rows) {
    const group = totals[row.status]
    group.count++
    group.statementTaxable = addPaise(group.statementTaxable, row.statement ? signedDocumentAmount(row.statement, row.statement.taxablePaise) : 0)
    // Amendment comparisons display the original books row as context. It may also appear in its own match.
    const countedPurchase = row.statement?.original ? null : row.purchase
    group.booksTaxable = addPaise(group.booksTaxable, countedPurchase ? signedDocumentAmount(countedPurchase, countedPurchase.taxablePaise) : 0)
    group.statementTax = addPaise(group.statementTax, invoiceTax(row.statement))
    group.booksTax = addPaise(group.booksTax, invoiceTax(countedPurchase))
  }
  return { rows, totals, excludedBills: purchases.filter((row) => !row.gstin && inPeriod(row)).length }
}

export function reconciliationReport(
  result: Reconciliation, statement: Statement, context: ReportContext, month: string, tolerancePaise: number, filename: string,
): ExportReport {
  const totals: NonNullable<ExportReport["totals"]> = []
  for (const [key, status] of Object.entries(statusLabels)) {
    const group = result.totals[key as MatchStatus]
    totals.push({ key: `${key}Count`, label: `${status} rows`, value: group.count },
      { key: `${key}BooksTaxablePaise`, label: `${status} · books taxable (INR)`, value: group.booksTaxable, unit: "paise" },
      { key: `${key}StatementTaxablePaise`, label: `${status} · 2B taxable (INR)`, value: group.statementTaxable, unit: "paise" },
      { key: `${key}BooksTaxPaise`, label: `${status} · books GST (INR)`, value: group.booksTax, unit: "paise" },
      { key: `${key}StatementTaxPaise`, label: `${status} · 2B GST (INR)`, value: group.statementTax, unit: "paise" })
  }
  const amounts = (row: DocumentAmounts | null) => [
    ...moneyKeys.map((key) => row ? signedDocumentAmount(row, row[key]) : null), row ? invoiceTax(row) : null,
  ]
  const columns = (side: string): ExportReport["columns"] => [
    ...moneyKeys.map((field, i): ExportReport["columns"][number] => [side + field, `${side} ${componentLabels[i]} (INR)`, "paise"]),
    [side + "TaxPaise", `${side} total GST (INR)`, "paise"],
  ]
  return {
    ...context, id: "gstr2b-reconciliation", title: "GSTR-2B purchase reconciliation", filePeriod: month,
    details: {
      Month: monthLabel(month), File: filename, Tolerance: `${tolerancePaise} paise per amount`,
      "Recipient GSTIN": statement.gstin ?? "Confirmed manually", "Statement month": statement.month ?? "Confirmed manually",
      "Coverage": "B2B invoices, notes and amendment review", "Other sections": statement.skipped.join(", ") || "None listed",
      "Books without supplier GSTIN": String(result.excludedBills),
    },
    totals,
    columns: [["status", "Status"], ["gstin", "Supplier GSTIN"], ["supplier", "Supplier"], ["kind", "Document type"], ["reference", "Document number"],
      ["date", "Document date"], ["itc", "Portal ITC status"], ["detail", "Details"], ...columns("Books"), ...columns("2B")],
    rows: result.rows.map(({ status, statement: portal, purchase, detail }) => {
      const invoice = portal ?? purchase!
      return [statusLabels[status], invoice.gstin, invoice.supplier, matchDocumentName(invoice), invoice.reference, invoice.date, portal?.itc ?? null,
        detail, ...amounts(purchase), ...amounts(portal)]
    }),
  }
}

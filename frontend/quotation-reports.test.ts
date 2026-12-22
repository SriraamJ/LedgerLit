import { expect, test } from "vitest"
import type { Quotation } from "./quotations"
import { quotationReport } from "./quotation-reports"

const row = {
  id: "1", reference: "QT/1", revision: 1, status: "draft", customerId: "customer", customerName: "Buyer",
  placeOfSupply: "33", issuedOn: "2026-12-01", validUntil: "2026-12-31", terms: "", lines: [],
  netPaise: 10000, gstPaise: 1800, totalPaise: 11800, invoiceId: null, invoiceNumber: null,
} satisfies Quotation
const filters = { from: "2026-12-01", through: "2026-12-31", customerId: "customer", today: "2026-12-21", context: { companyName: "Test" } }

test("pending excludes expired and converted quotes and reports follow-up dates", () => {
  const pending = { ...row, followUpOn: "2026-12-21" }
  const expired = { ...row, reference: "QT/2", validUntil: "2026-12-02" }
  const converted = { ...row, reference: "QT/3", invoiceId: "inv", invoiceNumber: "INV/1" }
  const report = quotationReport({ ...filters, quotes: [pending, expired, converted], kind: "pending" })
  expect(report.rows).toEqual([["QT/1", "Buyer", "2026-12-01", "2026-12-31", "Draft", 11800, "2026-12-21"]])
  expect(report.totals?.find(total => total.key === "pendingValue")?.value).toBe(11800)
})

test("conversion counts the selected issue-date cohort with real invoice links", () => {
  const converted = { ...row, reference: "QT/2", invoiceId: "inv", invoiceNumber: "INV/1", invoiceDate: "2027-01-03" }
  const otherCustomer = { ...row, customerId: "other", reference: "QT/3" }
  const older = { ...row, issuedOn: "2026-11-30", reference: "QT/4" }
  const report = quotationReport({ ...filters, quotes: [row, converted, otherCustomer, older], kind: "conversion" })
  expect(report.rows).toHaveLength(2)
  expect(report.rows[1].slice(-2)).toEqual(["INV/1", "2027-01-03"])
  expect(report.totals?.find(total => total.key === "conversionRate")?.value).toBe(5000)
})

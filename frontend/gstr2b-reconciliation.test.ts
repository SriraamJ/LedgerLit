import { expect, test } from "vitest"
import { strToU8, zipSync } from "fflate"
import { utils, write } from "xlsx"
import { importAmount, importMonth, parseStatementJson, readBoundedZip } from "./gstr2b-import"
import { parseStatementWorkbook } from "./gstr2b-workbook"
import { matchPurchases, reconciliationReport, type PurchaseForMatch } from "./gstr2b-match"

const recipient = "27AAPFU0939F1ZV"
const supplier = "27AAPFU0939F2ZU"
const baseInvoice = { inum: "inv / 001", dt: "02-09-2026", rev: "N", itcavl: "N" }
const json = (invoices: unknown[]) => strToU8(JSON.stringify({
  gstin: recipient, rtnprd: "092026",
  data: { docdata: { b2b: [{ ctin: supplier, trdnm: "Fixture supplier", inv: invoices }], impg: [{}], cdnr: [] } },
}))

test("matches supplier credits by document type and links amendments to original documents", () => {
  const parsed = parseStatementJson(strToU8(JSON.stringify({
    gstin: recipient, rtnprd: "092026", docdata: {
      cdnr: [{ ctin: supplier, nt: [{ ntnum: "CN-1", typ: "C", dt: "02-09-2026", txval: -10, cgst: -0.9, sgst: -0.9 }] }],
      b2ba: [{ ctin: supplier, inv: [{ ...baseInvoice, inum: "Revised", oinum: "Original", oidt: "01-08-2026",
        txval: 100, cgst: 9, sgst: 9 }] }],
    },
  })))
  const amounts = { taxablePaise: 1000, cgstPaise: 90, sgstPaise: 90, igstPaise: 0, cessPaise: 0 }
  const shared = { gstin: supplier, supplier: "Supplier", reverseCharge: false }
  const purchases: PurchaseForMatch[] = [
    { ...shared, ...amounts, id: "credit", reference: "CN-1", date: "2026-09-02", kind: "credit_note" },
    { ...shared, ...amounts, id: "different-kind", reference: "CN-1", date: "2026-09-02", kind: "invoice" },
    { ...shared, ...amounts, id: "original", reference: "Original", date: "2026-08-01", kind: "invoice" },
  ]
  const result = matchPurchases(parsed, purchases, "2026-09", 0)
  expect(result.rows).toEqual(expect.arrayContaining([
    expect.objectContaining({ status: "matched", purchase: purchases[0] }),
    expect.objectContaining({ status: "books_only", purchase: purchases[1] }),
    expect.objectContaining({ status: "review", purchase: purchases[2] }),
  ]))
  expect(result.totals.matched.booksTaxable).toBe(-1000)
  expect(result.totals.matched.statementTax).toBe(-180)
})

test("reads amended Excel notes with the original identity and the portal tax columns", () => {
  const workbook = utils.book_new()
  utils.book_append_sheet(workbook, utils.aoa_to_sheet([
    ["Note type", "Note number", "Note date", "GSTIN of supplier", "Trade/Legal name", "Credit note details", "", "", "Taxable Value", "Tax Amount"],
    ["", "", "", "", "", "Note number", "Note type", "Note date", "", "IGST", "CGST", "State/UT Tax", "CGST", "State/UT Tax"],
    ["C", "CN-OLD", "02-08-2026", supplier, "Fixture supplier", "CN-NEW", "Credit Note", "02-09-2026", -20, 0, -1.8, -1.8, 999, 999],
  ]), "B2B-CDNRA")
  const statement = parseStatementWorkbook(new Uint8Array(write(workbook, { type: "array", bookType: "xlsx" })))
  expect(statement.skipped).toEqual([])
  expect(statement.invoices[0]).toMatchObject({
    reference: "CN-NEW", kind: "credit_note", taxablePaise: 2000, cgstPaise: 180, sgstPaise: 180,
    original: { reference: "CN-OLD", date: "2026-08-02", kind: "credit_note" },
  })
})

test("parses current and older B2B JSON tax layouts without double-counting", () => {
  const parsed = parseStatementJson(json([
    { ...baseInvoice, txval: 100.12, igst: 0, cgst: 9.01, sgst: 9.01, cess: 0 },
    { ...baseInvoice, inum: "INV/002", items: [{ txval: 80.1, camt: 7.21, samt: 7.21 }, { txval: 20.02, camt: 1.8, samt: 1.8 }] },
  ]))
  expect(parsed).toMatchObject({ gstin: recipient, month: "2026-09", skipped: ["impg"] })
  expect(parsed.invoices).toHaveLength(2)
  expect(parsed.invoices[0]).toMatchObject({ gstin: supplier, reference: "inv / 001", taxablePaise: 10012, cgstPaise: 901, sgstPaise: 901,
    igstPaise: 0, cessPaise: 0, itc: "N", reverseCharge: false, date: "2026-09-02" })
  expect(parsed.invoices[1]).toMatchObject({ taxablePaise: 10012, cgstPaise: 901, sgstPaise: 901 })
  expect(() => parseStatementJson(json([{ ...baseInvoice, txval: 0.001, cgst: 0 }]))).toThrow(/two decimal places/)
  expect(() => parseStatementJson(json([{ ...baseInvoice, dt: "31-09-2026", txval: 100, cgst: 0 }]))).toThrow(/date is invalid/)
  expect(() => parseStatementJson(strToU8('{"fp":"092026","b2b":[]}'))).toThrow(/document data/)
  expect(importAmount("₹1,23,456.78", "amount")).toBe(12345678)
})

test("reads Excel grouped headings, serial dates, and formatted invoice numbers", () => {
  const workbook = utils.book_new()
  utils.book_append_sheet(workbook, utils.aoa_to_sheet([["GSTIN of recipient", recipient], ["Tax period", "Sep 2026"]]), "Summary")
  const date = (Date.UTC(2026, 8, 2) - Date.UTC(1899, 11, 30)) / 86_400_000
  const detail = utils.aoa_to_sheet([
    ["GSTIN of supplier", "Trade/Legal name", "Invoice Details", "", "Taxable Value (₹)", "Integrated Tax (₹)", "Central Tax (₹)", "State/UT Tax (₹)", "Cess (₹)", "ITC Availability"],
    ["", "", "Invoice number", "Invoice Date"],
    [supplier, "Fixture supplier", 12, date, 100.12, 0, 9.01, 9.01, 0, "No"],
  ])
  detail.C3.z = "00000"
  utils.book_append_sheet(workbook, detail, "B2B")
  utils.book_append_sheet(workbook, utils.aoa_to_sheet([["Other section"]]), "CDNR")
  const bytes = () => new Uint8Array(write(workbook, { type: "array", bookType: "xlsx" }))
  const parsed = parseStatementWorkbook(bytes())
  expect(parsed).toMatchObject({ gstin: recipient, month: "2026-09", skipped: ["CDNR"] })
  expect(parsed.invoices[0]).toMatchObject({ reference: "00012", date: "2026-09-02", taxablePaise: 10012, cgstPaise: 901, itc: "No" })
  detail.E3.f = "100+0.12"
  expect(() => parseStatementWorkbook(bytes())).toThrow(/calculated or invalid/)
  expect(() => readBoundedZip(zipSync({ "statement.json": strToU8("1234") }), 3, "json")).toThrow(/import limit/)
})

test("reads the Portal workbook's merged recipient, financial year and month on Read me", () => {
  const workbook = utils.book_new()
  const readMe = utils.aoa_to_sheet([
    ["GSTR-2B"], [], [], ["Financial Year", null, "2026-27"],
    ["Tax Period", null, "October"], ["GSTIN", null, recipient],
  ])
  readMe["!merges"] = ["A4:B4", "C4:F4", "A5:B5", "C5:F5", "A6:B6", "C6:F6"].map(utils.decode_range)
  utils.book_append_sheet(workbook, readMe, "Read me")
  utils.book_append_sheet(workbook, utils.aoa_to_sheet([
    ["GSTIN of supplier", "Invoice Details", "", "Taxable Value (₹)", "Tax Amount", "", ""],
    [null, "Invoice number", "Invoice Date", null, "Integrated Tax(₹)", "Central Tax(₹)", "State/UT Tax(₹)"],
    [supplier, "Example/001", "05-10-2026", 100, 0, 9, 9],
  ]), "B2B")
  const parsed = parseStatementWorkbook(new Uint8Array(write(workbook, { type: "array", bookType: "xlsx" })))
  expect(parsed).toMatchObject({ gstin: recipient, month: "2026-10" })
  expect(parsed.invoices).toHaveLength(1)
  expect(importMonth("January", "2026-27")).toBe("2027-01")
  expect(() => importMonth("October", "2026-28")).toThrow("statement period is invalid")
})

test("matches late invoices and reports differences, duplicate identities and missing bills", () => {
  const amounts = { taxablePaise: 10000, cgstPaise: 900, sgstPaise: 900, igstPaise: 0, cessPaise: 0 }
  const invoice = { gstin: supplier, supplier: "Fixture supplier", date: "2026-09-02", reference: "inv / 001", itc: "N", reverseCharge: false, ...amounts }
  const book: PurchaseForMatch = { ...invoice, id: "main", reference: "INV/001", taxablePaise: 10001 }
  const purchases = [
    book, { ...book, id: "books-only", reference: "INV/002" }, { ...book, id: "old", reference: "INV/003", date: "2026-08-03" },
    { ...book, id: "older-other", reference: "INV/100", date: "2026-08-03" },
    { ...book, id: "dup", reference: "INV/004" }, { ...book, id: "no-gstin", gstin: null, reference: "NON-GST" },
  ]
  const statement = { gstin: recipient, month: "2026-09", skipped: [], invoices: [
    invoice, { ...invoice, reference: "INV/003", date: "2026-08-03" }, { ...invoice, reference: "INV-002" },
    { ...invoice, reference: "INV/004" }, { ...invoice, reference: " INV / 004 " },
  ] }
  const exact = matchPurchases(statement, purchases, "2026-09", 0)
  expect(exact.totals.mismatch.count).toBe(2)
  expect(exact.totals.books_only.count).toBe(1)
  expect(exact.totals.statement_only.count).toBe(1)
  expect(exact.totals.review.count).toBe(3)
  expect(exact.excludedBills).toBe(1)
  const matched = matchPurchases(statement, purchases, "2026-09", 1)
  expect(matched.totals.matched).toMatchObject({ count: 2, statementTaxable: 20000, booksTaxable: 20002 })
  expect(matched.rows.find((row) => row.purchase?.id === "old")).toMatchObject({ status: "matched" })
  expect(matched.rows.find((row) => row.purchase?.id === "main")?.statement?.itc).toBe("N")
  const report = reconciliationReport(matched, statement, { companyName: "Example", gstin: recipient }, "2026-09", 1, "example.json")
  expect(report.rows).toHaveLength(7)
  expect(report.rows[0]).toContain("2026-09-02")
})

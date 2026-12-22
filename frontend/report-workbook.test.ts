import { expect, test } from "vitest"
import { read, write } from "xlsx"
import type { ExportReport } from "./report-export"
import { reorderWorksheet } from "./report-data"
import { reportWorkbook } from "./report-workbook"

test("exports report details and keeps text and paise intact after Excel serialization", () => {
  const report: ExportReport = {
    id: "sales-register", title: "Sales register", companyName: "Example trading",
    details: { From: "2026-09-01", Through: "2026-09-30" },
    columns: [["reference", "Reference"], ["party", "Party"], ["netPaise", "Net amount (INR)", "paise"], ["quantityMilli", "Quantity", "milli"]],
    rows: [["000001", "=Example customer", -12345, 2775], ["000002", "Customer", 9007199254740991, 1]],
  }
  const serialized = write(reportWorkbook(report), { type: "buffer", bookType: "xlsx" })
  const workbook = read(serialized, { type: "buffer", cellNF: true })
  const sheet = workbook.Sheets.Report
  expect(sheet.A2).toMatchObject({ t: "s", v: "000001" })
  expect(sheet.B2).toMatchObject({ t: "s", v: "=Example customer" })
  expect(sheet.B2.f).toBeUndefined()
  expect(sheet.C2).toMatchObject({ t: "n", v: -123.45, z: "#,##0.00" })
  expect(sheet.C3).toMatchObject({ t: "s", v: "90071992547409.91" })
  expect(sheet.D2).toMatchObject({ t: "n", v: 2.775, z: "#,##0.000" })
  expect(workbook.Sheets.Summary.B2.v).toBe("Example trading")
  expect(workbook.Sheets.Summary.B3.v).toBe("2026-09-01")
})

test("reorder worksheet exports numeric shortfalls for products at or below minimum", () => {
  const product = { id:"item", name:"Stock item", pricePaise:0, gstBps:0, quantityMilli:1250,
    stockValuePaise:0, hsn:null, uqc:"NOS", minimumStockMilli:2000 }
  const report = reorderWorksheet([product, { ...product, name:"At minimum", quantityMilli:2000 },
    { ...product, name:"Above minimum", quantityMilli:3000 }, { ...product, name:"No minimum", minimumStockMilli:null }],
    "2026-04-03", { companyName:"Example" })
  const sheet = reportWorkbook(report).Sheets.Report
  expect(sheet.G2).toMatchObject({ t:"n", v:0.75 })
  expect(sheet.G3).toMatchObject({ t:"n", v:0 })
  expect(sheet.A4).toBeUndefined()
})

import { expect, test } from "vitest"
import { compareGstr1Preview } from "./compare-gstr1-preview.mjs"

const amounts = (txval = 250.25, camt = 22.52) => ({ txval, camt, samt: camt, iamt: 0, csamt: 0 })
const hsn = (code, num, qty, taxes = amounts()) => ({
  num, hsn_sc: code, uqc: "NOS", rt: 18, qty, desc: `Example item ${num}`, ...taxes,
})
const invoice = (inum, txval, tax) => ({
  inum, idt: "10-09-2026", val: txval + 2 * tax, pos: "27", inv_typ: "R", rchrg: "N",
  itms: [{ num: 1, itm_det: { rt: 18, ...amounts(txval, tax) } }],
})

// Mirrors the section and row counts of the accepted example using made-up identifiers and values.
function septemberExample() {
  return {
    gstin: "27ZZZZZ0000Z1ZZ", fp: "092026", version: "GST3.2.2", hash: "hash",
    b2b: [
      { ctin: "27YYYYY0000Y1ZY", inv: [invoice("DEMO/000001", 1001, 90.09)] },
      { ctin: "27XXXXX0000X1ZX", inv: [invoice("DEMO/000002", 250.25, 22.52)] },
    ],
    b2cs: [{ pos: "27", typ: "OE", sply_ty: "INTRA", rt: 18, ...amounts() }],
    hsn: {
      hsn_b2b: [hsn("0101", 1, 2), hsn("0102", 2, 1), hsn("0103", 3, 1, amounts(500.50, 45.05)), hsn("0104", 4, 1)],
      hsn_b2c: [hsn("0101", 1, 1)],
    },
    doc_issue: { doc_det: [{ doc_num: 1, docs: [{ num: 1, from: "DEMO/000001", to: "DEMO/000003", totnum: 3, cancel: 0, net_issue: 3 }] }] },
  }
}

test("compares the September sections by business key and ignores array order and row numbers", () => {
  const reference = septemberExample()
  const preview = structuredClone(reference)
  preview.b2b.reverse()
  preview.hsn.hsn_b2b.reverse().forEach((row, index) => { row.num = index + 1 })
  preview.hsn.hsn_b2c[0].desc = ""
  const result = compareGstr1Preview(reference, preview)
  expect(result.matches).toBe(true)
  expect(Object.values(result.coverage).map((section) => section.referenceRows)).toEqual([2, 2, 1, 1, 4, 1])
  expect(result.notes).toEqual(["1 reference HSN descriptions differ or are missing in the preview."])
})

test("reports exact paise, quantities and invoice ranges, and spots missing rows", () => {
  const reference = septemberExample()
  const preview = structuredClone(reference)
  preview.b2b[0].inv[0].itms[0].itm_det.camt = 90.08
  preview.b2cs = []
  preview.hsn.hsn_b2c[0].qty = 0.999
  preview.doc_issue.doc_det[0].docs[0].net_issue = 2
  const result = compareGstr1Preview(reference, preview)
  expect(result.matches).toBe(false)
  expect(result.differences).toEqual([
    { section: "b2b.rate", key: ["27YYYYY0000Y1ZY", "DEMO/000001", "18.00"], field: "camt", reference: "90.09", preview: "90.08" },
    { section: "b2cs", key: ["27", "INTRA", "OE", "18.00"], issue: "missing_in_preview" },
    { section: "doc_issue", key: ["1", "DEMO/000001", "DEMO/000003"], field: "net_issue", reference: "3", preview: "2" },
    { section: "hsn_b2c", key: ["0101", "NOS", "18.00"], field: "qty", reference: "1.000", preview: "0.999" },
  ])
})

test("reads Portal download metadata and keeps Table 13 in doc_det", () => {
  const preview = septemberExample()
  const download = structuredClone(preview)
  Object.assign(download, { filing_typ: "M", fil_dt: "15-12-2026", gt: 0, cur_gt: 0 })
  delete download.version
  delete download.hash
  for (const section of [download.hsn, download.doc_issue]) {
    Object.assign(section, { flag: "N", chksum: "example" })
  }
  delete download.b2b[0].inv[0].itms[0].itm_det.iamt
  delete download.hsn.hsn_b2b[0].csamt
  expect(compareGstr1Preview(download, preview)).toMatchObject({
    matches: true,
    coverage: { doc_issue: { referenceRows: 1, previewRows: 1 } },
  })

  download.doc_issue.doc_det_new = download.doc_issue.doc_det
  delete download.doc_issue.doc_det
  expect(compareGstr1Preview(download, preview).differences).toContainEqual(
    { section: "doc_issue.doc_det_new", side: "reference", issue: "outside_comparison_scope" },
  )
})

test("combines equivalent rate rows and rejects data outside the compared scope", () => {
  const reference = septemberExample()
  const preview = structuredClone(reference)
  const row = preview.b2cs[0]
  preview.b2cs = [{ ...row, ...amounts(100, 9) }, { ...row, ...amounts(150.25, 13.52) }]
  expect(compareGstr1Preview(reference, preview).matches).toBe(true)
  preview.b2cla = [{}]
  expect(compareGstr1Preview(reference, preview).differences).toEqual([
    { section: "b2cla", side: "preview", issue: "outside_comparison_scope" },
  ])
})

test("compares Table 5 invoices by place of supply, invoice and tax rate", () => {
  const reference = septemberExample()
  reference.b2cl = [{ pos: "29", inv: [{ inum: "LARGE/000001", idt: "14-09-2026", val: 118000,
    itms: [{ num: 1, itm_det: { rt: 18, txval: 100000, iamt: 18000 } }] }] }]
  const preview = structuredClone(reference)
  preview.b2cl[0].inv[0].itms[0].itm_det.csamt = 0
  expect(compareGstr1Preview(reference, preview).matches).toBe(true)
  preview.b2cl[0].inv[0].itms[0].itm_det.iamt = 17999.99
  expect(compareGstr1Preview(reference, preview).differences).toEqual([
    { section: "b2cl.rate", key: ["29", "LARGE/000001", "18.00"], field: "iamt", reference: "18000.00", preview: "17999.99" },
  ])
})

test("compares credit notes by document and tax rate", () => {
  const reference = septemberExample()
  const note = { ntty: "C", nt_dt: "02-09-2026", val: 118,
    itms: [{ num: 1, itm_det: { ...amounts(100, 9), rt: 18 } }] }
  reference.cdnr = [{ ctin: reference.b2b[0].ctin,
    nt: [{ ...note, nt_num: "CN/01", pos: "27", inv_typ: "R", rchrg: "N" }] }]
  reference.cdnur = [{ ...note, nt_num: "CN/02", pos: "29", typ: "B2CL",
    itms: [{ num: 1, itm_det: { txval: 100, iamt: 18, rt: 18 } }] }]
  const preview = structuredClone(reference)
  expect(compareGstr1Preview(reference, preview).matches).toBe(true)
  preview.cdnr[0].nt[0].itms[0].itm_det.txval = 99.99
  preview.cdnur[0].pos = "30"
  expect(compareGstr1Preview(reference, preview).differences).toEqual([
    expect.objectContaining({ section: "cdnr.rate", field: "txval" }),
    expect.objectContaining({ section: "cdnur.note", field: "pos" }),
  ])
})

test("compares combined historical Table 12 rows", () => {
  const reference = septemberExample()
  reference.fp = "042025"
  reference.hsn = { data: reference.hsn.hsn_b2b }
  const preview = structuredClone(reference)
  expect(compareGstr1Preview(reference, preview).matches).toBe(true)
  preview.hsn.data[0].qty = 0.125
  expect(compareGstr1Preview(reference, preview).differences).toEqual([
    expect.objectContaining({ section: "hsn.data", field: "qty", preview: "0.125" }),
  ])
})

test("compares Table 8 totals by supply category", () => {
  const reference = septemberExample()
  reference.nil = { inv: [
    { sply_ty: "INTRAB2B", nil_amt: 125, expt_amt: 0, ngsup_amt: 0 },
    { sply_ty: "INTRB2C", nil_amt: 0, expt_amt: 40, ngsup_amt: 60 },
  ] }
  const preview = structuredClone(reference)
  preview.nil.inv.reverse()
  expect(compareGstr1Preview(reference, preview).matches).toBe(true)
  preview.nil.inv[0].ngsup_amt = 59.99
  expect(compareGstr1Preview(reference, preview).differences).toEqual([
    { section: "nil", key: ["INTRB2C"], field: "ngsup_amt", reference: "60.00", preview: "59.99" },
  ])
})

test("rejects mismatched periods, suppliers and broken numeric fields", () => {
  const reference = septemberExample()
  const preview = septemberExample()
  expect(() => compareGstr1Preview(reference, { ...preview, fp: "102026" })).toThrow("different filing periods")
  expect(() => compareGstr1Preview(reference, { ...preview, gstin: "29ZZZZZ0000Z1ZZ" })).toThrow("different supplier GSTINs")
  preview.b2cs[0].txval = 1.001
  expect(() => compareGstr1Preview(reference, preview)).toThrow("b2cs.txval")
})

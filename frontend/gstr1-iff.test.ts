import { expect, test } from "vitest"
import { strToU8, zipSync } from "fflate"
import { readIffFile, readIffStatement, reconcileIff, type IffDocument } from "./gstr1-iff"

const gstin = "27AAPFU0939F1ZV"
const buyer = "27AAPFU0939F2ZU"
const taxable = { rt: 18, txval: 100, camt: 9, samt: 9 }
const filed = (details = taxable) => JSON.stringify({
  gstin, fp: "072026",
  b2b: [{ ctin: buyer, inv: [{ inum: "INV/01", idt: "01-07-2026", val: 118, pos: "27",
    inv_typ: "R", rchrg: "N", itms: [{ num: 1, itm_det: details }] }] }],
  cdnr: [{ ctin: buyer, nt: [{ nt_num: "CN/01", nt_dt: "03-07-2026", ntty: "C", val: 59, pos: "27",
    itms: [{ num: 1, itm_det: { rt: 18, txval: 50, camt: 4.5, samt: 4.5 } }] }] }],
})
const book: IffDocument = {
  kind: "invoice", number: "INV/01", date: "2026-07-01", valuePaise: 11800,
  buyerGstin: buyer, placeOfSupply: "27", complete: true,
  rates: [{ rateBps: 1800, taxablePaise: 10000, cgstPaise: 900, sgstPaise: 900, igstPaise: 0, cessPaise: 0 }],
}

test("matches IFF by document and tax rate and distinguishes incomplete quarter coverage", () => {
  const statement = readIffStatement(filed(), gstin, "2026-07")
  const early = { ...book, number: "INV/02", date: "2026-08-03" }
  const late = { ...book, number: "INV/03", date: "2026-09-10" }
  const credit: IffDocument = { ...book, kind: "credit", number: "CN/01", date: "2026-07-03", valuePaise: 5900,
    rates: [{ ...book.rates[0], taxablePaise: 5000, cgstPaise: 450, sgstPaise: 450 }] }
  expect(reconcileIff([book, credit, early, late], [statement], false, "2026-09").map(row => row.status))
    .toEqual(["matched", "matched", "coverageIncomplete", "remaining"])
  expect(reconcileIff([book, credit, early, late], [statement], true, "2026-09").map(row => row.status))
    .toEqual(["matched", "matched", "remaining", "remaining"])
})

test("surfaces tax differences, duplicate numbers, and records missing in the books", () => {
  const statement = readIffStatement(filed({ ...taxable, camt: 8.99 }), gstin, "2026-07")
  expect(reconcileIff([book], [statement], true, "2026-09")).toMatchObject([
    { status: "difference", details: "CGST at 18%" }, { status: "onlyInIff", filed: { number: "CN/01" } },
  ])
  expect(reconcileIff([book, book], [statement], true, "2026-09").slice(0, 3).map(row => row.status))
    .toEqual(["duplicate", "duplicate", "duplicate"])
  expect(() => readIffStatement(filed(), gstin, "2026-08")).toThrow("selected IFF month")
  expect(() => readIffStatement(filed(), buyer, "2026-07")).toThrow("different GSTIN")
})

test("reads a Portal ZIP and rejects ambiguous archives", async () => {
  const json = strToU8(filed())
  const file = (entries: Record<string, Uint8Array>) => new File([new Uint8Array(zipSync(entries))], "iff.zip")
  await expect(readIffFile(file({ "iff.json": json }), gstin, "2026-07"))
    .resolves.toMatchObject({ month: "2026-07", documents: [{ number: "INV/01" }, { number: "CN/01" }] })
  await expect(readIffFile(file({ "iff.json": json, "other.json": json }), gstin, "2026-07"))
    .rejects.toThrow("one IFF JSON")
})

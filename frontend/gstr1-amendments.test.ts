import { describe, expect, it } from "vitest"
import { exportAmendments, readFiledReturn, reviewAmendment } from "./gstr1-amendments"

const gstin = "27AAPFU0939F1ZV"
const taxable = { rt: 18, txval: 100, iamt: 0, camt: 9, samt: 9, csamt: 0 }
const integrated = { ...taxable, iamt: 18, camt: 0, samt: 0 }
const invoice = { inum: "INV/01", idt: "01-09-2026", val: 118, pos: "27", inv_typ: "R", rchrg: "N",
  itms: [{ num: 1, itm_det: taxable }] }
const note = { nt_num: "CN/01", nt_dt: "06-09-2026", ntty: "C", val: 118, pos: "27", inv_typ: "R", rchrg: "N",
  itms: [{ num: 1, itm_det: taxable }] }
const filed = JSON.stringify({ gstin, fp: "092026",
  b2b: [{ ctin: "27AAPFU0939F2ZU", inv: [invoice] }],
  cdnr: [{ ctin: "27AAPFU0939F2ZU", nt: [note] }],
  b2cl: [{ pos: "29", inv: [{ ...invoice, inum: "INV/02", itms: [{ num: 1, itm_det: integrated }] }] }],
  cdnur: [{ ...note, nt_num: "CN/02", pos: "29", typ: "B2CL", itms: [{ num: 1, itm_det: integrated }] }],
  b2cs: [{ ...taxable, pos: "27", sply_ty: "INTRA", typ: "OE" }],
})

describe("GSTR-1 amendment preview", () => {
  it("preserves original identities and exports full replacements with signed Table 12 differences", () => {
    const source = readFiledReturn(filed, gstin, "2026-10")
    const [business, large, registeredNote, consumerNote, small] = source.records
    const change = { ...taxable, txval: 20, camt: 1.8, samt: 1.8 }
    const hsn = (sign: number) => JSON.stringify([{ ...change, hsn_sc: "0101", uqc: "NOS", qty: 0,
      txval: 20 * sign, camt: 1.8 * sign, samt: 1.8 * sign }])
    const items = [{ ...taxable, txval: 120, camt: 10.8, samt: 10.8 }]
    const amendments = [
      reviewAmendment(business, source.fp, JSON.stringify({ ...invoice, inum: "INV/01A", val: 141.60, items }), hsn(1)),
      reviewAmendment(large, source.fp, JSON.stringify({ ...large.prior, inum: "INV/02A", items: large.items }), "[]"),
      reviewAmendment(registeredNote, source.fp, JSON.stringify({ ...note, val: 141.60, items }), hsn(-1)),
      reviewAmendment(consumerNote, source.fp, JSON.stringify({ ...consumerNote.prior, nt_num: "CN/02A", items: consumerNote.items }), "[]"),
      reviewAmendment(small, source.fp, JSON.stringify({ items }), hsn(1)),
    ]
    const current = JSON.stringify({ gstin, fp: "102026", b2b: [{ inv: [invoice] }], hsn: {
      hsn_b2c: [{ ...taxable, hsn_sc: "0101", uqc: "NOS", qty: 1, num: 1 }],
    } })
    const result = JSON.parse(exportAmendments(current, amendments, gstin, "2026-10"))
    expect(result.b2ba[0].inv[0]).toMatchObject({ oinum: "INV/01", oidt: "01-09-2026", inum: "INV/01A", val: 141.60 })
    expect(result.b2cla[0].inv[0].itms[0].itm_det).toEqual({ rt: 18, txval: 100, iamt: 18, csamt: 0 })
    expect(result.cdnra[0].nt[0]).toMatchObject({ ont_num: "CN/01", ont_dt: "06-09-2026", val: 141.60 })
    expect(result.cdnura[0]).toMatchObject({ ont_num: "CN/02", nt_num: "CN/02A", typ: "B2CL" })
    expect(result.b2csa[0]).toMatchObject({ omon: "092026", itms: [{ txval: 120 }] })
    expect(result.hsn.hsn_b2b[0]).toMatchObject({ txval: 0, camt: 0 })
    expect(result.hsn.hsn_b2c[0]).toMatchObject({ txval: 120, camt: 10.8, qty: 1 })
    expect(result.b2b[0].inv[0].inum).toBe("INV/01")
    expect(business.prior.inum).toBe("INV/01")
  })

  it("rejects nonmatching periods or companies and unreconciled amounts", () => {
    expect(() => readFiledReturn(filed, "29AAPFU0939F1ZV", "2026-10")).toThrow("active GSTIN")
    expect(() => readFiledReturn(filed, gstin, "2026-09")).toThrow("before")
    const source = readFiledReturn(filed, gstin, "2026-10")
    expect(() => reviewAmendment(source.records[0], source.fp, JSON.stringify({
      ...invoice, val: 119, items: [{ ...taxable, txval: 101 }],
    }), "[]")).toThrow("signed difference")
  })
})

import { expect, test } from "vitest"
import { einvoiceSchemaIssues } from "./einvoice-schema"

test("validates the INV-01 draft structure and rejects signed fields and missing addresses", () => {
  const party = { Gstin: "27AAPFU0939F1ZV", LglNm: "Example seller", Addr1: "Seller Street", Loc: "Pune", Pin: 411001, Stcd: "27" }
  const buyer = { ...party, Gstin: "27AAPFU0939F2ZU", LglNm: "Example buyer", Loc: "Mumbai", Pin: 400001, Pos: "27" }
  const draft = {
    Version: "1.1", TranDtls: { TaxSch: "GST", SupTyp: "B2B", RegRev: "N", IgstOnIntra: "N" },
    DocDtls: { Typ: "INV", No: "SALE/000001", Dt: "01/09/2026" },
    SellerDtls: party, BuyerDtls: buyer,
    ItemList: [{ SlNo: "1", PrdDesc: "Example goods", IsServc: "N", HsnCd: "01012100", Qty: 1.333,
      Unit: "NOS", UnitPrice: 40, TotAmt: 53.32, Discount: 0.31, AssAmt: 53.01, GstRt: 18, IgstAmt: 0,
      CgstAmt: 4.77, SgstAmt: 4.77, TotItemVal: 62.55 }],
    ValDtls: { AssVal: 53.01, IgstVal: 0, CgstVal: 4.77, SgstVal: 4.77, TotInvVal: 62.55 },
  }
  expect(einvoiceSchemaIssues(JSON.stringify([draft]))).toEqual([])
  expect(einvoiceSchemaIssues(JSON.stringify([{ ...draft, Irn: "fabricated" }]))).toHaveLength(1)
  expect(einvoiceSchemaIssues(JSON.stringify([{ ...draft, BuyerDtls: { ...buyer, Pin: undefined } }]))[0]).toContain("BuyerDtls.Pin")
  expect(einvoiceSchemaIssues(JSON.stringify(draft))).toHaveLength(1)
})

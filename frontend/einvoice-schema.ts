import { z } from "zod"

// Local subset of INV-01 v1.1 emitted by LedgerLit, based on the notified schema
// and the IRIS Generate IRN example. The signed-in bulk upload sample is separate.
const gstin = z.string().regex(/^\d{2}[A-Z]{5}\d{4}[A-Z][A-Z0-9]Z[A-Z0-9]$/)
const state = z.string().regex(/^\d{2}$/)
const text = (length: number) => z.string().min(1).max(length)
const money = z.number().min(0).max(999_999_999_999.99)
const party = z.object({
  Gstin: gstin, LglNm: text(100), Addr1: text(100), Addr2: text(100).optional(),
  Loc: text(50), Pin: z.number().int().min(100_000).max(999_999), Stcd: state,
}).strict()

const invoice = z.object({
  Version: z.literal("1.1"),
  TranDtls: z.object({ TaxSch: z.literal("GST"), SupTyp: z.literal("B2B"), RegRev: z.literal("N"), IgstOnIntra: z.literal("N") }).strict(),
  DocDtls: z.object({
    Typ: z.literal("INV"), No: z.string().regex(/^[A-Z1-9][A-Z0-9/-]{0,15}$/), Dt: z.string().regex(/^\d{2}\/\d{2}\/\d{4}$/),
  }).strict(),
  SellerDtls: party,
  BuyerDtls: party.extend({ Pos: state }),
  ItemList: z.array(z.object({
    SlNo: z.string().regex(/^[1-9]\d{0,2}$/), PrdDesc: text(300), IsServc: z.literal("N"),
    HsnCd: z.string().regex(/^(?:\d{4}|\d{6}|\d{8})$/), Qty: z.number().positive().max(9_999_999_999.999),
    Unit: z.string().regex(/^[A-Z]{3}$/), UnitPrice: money, TotAmt: money, Discount: money, AssAmt: money,
    GstRt: z.number().gt(0).max(100), IgstAmt: money, CgstAmt: money, SgstAmt: money, TotItemVal: money,
  }).strict()).min(1).max(500),
  ValDtls: z.object({ AssVal: money, IgstVal: money, CgstVal: money, SgstVal: money, TotInvVal: money }).strict(),
}).strict()

export function einvoiceSchemaIssues(json: string): string[] {
  const result = z.array(invoice).length(1).safeParse(JSON.parse(json))
  return result.success ? [] : result.error.issues.map((issue) =>
    `Draft field ${issue.path.join(".") || "invoice file"} · ${issue.message}`)
}

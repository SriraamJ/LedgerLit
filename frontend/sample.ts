import type { Account, AuditEvent, FilingReview, Outstanding, Period, RegisterRow, Workspace } from "./data"

export const sampleMonth = "2026-10"
export const sampleAccount: Account = { userId: "sample-owner", companyId: "sample", displayName: "Arjun Patel", role: "owner" }
export const sampleWorkspace: Workspace = {
  name: "Aster Trading Co.", stateCode: "27", gstin: null, taxpayerType: "regular",
  parties: [
    ["c1", "Kaveri Retail", "customer"], ["c2", "Meridian Stores", "customer"],
    ["c3", "Saffron Home", "customer"], ["c4", "Jade Mercantile", "customer"],
    ["s1", "Western Packaging", "supplier"], ["s2", "Konkan Metals", "supplier"], ["s3", "Aarav Distributors", "supplier"],
  ].map(([id, name, kind]) => ({ id, name, kind: kind as Workspace["parties"][number]["kind"], stateCode: "27", gstin: null })),
  products: [
    ["p1", "Kraft shipping carton", 18_500, 1800, 382_000, 4_492_900, "4819", "BOX"],
    ["p2", "Steel storage tin", 42_000, 1800, 146_000, 4_180_000, "7310", "NOS"],
    ["p3", "Cotton tote bag", 24_800, 1200, 96_000, 1_612_800, null, "PCS"],
    ["p4", "Glass storage jar", 32_500, 1800, 228_000, 4_651_200, "7010", "PCS"],
    ["p5", "Packing tape roll", 7_500, 1800, 641_000, 2_980_650, "3919", "ROL"],
  ].map(([id, name, pricePaise, gstBps, quantityMilli, stockValuePaise, hsn, uqc], index) => ({
    id: String(id), name: String(name), pricePaise: Number(pricePaise), gstBps: Number(gstBps),
    barcode: `00000000000${index + 1}`,
    quantityMilli: Number(quantityMilli), stockValuePaise: Number(stockValuePaise), hsn: hsn ? String(hsn) : null, uqc: String(uqc),
  })),
  series: [{ id: "sample-series", prefix: "INV", startsOn: "2026-04-01", endsBefore: "2027-04-01" }],
}

const activity: RegisterRow[] = [
  { id: "sample-sale-1", kind: "sale", reference: "INV/000142", date: "2026-10-30", party: "Kaveri Retail", totalPaise: 4_956_000 },
  { id: "sample-purchase-1", kind: "purchase", reference: "WP/2691", date: "2026-10-29", party: "Western Packaging", totalPaise: 2_738_000 },
  { id: "sample-payment-1", kind: "payment", reference: "NEFT/10418", date: "2026-10-29", party: "Meridian Stores", totalPaise: 3_150_000 },
  { id: "sample-sale-2", kind: "sale", reference: "INV/000141", date: "2026-10-28", party: "Saffron Home", totalPaise: 1_864_400 },
  { id: "sample-credit-1", kind: "credit", reference: "CN/000018", date: "2026-10-27", party: "Kaveri Retail", totalPaise: 283_200 },
  { id: "sample-purchase-2", kind: "purchase", reference: "KM/1834", date: "2026-10-26", party: "Konkan Metals", totalPaise: 5_593_200 },
  { id: "sample-sale-3", kind: "sale", reference: "INV/000140", date: "2026-10-23", party: "Jade Mercantile", totalPaise: 7_316_000 },
]

export function samplePeriod(month: string): Period {
  if (month !== sampleMonth && month !== "2026-09") {
    return { salesPaise: 0, purchasesPaise: 0, receivablePaise: 0, payablePaise: 0, documents: 0, rows: [], trend: [] }
  }
  const october = month === sampleMonth
  const sales = october ? [78_000, 121_200, 98_500, 184_300, 146_600, 213_960] : [65_000, 100_500, 91_400, 150_000, 143_800, 192_300]
  const purchases = october ? [54_000, 87_800, 77_600, 104_100, 89_900, 102_880] : [50_000, 70_800, 61_000, 87_600, 78_240, 111_360]
  return {
    salesPaise: sales.reduce((sum, value) => sum + value, 0) * 100,
    purchasesPaise: purchases.reduce((sum, value) => sum + value, 0) * 100,
    receivablePaise: october ? 21_475_000 : 20_082_000,
    payablePaise: october ? 10_842_000 : 11_206_000,
    documents: october ? 48 : 41,
    rows: october ? activity : activity.slice(0, 4).map((row, index) => ({ ...row, id: row.id + "-sep", reference: row.reference.replace(/\d+$/, String(125 - index).padStart(6, "0")), date: `${month}-${27 - index}` })),
    trend: ["01", "06", "12", "18", "24", "30"].map((day, index) => ({ date: `${month}-${day}`, salesPaise: sales[index] * 100, purchasesPaise: purchases[index] * 100 })),
  }
}

export const sampleOutstanding: Outstanding[] = [
  { documentId: "sample-sale-1", partyId: "c1", partyName: "Kaveri Retail", documentDate: "2026-10-30", documentReference: "INV/000142", outstandingPaise: 4_956_000, paidPaise: 0, creditedPaise: 0, totalPaise: 4_956_000 },
  { documentId: "sample-sale-2", partyId: "c3", partyName: "Saffron Home", documentDate: "2026-10-28", documentReference: "INV/000141", outstandingPaise: 864_400, paidPaise: 1_000_000, creditedPaise: 0, totalPaise: 1_864_400 },
  { documentId: "sample-sale-3", partyId: "c4", partyName: "Jade Mercantile", documentDate: "2026-10-23", documentReference: "INV/000140", outstandingPaise: 7_316_000, paidPaise: 0, creditedPaise: 0, totalPaise: 7_316_000 },
]
export function sampleReview(month: string): FilingReview {
  const books = { netPaise: samplePeriod(month).salesPaise, cgstPaise: 4_193_000, sgstPaise: 4_193_000, utgstPaise: 0, igstPaise: 3_622_000 }
  return {
    month: month + "-01", documentsReviewed: samplePeriod(month).documents, splitB2bB2c: true, portalExportAvailable: false,
    books, journal: books, difference: { netPaise: 0, cgstPaise: 0, sgstPaise: 0, utgstPaise: 0, igstPaise: 0 },
    issues: [
      { code: "missing_hsn_sac", documentId: "sample-sale-2", documentNumber: "INV/000141", linePosition: 1, message: "Add an HSN/SAC classification." },
      { code: "unverified_gstn_schema", documentId: null, documentNumber: null, linePosition: null, message: "GSTN upload JSON requires an official schema verified for this filing period." },
    ],
  }
}

const documentTypes = { sale: "sales_invoice", purchase: "purchase_bill", credit: "sales_credit_note", payment: "payment" }
export const sampleAudit: AuditEvent[] = activity.slice(0, 4).map((item) => ({
  id: item.id, actorUserId: "sample-owner", action: "create", entityType: documentTypes[item.kind], entityId: item.id,
  createdAt: item.date + "T10:00:00Z", reason: null, oldValuesJson: null, newValuesJson: JSON.stringify(item),
}))

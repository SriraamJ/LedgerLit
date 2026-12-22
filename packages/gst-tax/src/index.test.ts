import { describe, expect, it } from "vitest"
import { calculateInvoiceTax, type InvoiceTaxInput } from "./index.js"

const goods = { quantityMilli: 2_500, unitPricePaise: 4_000, gstRateBps: 1_800,
  treatment: "taxable" } as const

const intraState: InvoiceTaxInput = {
  taxpayer: "regular",
  supplierStateCode: "33",
  placeOfSupply: { kind: "domestic", stateCode: "33", localTax: "sgst" },
  lines: [goods],
}

describe("invoice GST", () => {
  it("splits local tax and calculates cess on the discounted value", () => {
    expect(calculateInvoiceTax({
      ...intraState,
      lines: [{ ...goods, discountPaise: 1_000, cessRateBps: 100 }],
    }).totals).toEqual({
      netValuePaise: 9_000, cgstPaise: 810, sgstPaise: 810, utgstPaise: 0,
      igstPaise: 0, cessPaise: 90, supplierTaxPaise: 1_710,
      recipientReverseChargePaise: 0, amountDuePaise: 10_710,
    })
  })

  it("charges IGST on a Tamil Nadu supply installed in Karnataka", () => {
    const result = calculateInvoiceTax({
      ...intraState,
      placeOfSupply: { kind: "domestic", stateCode: "29", localTax: "sgst" },
    })
    expect(result.jurisdiction).toBe("interstate")
    expect(result.totals).toMatchObject({ igstPaise: 1_800, cgstPaise: 0, sgstPaise: 0 })
  })

  it("charges CGST and UTGST within Chandigarh", () => {
    const result = calculateInvoiceTax({
      ...intraState, supplierStateCode: "04",
      placeOfSupply: { kind: "domestic", stateCode: "04", localTax: "utgst" },
    })
    expect(result.totals).toMatchObject({ cgstPaise: 900, utgstPaise: 900, sgstPaise: 0 })
  })

  it("keeps reverse-charge liability outside the supplier's amount due", () => {
    const result = calculateInvoiceTax({ ...intraState,
      lines: [goods, { ...goods, reverseCharge: true }],
    })
    expect(result.totals).toMatchObject({ netValuePaise: 20_000, cgstPaise: 1_800,
      supplierTaxPaise: 1_800, recipientReverseChargePaise: 1_800, amountDuePaise: 21_800 })
  })

  it.each(["composition", "unregistered"] as const)("charges no GST for %s", (taxpayer) => {
    expect(calculateInvoiceTax({
      ...intraState, taxpayer, lines: [{ ...goods, cessRateBps: 100 }],
    }).totals).toMatchObject({ cgstPaise: 0, sgstPaise: 0, cessPaise: 0, amountDuePaise: 10_000 })
  })

  it.each(["nil-rated", "exempt", "non-gst"] as const)("retains %s classification", (treatment) => {
    const result = calculateInvoiceTax({ ...intraState, lines: [{ ...goods, treatment }] })
    expect(result.lines[0]).toMatchObject({ treatment, supplierTaxPaise: 0, amountDuePaise: 10_000 })
  })

  it.each([
    ["with-payment", 1_800],
    ["without-payment", 0],
  ] as const)("calculates exports %s of IGST", (igstPayment, igstPaise) => {
    const result = calculateInvoiceTax({
      ...intraState, placeOfSupply: { kind: "export", igstPayment },
    })
    expect(result.lines[0]).toMatchObject({ treatment: "zero-rated", igstPaise,
      cgstPaise: 0, sgstPaise: 0, amountDuePaise: 10_000 + igstPaise })
  })

  it("treats a qualifying SEZ supply in the same state as interstate", () => {
    const result = calculateInvoiceTax({ ...intraState,
      placeOfSupply: { kind: "sez", igstPayment: "without-payment" },
      lines: [{ ...goods, treatment: "zero-rated" }],
    })
    expect(result.jurisdiction).toBe("interstate")
    expect(result.lines[0]).toMatchObject({ treatment: "zero-rated", supplierTaxPaise: 0 })
  })

  it("rounds each component half up at a half paise and sums the rounded lines", () => {
    const item = { ...goods, quantityMilli: 500, unitPricePaise: 99, gstRateBps: 1_800 }
    const result = calculateInvoiceTax({ ...intraState, lines: [item, item] })
    expect(result.totals).toMatchObject({ netValuePaise: 100, cgstPaise: 10,
      sgstPaise: 10, amountDuePaise: 120 })
  })

  it("rejects invalid quantities and discounts", () => {
    expect(() => calculateInvoiceTax({ ...intraState,
      lines: [{ ...goods, quantityMilli: 1.5 }],
    })).toThrow()
    expect(() => calculateInvoiceTax({ ...intraState,
      lines: [{ ...goods, discountPaise: 10_001 }],
    })).toThrow("discount exceeds")
  })

  it("rejects overflow in invoice totals even when individual lines fit", () => {
    const item = { ...goods, quantityMilli: 1_000, unitPricePaise: Number.MAX_SAFE_INTEGER,
      treatment: "exempt" as const }
    expect(() => calculateInvoiceTax({ ...intraState, lines: [item, item] })).toThrow("integer range")
  })

  it("rejects a zero-rated classification on a domestic invoice", () => {
    expect(() => calculateInvoiceTax({ ...intraState,
      lines: [{ ...goods, treatment: "zero-rated" }],
    })).toThrow("export or qualifying SEZ")
  })
})

import { z } from "zod"

const nonnegativeInteger = z.number().int().nonnegative()
const stateCode = z.string().regex(/^[0-9]{2}$/)
const domesticPlace = z.strictObject({
  kind: z.literal("domestic"),
  stateCode,
  localTax: z.enum(["sgst", "utgst"]),
})

const invoiceInput = z.strictObject({
  taxpayer: z.enum(["regular", "composition", "unregistered"]),
  supplierStateCode: stateCode,
  placeOfSupply: z.discriminatedUnion("kind", [
    domesticPlace,
    z.strictObject({
      kind: z.enum(["export", "sez"]),
      igstPayment: z.enum(["with-payment", "without-payment"]),
    }),
  ]),
  lines: z.array(z.strictObject({
    quantityMilli: nonnegativeInteger.positive(),
    unitPricePaise: nonnegativeInteger,
    discountPaise: nonnegativeInteger.default(0),
    treatment: z.enum(["taxable", "nil-rated", "exempt", "non-gst", "zero-rated"]),
    gstRateBps: nonnegativeInteger,
    cessRateBps: nonnegativeInteger.default(0),
    reverseCharge: z.boolean().default(false),
  })).min(1),
})

export type InvoiceTaxInput = z.input<typeof invoiceInput>
type TaxLine = z.output<typeof invoiceInput>["lines"][number]
type CalculationContext = {
  regime: "igst" | "sgst" | "utgst"
  zeroRated: boolean
  chargeAllowed: boolean
}

function roundHalfUp(numerator: bigint, denominator: bigint) {
  return (numerator + denominator / 2n) / denominator
}

function paise(value: bigint): number {
  if (value > BigInt(Number.MAX_SAFE_INTEGER)) {
    throw new RangeError("Amount in paise exceeds the supported integer range")
  }
  return Number(value)
}

function calculateLine(line: TaxLine, context: CalculationContext) {
  const gross = roundHalfUp(BigInt(line.unitPricePaise) * BigInt(line.quantityMilli), 1_000n)
  const net = gross - BigInt(line.discountPaise)
  if (net < 0n) throw new RangeError("Line discount exceeds the gross line value")

  if (line.treatment === "zero-rated" && !context.zeroRated) {
    throw new Error("Zero-rated lines require an export or qualifying SEZ supply")
  }
  if (
    line.reverseCharge &&
    (!context.chargeAllowed || context.zeroRated || line.treatment !== "taxable")
  ) {
    throw new Error("Reverse charge requires a taxable domestic supply")
  }

  const charge = context.chargeAllowed &&
    (line.treatment === "taxable" || line.treatment === "zero-rated")
  const rate = charge ? BigInt(line.gstRateBps) : 0n
  const localShare = roundHalfUp(net * rate, 20_000n)
  const tax = {
    igstPaise: context.regime === "igst" ? roundHalfUp(net * rate, 10_000n) : 0n,
    cgstPaise: context.regime !== "igst" ? localShare : 0n,
    sgstPaise: context.regime === "sgst" ? localShare : 0n,
    utgstPaise: context.regime === "utgst" ? localShare : 0n,
    cessPaise: charge ? roundHalfUp(net * BigInt(line.cessRateBps), 10_000n) : 0n,
  }
  const liability = Object.values(tax).reduce((sum, amount) => sum + amount, 0n)
  const supplierTax = line.reverseCharge ? 0n : liability

  return {
    treatment: context.zeroRated && line.treatment === "taxable"
      ? "zero-rated" as const
      : line.treatment,
    reverseCharge: line.reverseCharge,
    netValuePaise: paise(net),
    igstPaise: paise(tax.igstPaise),
    cgstPaise: paise(tax.cgstPaise),
    sgstPaise: paise(tax.sgstPaise),
    utgstPaise: paise(tax.utgstPaise),
    cessPaise: paise(tax.cessPaise),
    supplierTaxPaise: paise(supplierTax),
    recipientReverseChargePaise: paise(line.reverseCharge ? liability : 0n),
    amountDuePaise: paise(net + supplierTax),
  }
}

export function calculateInvoiceTax(input: InvoiceTaxInput) {
  const { taxpayer, supplierStateCode, placeOfSupply, lines } = invoiceInput.parse(input)
  const zeroRated = placeOfSupply.kind !== "domestic"
  if (zeroRated && taxpayer !== "regular") {
    throw new Error("Export and SEZ treatment requires a regular taxpayer in this calculator")
  }

  const regime = placeOfSupply.kind === "domestic" && placeOfSupply.stateCode === supplierStateCode
    ? placeOfSupply.localTax
    : "igst"
  const chargeAllowed = taxpayer === "regular" &&
    (placeOfSupply.kind === "domestic" || placeOfSupply.igstPayment === "with-payment")
  const calculated = lines.map((line) => calculateLine(line, { regime, zeroRated, chargeAllowed }))
  const sum = (field: keyof Omit<ReturnType<typeof calculateLine>, "treatment" | "reverseCharge">) =>
    paise(calculated.reduce((total, line) => total + BigInt(line[field]), 0n))

  return {
    jurisdiction: regime === "igst" ? "interstate" : "intrastate",
    regime,
    lines: calculated,
    totals: {
      netValuePaise: sum("netValuePaise"),
      igstPaise: sum("igstPaise"),
      cgstPaise: sum("cgstPaise"),
      sgstPaise: sum("sgstPaise"),
      utgstPaise: sum("utgstPaise"),
      cessPaise: sum("cessPaise"),
      supplierTaxPaise: sum("supplierTaxPaise"),
      recipientReverseChargePaise: sum("recipientReverseChargePaise"),
      amountDuePaise: sum("amountDuePaise"),
    },
  }
}

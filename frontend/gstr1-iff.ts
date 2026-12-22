import { addPaise, importAmount, importDate, importGstin, importMonth, readBoundedZip, textValue } from "./gstr2b-import"

export const iffAmountFields = ["taxablePaise", "igstPaise", "cgstPaise", "sgstPaise", "cessPaise"] as const
type AmountField = typeof iffAmountFields[number]
export type IffRate = Record<AmountField, number> & { rateBps: number }
export type IffDocument = {
  kind: "invoice" | "credit"; number: string; date: string; buyerGstin: string;
  placeOfSupply: string | null; valuePaise: number; rates: IffRate[]; complete: boolean
}
type FiledDocument = IffDocument & { month: string; issue?: string }
export type IffStatement = { month: string; documents: FiledDocument[]; skipped: string[] }
export type IffStatus = "matched" | "difference" | "duplicate" | "onlyInIff" | "remaining" | "coverageIncomplete"
export type IffResult = {
  status: IffStatus; book?: IffDocument; filed?: FiledDocument; details: string
}

const portalFields = ["txval", "iamt", "camt", "samt", "csamt"] as const
const fieldLabels = ["Taxable value", "IGST", "CGST", "SGST/UTGST", "Cess"] as const

function object(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error("The IFF file contains an invalid record.")
  return value as Record<string, unknown>
}

function rows(value: unknown): Record<string, unknown>[] {
  if (value === undefined) return []
  if (!Array.isArray(value)) throw new Error("The IFF file contains an invalid list.")
  return value.map(object)
}

function rateGroups(rates: IffRate[]) {
  const grouped = new Map<number, IffRate>()
  for (const rate of rates) {
    const previous = grouped.get(rate.rateBps)
    if (!previous) { grouped.set(rate.rateBps, { ...rate }); continue }
    for (const field of iffAmountFields) previous[field] = addPaise(previous[field], rate[field])
  }
  return grouped
}

export async function readIffFile(file: File, companyGstin: string, expectedMonth: string): Promise<IffStatement> {
  const maximum = 5_000_000
  if (file.size === 0 || file.size > maximum) throw new Error("Choose a non-empty IFF JSON or Portal ZIP up to 5 MB.")
  let bytes = new Uint8Array(await file.arrayBuffer())
  if (file.name.toLowerCase().endsWith(".zip")) {
    const extracted = Object.values(readBoundedZip(bytes, maximum, "json"))
    if (extracted.length !== 1) throw new Error("Choose a Portal ZIP containing one IFF JSON file.")
    bytes = new Uint8Array(extracted[0])
  }
  return readIffStatement(new TextDecoder("utf-8", { fatal: true }).decode(bytes), companyGstin, expectedMonth)
}

export function readIffStatement(text: string, companyGstin: string, expectedMonth: string): IffStatement {
  const payload = object(JSON.parse(text.replace(/^\uFEFF/, "")))
  if (importGstin(payload.gstin, "IFF supplier") !== companyGstin) throw new Error("The IFF file belongs to a different GSTIN.")
  const month = importMonth(payload.fp ?? payload.rtnprd)
  if (month !== expectedMonth || (payload.rtnprd !== undefined && importMonth(payload.rtnprd) !== month)) {
    throw new Error("The file does not match the selected IFF month.")
  }
  if (["b2cs", "b2cl", "cdnur", "exp", "nil"].some(key => {
    const section = payload[key]
    return Array.isArray(section) ? section.length > 0 : section != null
  })) throw new Error("Use the filed IFF download. This file contains sections outside IFF.")
  const documents: FiledDocument[] = []
  const skipped: string[] = []
  for (const [section, list, kind] of [["b2b", "inv", "invoice"], ["cdnr", "nt", "credit"]] as const) {
    for (const buyer of rows(payload[section])) {
      const buyerGstin = importGstin(buyer.ctin, "IFF recipient")
      for (const entry of rows(buyer[list])) {
        const number = textValue(kind === "invoice" ? entry.inum : entry.nt_num, "Document number", 32)
        if (kind === "credit" && entry.ntty !== "C") {
          skipped.push(`CDNR ${number} · note type requires review`)
          continue
        }
        const date = importDate(kind === "invoice" ? entry.idt : entry.nt_dt, "IFF document date")
        const placeOfSupply = typeof entry.pos === "string" && /^\d{2}$/.test(entry.pos) ? entry.pos : null
        const rates = rows(entry.itms).map(item => {
          const detail = object(item.itm_det)
          const rateBps = importAmount(detail.rt, "GST rate")
          if (rateBps > 10000) throw new Error(`Check the GST rate on ${number}.`)
          const rate: IffRate = { rateBps, taxablePaise: 0, igstPaise: 0, cgstPaise: 0, sgstPaise: 0, cessPaise: 0 }
          iffAmountFields.forEach((field, index) => {
            rate[field] = importAmount(detail[portalFields[index]], fieldLabels[index], index > 0)
          })
          return rate
        })
        let issue: string | undefined
        if (date.slice(0, 7) > month) issue = "Document date follows the IFF month."
        else if (!placeOfSupply || !rates.length) issue = "Place of supply or GST rate details are missing."
        else if ((entry.inv_typ != null && entry.inv_typ !== "R") || (entry.rchrg != null && entry.rchrg !== "N") ||
          entry.diff_percent != null || entry.etin || entry.estin || entry.eco_typ) issue = "Special GST treatment requires review."
        documents.push({ kind, number, date, buyerGstin, placeOfSupply, rates, month, issue,
          complete: !issue, valuePaise: importAmount(entry.val, "Document value") })
      }
    }
  }
  for (const section of ["b2ba", "cdnra"]) {
    for (const buyer of rows(payload[section])) {
      for (const entry of rows(buyer[section === "b2ba" ? "inv" : "nt"])) {
        const number = textValue(entry.oinum ?? entry.ont_num ?? entry.inum ?? entry.nt_num, "Amended document number", 32)
        skipped.push(`${section.toUpperCase()} ${number} · filed amendment requires review`)
      }
    }
  }
  return { month, documents, skipped }
}

function compareDocument(book: IffDocument, filed: FiledDocument): string[] {
  const differences: string[] = []
  if (filed.issue) differences.push(filed.issue)
  if (!book.complete) differences.push("Check the posted GST rate details.")
  if (book.buyerGstin !== filed.buyerGstin) differences.push("Recipient GSTIN")
  if (book.date !== filed.date) differences.push("Document date")
  if (book.placeOfSupply !== filed.placeOfSupply) differences.push("Place of supply")
  if (book.valuePaise !== filed.valuePaise) differences.push("Document value")
  const expected = rateGroups(book.rates), reported = rateGroups(filed.rates)
  for (const rate of new Set([...expected.keys(), ...reported.keys()])) {
    const a = expected.get(rate), b = reported.get(rate)
    if (!a || !b) differences.push(`GST rate ${rate / 100}%`)
    else iffAmountFields.forEach((field, index) => {
      if (a[field] !== b[field]) differences.push(`${fieldLabels[index]} at ${rate / 100}%`)
    })
  }
  return differences
}

function indexDocuments<T extends IffDocument>(documents: T[]) {
  const indexed = new Map<string, T[]>()
  for (const document of documents) {
    const key = `${document.kind}/${document.number.trim().toUpperCase()}`
    const group = indexed.get(key)
    if (group) group.push(document)
    else indexed.set(key, [document])
  }
  return indexed
}

export function reconcileIff(books: IffDocument[], statements: IffStatement[], coverageComplete: boolean, lastMonth: string): IffResult[] {
  const bookIndex = indexDocuments(books)
  const filedIndex = indexDocuments(statements.flatMap(statement => statement.documents))
  const results: IffResult[] = []
  const canIdentifyRemaining = coverageComplete && !statements.some(statement => statement.skipped.length)
  for (const key of new Set([...bookIndex.keys(), ...filedIndex.keys()])) {
    const bookGroup = bookIndex.get(key) ?? []
    const filedGroup = filedIndex.get(key) ?? []
    const [book] = bookGroup, [filed] = filedGroup
    if (bookGroup.length > 1 || filedGroup.length > 1) {
      for (const item of bookGroup) results.push({ status: "duplicate", book: item, details: "Document number is repeated in the comparison." })
      for (const item of filedGroup) results.push({ status: "duplicate", filed: item, details: "Document number is repeated in the comparison." })
    } else if (book && filed) {
      const changes = compareDocument(book, filed)
      results.push({ status: changes.length ? "difference" : "matched", book, filed, details: changes.join(", ") })
    } else if (filed) {
      results.push({ status: "onlyInIff", filed, details: filed.issue ?? "No posted document with this type and number was found in the quarter." })
    } else if (book) {
      const finalMonth = book.date.startsWith(lastMonth)
      const remaining = finalMonth || canIdentifyRemaining
      results.push({ status: remaining ? "remaining" : "coverageIncomplete", book, details: finalMonth
        ? "Document dated in the last month of the quarter."
        : remaining ? "Document absent from the checked IFF statements." : "Check both IFF months and resolve skipped records." })
    }
  }
  return results
}

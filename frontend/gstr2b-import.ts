import { unzipSync } from "fflate"

export const maxImportBytes = 20 * 1024 * 1024
export const maxStatementInvoices = 50_000
export const firstInvoiceDate = "2017-07-01"

export const taxKeys = ["igstPaise", "cgstPaise", "sgstPaise", "cessPaise"] as const
export type TaxAmounts = Record<typeof taxKeys[number], number>
export type InvoiceAmounts = TaxAmounts & { taxablePaise: number }
export type StatementInvoice = InvoiceAmounts & {
  gstin: string; supplier: string; reference: string; date: string; itc: string | null; reverseCharge: boolean | null
  kind?: "invoice" | "credit_note" | "debit_note"
  original?: { reference: string; date: string; kind: "invoice" | "credit_note" | "debit_note" }
}
export type Statement = { gstin: string | null; month: string | null; invoices: StatementInvoice[]; skipped: string[] }

const alphabet = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ"
const months = "jan feb mar apr may jun jul aug sep oct nov dec".split(" ")
const jsonTax = [["igst", "iamt"], ["cgst", "camt"], ["sgst", "samt"], ["cess", "csamt"]] as const

function object(value: unknown, label: string): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error(`${label} must be a JSON object.`)
  return value as Record<string, unknown>
}

function array(value: unknown, label: string): unknown[] {
  if (!Array.isArray(value) || value.length > maxStatementInvoices) throw new Error(`${label} must be an array of up to ${maxStatementInvoices} entries.`)
  return value
}

export function textValue(value: unknown, label: string, maximum = 200) {
  if (typeof value !== "string" || !value.trim() || value.length > maximum || /[\x00-\x1f]/.test(value.trim())) {
    throw new Error(`${label} contains missing or invalid text.`)
  }
  return value.trim()
}

export function importGstin(value: unknown, label: string) {
  const gstin = textValue(value, label, 32).toUpperCase()
  if (!/^\d{2}[A-Z]{5}\d{4}[A-Z][1-9A-Z]Z[A-Z0-9]$/.test(gstin)) throw new Error(`${label} has an invalid GSTIN.`)
  const sum = [...gstin.slice(0, -1)].reverse().reduce((total, digit, index) => {
    const weighted = alphabet.indexOf(digit) * (index % 2 === 0 ? 2 : 1)
    return total + Math.floor(weighted / 36) + weighted % 36
  }, 0)
  if (alphabet[(36 - sum % 36) % 36] !== gstin.at(-1)) throw new Error(`${label} has an incorrect GSTIN checksum.`)
  return gstin
}

export function importMonth(value: unknown, financialYear?: string): string {
  const input = textValue(value, "Statement period", 40)
  const compact = /^(0[1-9]|1[0-2])(\d{4})$/.exec(input)
  const iso = /^(\d{4})-(0[1-9]|1[0-2])$/.exec(input)
  const named = /^([a-z]{3,9})[ .\/-]+(\d{4})$/i.exec(input)
  const namedIndex = named ? months.indexOf(named[1].slice(0, 3).toLowerCase()) : -1
  let month = compact ? `${compact[2]}-${compact[1]}` : iso?.[0]
    ?? (named && namedIndex >= 0 ? `${named[2]}-${String(namedIndex + 1).padStart(2, "0")}` : "")
  if (!month && financialYear && /^[a-z]{3,9}$/i.test(input)) {
    const fy = /^(\d{4})\s*[-–]\s*(\d{2}|\d{4})$/.exec(financialYear)
    const index = months.indexOf(input.slice(0, 3).toLowerCase())
    if (fy && index >= 0) {
      const start = Number(fy[1])
      const following = String(start + 1)
      if (following.endsWith(fy[2])) {
        const year = index >= 3 ? start : start + 1
        month = `${year}-${String(index + 1).padStart(2, "0")}`
      }
    }
  }
  if (!month || month < firstInvoiceDate.slice(0, 7)) throw new Error("The statement period is invalid.")
  return month
}

export function importDate(value: unknown, label: string): string {
  const text = textValue(value, label, 32)
  const iso = /^(\d{4})-(\d{2})-(\d{2})$/.exec(text)
  const indian = /^(\d{1,2})[-\/](\d{1,2}|[a-z]{3})[-\/](\d{4})$/i.exec(text)
  const month = indian && /^\d+$/.test(indian[2]) ? Number(indian[2])
    : indian ? months.indexOf(indian[2].toLowerCase()) + 1 : 0
  const date = iso?.[0] ?? (indian && month
    ? `${indian[3]}-${String(month).padStart(2, "0")}-${indian[1].padStart(2, "0")}` : "")
  const parsed = new Date(`${date}T00:00:00Z`)
  if (date < firstInvoiceDate || !Number.isFinite(parsed.getTime()) || parsed.toISOString().slice(0, 10) !== date) {
    throw new Error(`${label} is invalid. Use a valid date from July 2017 onward.`)
  }
  return date
}

export function importAmount(value: unknown, label: string, optional = false): number {
  if (optional && (value == null || value === "" || value === "-")) return 0
  const text = typeof value === "number" ? String(value) : typeof value === "string" ? value.trim().replace(/^₹\s*/, "") : ""
  const match = /^(\d+|\d{1,3}(?:,\d{3})+|\d{1,2}(?:,\d{2})*,\d{3})(?:\.(\d{1,2})0*)?$/.exec(text)
  if (!match || text.length > 32) throw new Error(`${label} must be a non-negative rupee amount with at most two decimal places.`)
  const amount = BigInt(match[1].replaceAll(",", "") + (match[2] ?? "").padEnd(2, "0"))
  if (amount > BigInt(Number.MAX_SAFE_INTEGER)) throw new Error(`${label} exceeds the supported range.`)
  return Number(amount)
}

export function importFlag(value: unknown, label: string): boolean | null {
  if (value == null || value === "") return null
  const flag = textValue(value, label, 8).toLowerCase()
  if (flag === "y" || flag === "yes") return true
  if (flag === "n" || flag === "no") return false
  throw new Error(`${label} must be Yes or No.`)
}

export function addPaise(total: number, amount: number) {
  const sum = total + amount
  if (!Number.isSafeInteger(sum)) throw new Error("A reconciliation total exceeds the supported amount.")
  return sum
}

function jsonAmounts(invoice: Record<string, unknown>, label: string, credit: boolean): InvoiceAmounts {
  const hasTax = (row: Record<string, unknown>) => jsonTax.some((aliases) => aliases.some((key) => Object.hasOwn(row, key)))
  const rows = Object.hasOwn(invoice, "txval") && hasTax(invoice)
    ? [invoice] : array(invoice.items, `${label} tax items`).map((row) => object(row, `${label} tax item`))
  if (!rows.length) throw new Error(`${label} has no tax amounts.`)
  const total = { taxablePaise: 0, igstPaise: 0, cgstPaise: 0, sgstPaise: 0, cessPaise: 0 }
  const magnitude = (value: unknown) => credit ? creditMagnitude(value) : value
  for (const row of rows) {
    if (!hasTax(row)) throw new Error(`${label} has no recognized GST components.`)
    total.taxablePaise = addPaise(total.taxablePaise, importAmount(magnitude(row.txval), `${label} taxable value`))
    for (const [index, key] of taxKeys.entries()) {
      const [current, legacy] = jsonTax[index]
      const value = importAmount(magnitude(row[current] ?? row[legacy]), `${label} ${current}`, true)
      if (row[current] != null && row[legacy] != null && importAmount(magnitude(row[legacy]), label) !== value) {
        throw new Error(`${label} has conflicting GST components.`)
      }
      total[key] = addPaise(total[key], value)
    }
  }
  return total
}

export function importNoteKind(value: unknown): "credit_note" | "debit_note" {
  const type = textValue(value, "Note type", 32).toLowerCase().replace(/\s/gu, "")
  if (["c", "credit", "creditnote"].includes(type)) return "credit_note"
  if (["d", "debit", "debitnote"].includes(type)) return "debit_note"
  throw new Error("The statement contains an unrecognized note type.")
}

export function creditMagnitude(value: unknown): unknown {
  if (typeof value === "number") return Math.abs(value)
  return typeof value === "string" ? value.trim().replace(/^(-|₹\s*-)(?=\s*[\d₹])/, "").trim() : value
}

export function parseStatementJson(bytes: Uint8Array): Statement {
  if (bytes.length > maxImportBytes) throw new Error("The JSON file is larger than 20 MB.")
  let value: unknown
  try {
    value = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(bytes),
      (_key, token, context?: { source?: string }) => typeof token === "number" ? context?.source ?? String(token) : token)
  } catch { throw new Error("Choose a valid UTF-8 GSTR-2B JSON file.") }
  let envelope = object(value, "GSTR-2B")
  const metadata = [envelope]
  for (let depth = 0; depth < 3 && !Object.hasOwn(envelope, "docdata") && envelope.data; depth++) {
    envelope = object(envelope.data, "GSTR-2B data")
    metadata.push(envelope)
  }
  const data = object(envelope.docdata, "GSTR-2B document data")
  const gstins = new Set(metadata.flatMap((object) => object.gstin == null ? [] : [importGstin(object.gstin, "Recipient")]))
  const periods = new Set(metadata.flatMap((object) => [object.rtnprd, object.fp].filter((period) => period != null).map((period) => importMonth(period))))
  if (gstins.size !== 1 || periods.size !== 1) throw new Error("The JSON must identify a single recipient GSTIN and filing month.")
  const invoices: StatementInvoice[] = []
  const sections = ["b2b", "b2ba", "cdnr", "cdnra"] as const
  for (const section of sections) {
    const note = section === "cdnr" || section === "cdnra"
    const amended = section === "b2ba" || section === "cdnra"
    for (const [index, row] of array(data[section] ?? [], `${section} suppliers`).entries()) {
      const supplier = object(row, `${section} supplier ${index + 1}`)
      const gstin = importGstin(supplier.ctin, `${section} supplier ${index + 1}`)
      const name = supplier.trdnm ? textValue(supplier.trdnm, "Supplier name") : gstin
      for (const item of array(note ? supplier.nt : supplier.inv, `${section} documents`)) {
        if (invoices.length >= maxStatementInvoices) throw new Error("This statement exceeds 50,000 documents.")
        const invoice = object(item, `${section} document ${invoices.length + 1}`)
        const reference = textValue(note ? invoice.ntnum : invoice.inum, "Document number", 64)
        const label = `${section} document ${reference}`
        const kind = note ? importNoteKind(invoice.typ ?? invoice.nttyp) : "invoice"
        const original = amended ? {
          reference: textValue(note ? invoice.ontnum : invoice.oinum, "Original document number", 64),
          date: importDate(note ? invoice.ontdt : invoice.oidt, "Original document date"),
          kind: note ? importNoteKind(invoice.onttyp) : "invoice" as const,
        } : undefined
        invoices.push({
          ...jsonAmounts(invoice, label, kind === "credit_note"), gstin, supplier: name, reference, kind, original,
          date: importDate(invoice.dt, `${label} date`),
          itc: invoice.itcavl == null || invoice.itcavl === "" ? null : textValue(invoice.itcavl, `${label} ITC status`, 60),
          reverseCharge: importFlag(invoice.rev, `${label} reverse charge`),
        })
      }
    }
  }
  return {
    gstin: [...gstins][0], month: [...periods][0], invoices,
    skipped: Object.keys(data).filter((key) => !(sections as readonly string[]).includes(key) && (Array.isArray(data[key]) ? data[key].length > 0 : data[key] != null)),
  }
}

export function readBoundedZip(bytes: Uint8Array, maximum: number, extension: "json" | "workbook") {
  let size = 0
  const names = new Set<string>()
  return unzipSync(bytes, { filter: ({ name, originalSize, size: compressedSize }) => {
    if (extension === "json" && !name.toLowerCase().endsWith(".json")) return false
    if (names.has(name) || name.length > 512 || name.split(/[\\/]/).some((part) => ["..", "__proto__", "constructor", "prototype"].includes(part))) {
      throw new Error("The ZIP contains duplicate or invalid file names.")
    }
    names.add(name)
    size += Math.max(originalSize, compressedSize)
    if (names.size > 256 || size > maximum) throw new Error("The extracted file exceeds the import limit.")
    return true
  } })
}

export async function readStatement(file: File): Promise<Statement> {
  if (file.size === 0 || file.size > maxImportBytes) throw new Error("Choose a non-empty GSTR-2B file up to 20 MB.")
  const bytes = new Uint8Array(await file.arrayBuffer())
  const name = file.name.toLowerCase()
  if (name.endsWith(".json")) return parseStatementJson(bytes)
  if (name.endsWith(".zip")) {
    const extracted = Object.values(readBoundedZip(bytes, maxImportBytes, "json"))
    if (extracted.length !== 1) throw new Error("Choose a Portal ZIP containing one GSTR-2B JSON file.")
    return parseStatementJson(extracted[0])
  }
  if (name.endsWith(".xlsx")) {
    const { parseStatementWorkbook } = await import("./gstr2b-workbook")
    return parseStatementWorkbook(bytes)
  }
  throw new Error("Choose a GSTR-2B Excel (.xlsx), JSON, or Portal ZIP file.")
}

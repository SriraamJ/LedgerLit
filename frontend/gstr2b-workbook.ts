import { zipSync } from "fflate"
import { read, SSF, utils, type CellObject, type WorkSheet } from "xlsx"
import {
  creditMagnitude, importAmount, importDate, importFlag, importGstin, importMonth, importNoteKind, maxStatementInvoices,
  readBoundedZip, textValue, type Statement, type StatementInvoice,
} from "./gstr2b-import"

const maxSheetRows = maxStatementInvoices + 32
const headerLimit = 32
const normalize = (value: string) => value.toLowerCase().replace(/₹|\(rs\.?\)|\(inr\)/g, "").replace(/[^a-z0-9]/g, "")
const b2bSheet = /^(?:b2b|b2binvoices)(?:itc(?:available|notavailable))?$/
const amendedInvoices = /^b2ba$/
const noteSheet = /^(?:b2b)?cdnra?$/
const otherSheet = /^(?:b2ba|b2bcdn|b2bdnr|b2bitcreversal|b2brejected|cdnr|cdnra|cnda|cdna|dnr|dna|cnr|cnra|eco|isd|impg)/

const aliases = {
  gstin: ["gstinofsupplier", "suppliergstin", "gstinofsuppliers"],
  supplier: ["tradelegalname", "tradename", "suppliername", "tradeorlegalname", "tradelegalnameofthesupplier"],
  reference: ["invoicenumber", "invoiceno", "documentnumber", "documentno", "invoicenumberofthesupplier", "notenumber"],
  date: ["invoicedate", "documentdate", "notedate"],
  kind: ["notetype"],
  taxable: ["taxablevalue", "totaltaxablevalue", "taxableamount"],
  igst: ["integratedtax", "integratedtaxamount", "igst", "igstamount"],
  cgst: ["centraltax", "centraltaxamount", "cgst", "cgstamount"],
  sgst: ["stateuttax", "stateuttaxamount", "statetax", "stateunionterritorytax", "sgst", "sgstutgst", "sgstutgsttax", "sgstamount", "utgst"],
  cess: ["cess", "cessamount"],
  itc: ["itcavailability", "itcavailable", "availabilityofitc"],
  reverse: ["supplyattractreversecharge", "supplyattractsreversecharge", "reversecharge", "reversechargeapplicable"],
}
type Column = keyof typeof aliases
type Columns = Partial<Record<Column, number>>
const requiredColumns: Column[] = ["gstin", "reference", "date", "taxable", "igst", "cgst", "sgst"]
const headings = new Map(Object.entries(aliases).flatMap(([key, values]) => values.map((value) => [value, key as Column] as const)))

function sheetBounds(sheet: WorkSheet) {
  const range = sheet["!fullref"] ?? sheet["!ref"]
  if (!range) return null
  const box = utils.decode_range(range)
  if (box.e.r >= maxSheetRows || box.e.c >= 160 || box.s.r < 0 || box.s.c < 0 ||
      box.s.r > box.e.r || box.s.c > box.e.c) throw new Error("The workbook has a worksheet outside the supported size.")
  return box
}

function cell(sheet: WorkSheet, r: number, c: number) {
  return sheet[utils.encode_cell({ r, c })] as CellObject | undefined
}

function cellText(sheet: WorkSheet, r: number, c: number) {
  const value = cell(sheet, r, c)?.v
  return typeof value === "string" ? value.trim() : ""
}

function findHeader(sheet: WorkSheet, box: NonNullable<ReturnType<typeof sheetBounds>>, amended: boolean, note: boolean) {
  // Two header rows are common where Invoice Details or Tax Amount spans several columns.
  const readColumns = (r: number) => {
    const columns: Columns = {}
    for (let c = box.s.c; c <= box.e.c; c++) {
      const current = normalize(cellText(sheet, r, c))
      const key = headings.get(current)
      if (key && columns[key] === undefined) columns[key] = c
    }
    return columns
  }
  for (let r = box.s.r; r <= Math.min(box.e.r, box.s.r + headerLimit - 1); r++) {
    const current = readColumns(r)
    if (!amended && requiredColumns.every((key) => current[key] !== undefined) && (!note || current.kind !== undefined)) {
      return { row: r, columns: current, original: undefined }
    }
    if (r > box.s.r && current.gstin === undefined && (current.reference !== undefined || current.date !== undefined)) {
      const previous = readColumns(r - 1)
      const merged = { ...previous, ...current }
      if (requiredColumns.every((key) => merged[key] !== undefined) && (!note || current.kind !== undefined) &&
          (!amended || (previous.reference !== undefined && previous.date !== undefined &&
            current.reference !== undefined && current.date !== undefined))) {
        return { row: r, columns: merged, original: amended ? previous : undefined }
      }
    }
  }
}

const recipientKeys = new Set(["gstinofrecipient", "recipientgstin", "gstinoftherecipient", "gstin"])
const periodKeys = new Set(["returnperiod", "taxperiod", "filingperiod", "statementperiod"])

function metadata(sheet: WorkSheet, lastRow: number, gstins: Set<string>, months: Set<string>) {
  const box = sheetBounds(sheet)
  if (!box) return
  const financialYears = new Set<string>()
  const periods: (string | number)[] = []
  for (let r = box.s.r; r <= Math.min(box.e.r, box.s.r + headerLimit - 1, lastRow); r++) {
    for (let c = box.s.c; c <= Math.min(box.e.c, box.s.c + 15); c++) {
      const label = cellText(sheet, r, c)
      const separator = label.indexOf(":")
      const key = normalize(separator >= 0 ? label.slice(0, separator) : label)
      if (!recipientKeys.has(key) && !periodKeys.has(key) && key !== "financialyear") continue
      const inline = separator >= 0 ? label.slice(separator + 1).trim() : ""
      const mergedLabel = sheet["!merges"]?.find((range) => range.s.r === r && range.s.c === c)
      const nextCol = (mergedLabel?.e.c ?? c) + 1
      const candidate = inline || cell(sheet, r, nextCol)?.v
      if (candidate == null || candidate === "") continue
      if (recipientKeys.has(key)) gstins.add(importGstin(candidate, "Workbook recipient"))
      else if (key === "financialyear") financialYears.add(textValue(candidate, "Workbook financial year"))
      else if (typeof candidate === "string" || (typeof candidate === "number" && candidate >= 10000)) {
        periods.push(candidate)
      }
    }
  }
  if (financialYears.size > 1) throw new Error("The workbook contains conflicting financial years.")
  for (const period of periods) {
    months.add(importMonth(typeof period === "number" ? String(period).padStart(6, "0") : period, [...financialYears][0]))
  }
}

function workDate(value: unknown, date1904: boolean, label: string) {
  if (typeof value !== "number") return importDate(value, label)
  const date = Number.isInteger(value) ? SSF.parse_date_code(value, { date1904 }) as { y: number; m: number; d: number } | null : null
  if (!date) throw new Error(`${label} is invalid.`)
  return importDate(`${date.y}-${String(date.m).padStart(2, "0")}-${String(date.d).padStart(2, "0")}`, label)
}

export function parseStatementWorkbook(bytes: Uint8Array): Statement {
  const entries = readBoundedZip(bytes, 64 * 1024 * 1024, "workbook")
  if (!Object.hasOwn(entries, "[Content_Types].xml") || !Object.hasOwn(entries, "xl/workbook.xml")) {
    throw new Error("Choose a valid GSTR-2B Excel workbook (.xlsx).")
  }
  // Rebuild the package from bounded entries so the parser reads the same bytes we checked.
  const workbook = read(zipSync(entries, { level: 0 }), { type: "array", sheetRows: maxSheetRows, bookVBA: false, cellFormula: true })
  const documentSheets = workbook.SheetNames.filter((name) =>
    [b2bSheet, amendedInvoices, noteSheet].some(pattern => pattern.test(normalize(name))))
  if (!documentSheets.length) throw new Error("The workbook has no recognized B2B details sheet. Download the GSTR-2B Excel file with document details.")
  const gstins = new Set<string>()
  const months = new Set<string>()
  const invoices: StatementInvoice[] = []
  const consumed = new Set<string>()
  let recognizedHeaders = 0
  for (const name of workbook.SheetNames.filter((name) => /^(?:summary|gstr2bsummary|readme|coverpage)$/.test(normalize(name)))) {
    metadata(workbook.Sheets[name], headerLimit, gstins, months)
  }
  for (const name of documentSheets) {
    const sheet = workbook.Sheets[name]
    const box = sheetBounds(sheet)
    if (!box) continue
    const code = normalize(name)
    const isNote = noteSheet.test(code)
    const amended = amendedInvoices.test(code) || (isNote && code.endsWith("a"))
    const header = findHeader(sheet, box, amended, isNote)
    if (!header) {
      if (b2bSheet.test(code)) throw new Error(`The ${name} worksheet is missing one or more invoice or tax columns.`)
      continue
    }
    consumed.add(name)
    recognizedHeaders++
    metadata(sheet, header.row - 1, gstins, months)
    for (let r = header.row + 1; r <= box.e.r; r++) {
      const label = `${name} row ${r + 1}`
      const find = (key: Column, columns = header.columns) => {
        const c = columns[key]
        if (c === undefined) return undefined
        const entry = cell(sheet, r, c)
        if (entry?.f || entry?.t === "e") throw new Error(`${label} contains a calculated or invalid invoice field.`)
        return entry
      }
      const value = (key: Column) => find(key)?.v
      const gstinValue = value("gstin")
      const referenceValue = find("reference")
      const dateValue = value("date")
      if ((gstinValue == null || gstinValue === "") && (referenceValue?.v == null || referenceValue.v === "") && (dateValue == null || dateValue === "")) {
        if (value("taxable") == null || value("taxable") === "") continue
        throw new Error(`${label} has amounts without an invoice identity.`)
      }
      if (typeof gstinValue === "string" && /^(grand )?total$/i.test(gstinValue.trim()) && !referenceValue?.v && !dateValue) continue
      if (invoices.length >= maxStatementInvoices) throw new Error("This statement exceeds 50,000 B2B invoices.")
      const gstin = importGstin(gstinValue, label)
      if (typeof referenceValue?.v === "number" && (!Number.isSafeInteger(referenceValue.v) || referenceValue.v < 0)) {
        throw new Error(`${label} needs the invoice number as text.`)
      }
      const rawRef = typeof referenceValue?.v === "number" ? referenceValue.w ?? String(referenceValue.v) : referenceValue?.v
      const supplier = value("supplier")
      const itc = value("itc")
      const kind = isNote ? importNoteKind(value("kind")) : "invoice"
      const magnitude = (key: Column) => kind === "credit_note" ? creditMagnitude(value(key)) : value(key)
      const original = header.original ? {
        reference: textValue(find("reference", header.original)?.w ?? String(find("reference", header.original)?.v ?? ""), `${label} original reference`, 64),
        date: workDate(find("date", header.original)?.v, Boolean(workbook.Workbook?.WBProps?.date1904), `${label} original date`),
        kind: isNote ? importNoteKind(find("kind", header.original)?.v) : "invoice" as const,
      } : undefined
      invoices.push({
        kind, original,
        gstin, supplier: supplier ? textValue(supplier, `${label} supplier`) : gstin,
        reference: textValue(rawRef, `${label} invoice number`, 64),
        date: workDate(dateValue, Boolean(workbook.Workbook?.WBProps?.date1904), `${label} date`),
        taxablePaise: importAmount(magnitude("taxable"), `${label} taxable value`),
        igstPaise: importAmount(magnitude("igst"), `${label} IGST`, true),
        cgstPaise: importAmount(magnitude("cgst"), `${label} CGST`, true),
        sgstPaise: importAmount(magnitude("sgst"), `${label} state or UT GST`, true),
        cessPaise: importAmount(magnitude("cess"), `${label} cess`, true),
        itc: itc ? textValue(itc, `${label} ITC status`, 60) : null,
        reverseCharge: importFlag(value("reverse"), `${label} reverse charge`),
      })
    }
  }
  if (!recognizedHeaders) throw new Error("The B2B worksheet is missing its invoice and tax headers.")
  if (gstins.size > 1 || months.size > 1) throw new Error("The workbook contains conflicting recipient or period details.")
  return {
    gstin: [...gstins][0] ?? null, month: [...months][0] ?? null, invoices,
    skipped: workbook.SheetNames.filter((name) => !consumed.has(name) && otherSheet.test(normalize(name))),
  }
}

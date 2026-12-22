import { pathToFileURL } from "node:url"
import { readJson } from "./verify-gstr1-reference.mjs"

const taxAmounts = { txval: 2, iamt: 2, camt: 2, samt: 2, csamt: 2 }
const taxComponents = new Set(["iamt", "camt", "samt", "csamt"])
const knownSections = new Set([
  "gstin", "fp", "version", "hash", "filing_typ", "fil_dt", "gt", "cur_gt",
  "b2b", "b2cl", "b2cs", "cdnr", "cdnur", "nil", "hsn", "doc_issue",
])

// Numeric tokens retain their original decimal spelling, including beyond JS floating-point precision.
class DecimalToken {
  constructor(source) { this.source = source }
}

function captureNumbers(_key, value, context) {
  if (typeof value !== "number") return value
  if (!context?.source) throw new Error("Run the comparison with Node.js 22 or newer.")
  return new DecimalToken(context.source)
}

function decimal(value, scale, label) {
  const token = value instanceof DecimalToken ? value.source : typeof value === "number" ? String(value) : ""
  const match = /^(-?)(\d+)(?:\.(\d+))?$/.exec(token)
  if (!match || match[2].length > 20 || /[1-9]/.test((match[3] ?? "").slice(scale))) {
    throw new Error(`${label} needs a JSON number with at most ${scale} decimal places.`)
  }
  const digits = (match[3] ?? "").slice(0, scale).padEnd(scale, "0")
  return BigInt(`${match[1]}${match[2]}${digits}`)
}

function format(value, scale) {
  if (!scale) return String(value)
  const negative = value < 0n
  const digits = String(negative ? -value : value).padStart(scale + 1, "0")
  return `${negative ? "-" : ""}${digits.slice(0, -scale)}.${digits.slice(-scale)}`
}

function object(value, label) {
  if (!value || typeof value !== "object" || Array.isArray(value) || value instanceof DecimalToken) {
    throw new Error(`${label} needs a JSON object.`)
  }
  return value
}

function rows(value, label) {
  if (value === undefined) return []
  if (!Array.isArray(value)) throw new Error(`${label} needs an array.`)
  return value.map((row) => object(row, label))
}

function text(row, field, label) {
  const value = row[field]
  if (typeof value !== "string" || !value.trim()) throw new Error(`${label} requires text in ${field}.`)
  return value
}

function index(data, side) {
  const sections = new Map()
  const descriptions = new Map()
  function add(section, key, row, scales = {}, strings = [], sum = false) {
    const label = `${side} ${section}`
    if (!sections.has(section)) sections.set(section, new Map())
    const table = sections.get(section)
    const id = JSON.stringify(key)
    const existing = table.get(id)
    if (existing && !sum) throw new Error(`${label} has a duplicate row for ${key.join(" / ")}.`)
    const fields = existing?.fields ?? new Map()
    for (const [field, scale] of Object.entries(scales)) {
      const value = !Object.hasOwn(row, field) && taxComponents.has(field) ? 0 : row[field]
      const total = (fields.get(field)?.total ?? 0n) + decimal(value, scale, `${label}.${field}`)
      fields.set(field, { total, value: format(total, scale) })
    }
    for (const field of strings) fields.set(field, { value: text(row, field, label) })
    table.set(id, { key, fields })
    return id
  }

  const rate = (row, section) => format(decimal(row.rt, 2, `${side} ${section}.rt`), 2)
  for (const buyer of rows(data.b2b, `${side} b2b`)) {
    const ctin = text(buyer, "ctin", `${side} b2b`)
    for (const invoice of rows(buyer.inv, `${side} b2b.inv`)) {
      const key = [ctin, text(invoice, "inum", `${side} b2b.inv`)]
      add("b2b.invoice", key, invoice, { val: 2 }, ["idt", "pos", "inv_typ", "rchrg"])
      for (const item of rows(invoice.itms, `${side} b2b.itms`)) {
        const detail = object(item.itm_det, `${side} b2b.itm_det`)
        add("b2b.rate", [...key, rate(detail, "b2b")], detail, taxAmounts, [], true)
      }
    }
  }
  for (const group of rows(data.b2cl, `${side} b2cl`)) {
    const place = text(group, "pos", `${side} b2cl`)
    for (const invoice of rows(group.inv, `${side} b2cl.inv`)) {
      const key = [place, text(invoice, "inum", `${side} b2cl.inv`)]
      add("b2cl.invoice", key, invoice, { val: 2 }, ["idt"])
      for (const item of rows(invoice.itms, `${side} b2cl.itms`)) {
        const detail = object(item.itm_det, `${side} b2cl.itm_det`)
        add("b2cl.rate", [...key, rate(detail, "b2cl")], detail, taxAmounts, [], true)
      }
    }
  }
  for (const row of rows(data.b2cs, `${side} b2cs`)) {
    const key = ["pos", "sply_ty", "typ"].map((field) => text(row, field, `${side} b2cs`))
    if (row.etin !== undefined) key.push(text(row, "etin", `${side} b2cs`))
    add("b2cs", [...key, rate(row, "b2cs")], row, taxAmounts, [], true)
  }
  function addNote(section, note, recipient, fields) {
    const key = [...recipient, text(note, "nt_num", `${side} ${section}`)]
    add(`${section}.note`, key, note, { val: 2 }, ["ntty", "nt_dt", ...fields])
    for (const item of rows(note.itms, `${side} ${section}.itms`)) {
      const detail = object(item.itm_det, `${side} ${section}.itm_det`)
      add(`${section}.rate`, [...key, rate(detail, section)], detail, taxAmounts, [], true)
    }
  }
  for (const buyer of rows(data.cdnr, `${side} cdnr`)) {
    const ctin = text(buyer, "ctin", `${side} cdnr`)
    for (const note of rows(buyer.nt, `${side} cdnr.nt`)) {
      addNote("cdnr", note, [ctin], ["pos", "inv_typ", "rchrg"])
    }
  }
  for (const note of rows(data.cdnur, `${side} cdnur`)) {
    addNote("cdnur", note, [], note.typ === "B2CL" ? ["typ", "pos"] : ["typ"])
  }
  const nil = data.nil === undefined ? {} : object(data.nil, `${side} nil`)
  for (const row of rows(nil.inv, `${side} nil.inv`)) {
    add("nil", [text(row, "sply_ty", `${side} nil.inv`)], row,
      { nil_amt: 2, expt_amt: 2, ngsup_amt: 2 })
  }
  const hsn = data.hsn === undefined ? {} : object(data.hsn, `${side} hsn`)
  const hsnGroups = ["data", "hsn_b2b", "hsn_b2c"]
  for (const group of hsnGroups) {
    const section = group === "data" ? "hsn.data" : group
    for (const row of rows(hsn[group], `${side} hsn.${group}`)) {
      const key = [text(row, "hsn_sc", `${side} ${group}`), text(row, "uqc", `${side} ${group}`), rate(row, group)]
      const id = add(section, key, row, { ...taxAmounts, qty: 3 }, [], true)
      if (typeof row.desc === "string" && row.desc.trim()) descriptions.set(`${section}/${id}`, row.desc.trim())
    }
  }
  const docs = data.doc_issue === undefined ? {} : object(data.doc_issue, `${side} doc_issue`)
  for (const doc of rows(docs.doc_det, `${side} doc_issue.doc_det`)) {
    const kind = String(decimal(doc.doc_num, 0, `${side} doc_issue.doc_num`))
    for (const range of rows(doc.docs, `${side} doc_issue.docs`)) {
      const key = [kind, text(range, "from", `${side} doc_issue`), text(range, "to", `${side} doc_issue`)]
      add("doc_issue", key, range, { totnum: 0, cancel: 0, net_issue: 0 })
    }
  }
  const unsupported = Object.keys(data).filter((section) => !knownSections.has(section))
  unsupported.push(...Object.keys(hsn)
    .filter((section) => ![...hsnGroups, "flag", "chksum"].includes(section))
    .map((section) => `hsn.${section}`))
  unsupported.push(...Object.keys(docs)
    .filter((section) => !["doc_det", "flag", "chksum"].includes(section))
    .map((section) => `doc_issue.${section}`))
  return { sections, descriptions, unsupported }
}

export function compareGstr1Preview(reference, preview) {
  for (const [name, data] of [["reference", reference], ["preview", preview]]) {
    object(data, name)
    if (!/^\d{2}[A-Z0-9]{13}$/.test(text(data, "gstin", name))) throw new Error(`The ${name} needs a GSTIN.`)
    if (!/^(0[1-9]|1[0-2])\d{4}$/.test(text(data, "fp", name))) throw new Error(`The ${name} needs a filing period in MMYYYY format.`)
  }
  if (reference.fp !== preview.fp) throw new Error("The reference and preview are for different filing periods.")
  if (reference.gstin !== preview.gstin) throw new Error("The reference and preview are for different supplier GSTINs.")

  const expected = index(reference, "reference")
  const actual = index(preview, "preview")
  const differences = []
  const coverage = {}
  for (const section of [...new Set([...expected.sections.keys(), ...actual.sections.keys()])].sort()) {
    const referenceRows = expected.sections.get(section) ?? new Map()
    const previewRows = actual.sections.get(section) ?? new Map()
    coverage[section] = { referenceRows: referenceRows.size, previewRows: previewRows.size }
    for (const id of [...new Set([...referenceRows.keys(), ...previewRows.keys()])].sort()) {
      const left = referenceRows.get(id)
      const right = previewRows.get(id)
      const key = (left ?? right).key
      if (!left || !right) {
        differences.push({ section, key, issue: left ? "missing_in_preview" : "extra_in_preview" })
        continue
      }
      for (const [field, { value }] of left.fields) {
        const next = right.fields.get(field)?.value
        if (value !== next) differences.push({ section, key, field, reference: value, preview: next })
      }
    }
  }
  for (const [side, result] of [["reference", expected], ["preview", actual]]) {
    for (const section of result.unsupported) differences.push({ section, side, issue: "outside_comparison_scope" })
  }
  const notes = []
  if (reference.version !== preview.version) notes.push("Payload versions differ.")
  const hsnDescriptionDifferences = [...expected.descriptions].filter(([id, desc]) => actual.descriptions.get(id) !== desc).length
  if (hsnDescriptionDifferences) notes.push(`${hsnDescriptionDifferences} reference HSN descriptions differ or are missing in the preview.`)
  return { period: reference.fp, matches: differences.length === 0, coverage, differences, notes }
}

async function main(args) {
  if (args.length !== 2) throw new Error("Usage: npm run compare:gstr1-preview -- <accepted-reference.json> <ledgerlit-preview.json>")
  JSON.parse("0", captureNumbers)
  const [reference, preview] = await Promise.all([
    readJson(args[0], "reference", captureNumbers),
    readJson(args[1], "preview", captureNumbers),
  ])
  const result = compareGstr1Preview(reference.data, preview.data)
  process.stdout.write(JSON.stringify({ ...result, referenceSha256: reference.sha256, previewSha256: preview.sha256 }, null, 2) + "\n")
  return result.matches ? 0 : 1
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    process.exitCode = await main(process.argv.slice(2))
  } catch (error) {
    process.stderr.write(`${error.message}\n`)
    process.exitCode = 2
  }
}

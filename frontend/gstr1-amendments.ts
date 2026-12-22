type Row = Record<string, unknown>
type Item = { rt: number; txval: number; iamt: number; camt: number; samt: number; csamt: number }
type Section = "b2ba" | "b2cla" | "cdnra" | "cdnura" | "b2csa"
type HsnRow = Item & { hsn_sc: string; uqc: string; qty: number; desc?: string }
type HsnGroup = "hsn_b2b" | "hsn_b2c" | "data"

export type AmendmentRecord = {
  key: string; label: string; section: Section; group: string; prior: Row; items: Item[]
}

const fields = ["txval", "iamt", "camt", "samt", "csamt"] as const
const ref = /^[a-z0-9][a-z0-9/-]{0,15}$/i
const period = /^(0[1-9]|1[0-2])20\d\d$/
const gstinPattern = /^\d{2}[A-Z0-9]{13}$/
const state = /^\d{2}$/

function row(value: unknown): Row {
  if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error("Expected a JSON record.")
  return value as Row
}

function rows(value: unknown): Row[] {
  if (value === undefined) return []
  if (!Array.isArray(value)) throw new Error("Expected a JSON list.")
  return value.map(row)
}

function code(value: unknown, pattern: RegExp, label: string): string {
  if (typeof value !== "string" || !pattern.test(value)) throw new Error(`Check the ${label}.`)
  return value
}

function units(value: unknown, scale: number, label: string): number {
  if (typeof value !== "number" || !Number.isFinite(value)) throw new Error(`Enter a number for ${label}.`)
  const scaled = value * scale
  const exact = Math.round(scaled)
  if (Math.abs(exact) > 9_999_999_999_999 || Math.abs(scaled - exact) > 0.002) {
    throw new Error(`Check the amount and precision for ${label}.`)
  }
  return exact
}

function item(value: Row): Item {
  const rt = units(value.rt, 100, "GST rate") / 100
  if (rt <= 0 || rt > 100) throw new Error("An amendment item needs a taxable GST rate.")
  return { rt, txval: units(value.txval, 100, "taxable value") / 100,
    iamt: units(value.iamt ?? 0, 100, "IGST") / 100,
    camt: units(value.camt ?? 0, 100, "CGST") / 100,
    samt: units(value.samt ?? 0, 100, "SGST or UTGST") / 100,
    csamt: units(value.csamt ?? 0, 100, "cess") / 100 }
}

function date(value: unknown, label: string): string {
  const text = code(value, /^\d{2}-\d{2}-20\d{2}$/, label)
  const [day, month, year] = text.split("-")
  const parsed = new Date(`${year}-${month}-${day}T00:00:00Z`)
  if (!Number.isFinite(+parsed) || parsed.toISOString().slice(0, 10) !== `${year}-${month}-${day}`) {
    throw new Error(`Check the ${label}.`)
  }
  return text
}

function basicHeader(section: Section, value: Row): Row {
  if (section === "b2csa") return {}
  const note = section === "cdnra" || section === "cdnura"
  const numberKey = note ? "nt_num" : "inum"
  const dateKey = note ? "nt_dt" : "idt"
  const val = units(value.val, 100, "document value") / 100
  if (val < 0) throw new Error("Document value must be nonnegative.")
  return { [numberKey]: code(value[numberKey], ref, "document number"),
    [dateKey]: date(value[dateKey], "document date"), val }
}

export function readFiledReturn(text: string, gstin: string, month: string) {
  const source = row(JSON.parse(text))
  const fp = code(source.fp, period, "original filing period")
  if (!gstin || source.gstin !== gstin) throw new Error("Select a filed return for the active GSTIN.")
  if (fp.slice(2) + fp.slice(0, 2) >= month.replace("-", "")) {
    throw new Error("Choose an originally filed month before the selected correction month.")
  }
  const records = new Map<string, AmendmentRecord>()
  function push(section: Section, group: string, prior: Row, items: Item[]) {
    const identity = prior.inum ?? prior.nt_num ?? prior.sply_ty
    const key = JSON.stringify([section, group, identity])
    const previous = records.get(key)
    if (previous && section !== "b2csa") throw new Error("The filed return contains a duplicate document.")
    if (previous) { previous.items.push(...items); return }
    const kind = { b2ba: "B2B invoice", b2cla: "Large B2C invoice", cdnra: "Registered credit note",
      cdnura: "Large B2C credit note", b2csa: "Small B2C totals" }[section]
    records.set(key, { key, section, label: `${kind} · ${section === "b2csa" ? group : identity}`, group, prior, items })
  }
  for (const [sourceKey, target, groupedBy, children] of [
    ["b2b", "b2ba", "ctin", "inv"], ["b2cl", "b2cla", "pos", "inv"], ["cdnr", "cdnra", "ctin", "nt"],
  ] as const) {
    for (const group of rows(source[sourceKey])) {
      const party = code(group[groupedBy], groupedBy === "pos" ? state : gstinPattern, "recipient or place of supply")
      for (const entry of rows(group[children])) {
        if (groupedBy === "ctin" && (entry.inv_typ !== "R" || entry.rchrg !== "N")) continue
        if (target === "cdnra" && entry.ntty !== "C") continue
        if (entry.diff_percent || entry.etin || entry.estin || entry.esup) continue
        const header = basicHeader(target, entry)
        if (groupedBy === "ctin") Object.assign(header, { pos: code(entry.pos, state, "place of supply"), inv_typ: "R", rchrg: "N" })
        if (target === "cdnra") header.ntty = "C"
        push(target, party, header, rows(entry.itms).map(value => item(row(value.itm_det))))
      }
    }
  }
  for (const note of rows(source.cdnur)) {
    if (note.typ !== "B2CL" || note.ntty !== "C" || note.diff_percent) continue
    const pos = code(note.pos, state, "place of supply")
    push("cdnura", pos, { ...basicHeader("cdnura", note), pos, typ: "B2CL", ntty: "C" },
      rows(note.itms).map(value => item(row(value.itm_det))))
  }
  for (const entry of rows(source.b2cs)) {
    if (entry.typ !== "OE" || entry.etin || entry.diff_percent) continue
    const pos = code(entry.pos, state, "place of supply")
    const supply = code(entry.sply_ty, /^(INTRA|INTER)$/, "supply type")
    push("b2csa", pos, { pos, typ: "OE", sply_ty: supply, omon: fp }, [item(entry)])
  }
  return { fp, records: [...records.values()] }
}

function totals(items: Item[]) {
  const values = new Map<number, number[]>()
  for (const entry of items) {
    const totals = values.get(entry.rt) ?? fields.map(() => 0)
    fields.forEach((field, index) => { totals[index] += units(entry[field], 100, field) })
    values.set(entry.rt, totals)
  }
  return values
}

export type Amendment = {
  source: AmendmentRecord; originalPeriod: string; revised: Row; items: Item[]; hsn: HsnRow[]
}

export function reviewAmendment(source: AmendmentRecord, originalPeriod: string, edited: string, hsnText: string): Amendment {
  const input = row(JSON.parse(edited))
  const revised = { ...source.prior, ...basicHeader(source.section, input) }
  const items = rows(input.items).map(item)
  if (!items.length || new Set(items.map(entry => entry.rt)).size !== items.length) {
    throw new Error("Enter one replacement item per GST rate.")
  }
  if (source.section !== "b2csa" && items.some(entry => fields.some(field => entry[field] < 0))) {
    throw new Error("Invoice and credit-note amounts must be nonnegative.")
  }
  const interstate = source.section === "b2cla" || source.section === "cdnura" || source.prior.sply_ty === "INTER"
  if (interstate && items.some(entry => entry.camt || entry.samt)) throw new Error("Interstate records use IGST.")
  if (source.prior.sply_ty === "INTRA" && items.some(entry => entry.iamt)) throw new Error("Intrastate records use central and state or UT GST.")
  if (source.section !== "b2csa") {
    const amount = items.reduce((sum, entry) => sum + fields.reduce((line, field) => line + units(entry[field], 100, field), 0), 0)
    if (units(revised.val, 100, "document value") < amount) throw new Error("Document value is below the taxable value plus GST.")
    const d = String(revised.idt ?? revised.nt_dt)
    const old = String(source.prior.idt ?? source.prior.nt_dt)
    if (d.slice(3) !== old.slice(3)) throw new Error("Use a revised date in the same original document month.")
  }
  const before = totals(source.items)
  const after = totals(items)
  const hsn = rows(JSON.parse(hsnText || "[]")).map(entry => ({
    ...item(entry), hsn_sc: code(entry.hsn_sc, /^\d{4,8}$/, "HSN/SAC"),
    uqc: code(entry.uqc, /^[A-Z]{2,6}$/, "UQC"), qty: units(entry.qty, 1000, "quantity difference") / 1000,
  }))
  const delta = totals(hsn)
  const sign = source.section === "cdnra" || source.section === "cdnura" ? -1 : 1
  let changed = JSON.stringify(revised) !== JSON.stringify(source.prior)
  for (const rate of new Set([...before.keys(), ...after.keys(), ...delta.keys()])) {
    for (const index of fields.keys()) {
      const difference = (after.get(rate)?.[index] ?? 0) - (before.get(rate)?.[index] ?? 0)
      if (difference) changed = true
      if (difference * sign !== (delta.get(rate)?.[index] ?? 0)) {
        throw new Error(`Table 12 adjustments must equal the signed difference for ${rate}% GST.`)
      }
    }
  }
  if (!changed && !hsn.some(entry => entry.qty !== 0)) throw new Error("Enter a correction before adding this amendment.")
  return { source, originalPeriod, revised, items, hsn }
}

export function amendmentDraft(record: AmendmentRecord) {
  return JSON.stringify({ ...record.prior, items: record.items }, null, 2)
}

function hsnKey(entry: Row) { return JSON.stringify([entry.hsn_sc, entry.uqc, entry.rt]) }

export function exportAmendments(current: string | null, amendments: Amendment[], gstin: string, month: string) {
  if (!amendments.length) throw new Error("Add at least one amendment.")
  const fp = month.slice(5) + month.slice(0, 4)
  const payload: Row = current ? row(JSON.parse(current)) : { gstin, fp, version: "GST3.2.2", hash: "hash" }
  if (payload.gstin !== gstin || payload.fp !== fp) throw new Error("The current preview does not match the selected company and month.")
  const hsn = payload.hsn ? row(payload.hsn) : {}
  const groups = new Map<HsnGroup, Map<string, Row>>()
  const split = month >= "2025-05"
  for (const amendment of amendments) {
    const { source, originalPeriod, revised, items } = amendment
    const note = source.section === "cdnra" || source.section === "cdnura"
    const large = source.section === "b2cla"
    const section = rows(payload[source.section])
    if (source.section === "b2csa") {
      section.push({ ...revised, itms: items.map(entry => ({ ...entry })) })
    } else {
      const entry = { ...revised, ...(note
        ? { ont_num: source.prior.nt_num, ont_dt: source.prior.nt_dt }
        : { oinum: source.prior.inum, oidt: source.prior.idt }),
        itms: items.map(({ camt, samt, ...rest }, index) => ({
          num: index + 1, itm_det: large ? rest : { ...rest, camt, samt },
        })) }
      if (source.section === "cdnura") section.push(entry)
      else {
        const groupKey = large ? "pos" : "ctin"
        const entries = note ? "nt" : "inv"
        let group = section.find(value => value[groupKey] === source.group)
        if (!group) { group = { [groupKey]: source.group }; section.push(group) }
        group[entries] = [...rows(group[entries]), entry]
      }
    }
    payload[source.section] = section
    const group: HsnGroup = !split ? "data" : source.section === "b2ba" || source.section === "cdnra" ? "hsn_b2b" : "hsn_b2c"
    if (!groups.has(group)) groups.set(group, new Map(rows(hsn[group]).map(entry => [hsnKey(entry), entry])))
    const grouped = groups.get(group)!
    for (const change of amendment.hsn) {
      const key = hsnKey(change)
      const entry = grouped.get(key) ?? { hsn_sc: change.hsn_sc, uqc: change.uqc, rt: change.rt, desc: "" }
      for (const field of [...fields, "qty"] as const) {
        const scale = field === "qty" ? 1000 : 100
        entry[field] = (units(entry[field] ?? 0, scale, field) + units(change[field], scale, field)) / scale
      }
      grouped.set(key, entry)
    }
    if (source.section === "b2csa" && source.prior.omon !== originalPeriod) throw new Error("The original B2C month changed.")
  }
  for (const [group, entries] of groups) {
    if (entries.size) hsn[group] = [...entries.values()].map((entry, index) => ({ ...entry, num: index + 1 }))
  }
  if (Object.keys(hsn).length) payload.hsn = hsn
  return JSON.stringify(payload, null, 2)
}

import { createHash } from "node:crypto"
import { strFromU8, unzipSync } from "fflate"
import { read } from "xlsx"
import { expect, test } from "vitest"
import { buildAuditorPack, type AuditorPackData } from "./auditor-pack"

test("includes a preview only when available and verifies every payload against the manifest", async () => {
  const amounts = { netPaise: 0, cgstPaise: 0, sgstPaise: 0, utgstPaise: 0, igstPaise: 0 }
  const book = { rows: [] }
  const filingPeriod = { from: "2026-09-01", filingMonth: "2026-09-01", lockedMonths: 0, months: 1, record: null }
  const data: AuditorPackData = {
    company: { name: "Example", legalName: "Example", address: null, gstin: "27AAPFU0939F1ZV" },
    from: "2026-09-01", through: "2026-09-30", generatedAt: "2026-10-01T04:30:00.000Z",
    appVersion: "0.1.0", register: [], invoices: [], auditLog: [],
    preflight: { month: "2026-09-01", documentsReviewed: 0, splitB2bB2c: true, portalExportAvailable: false,
      books: amounts, journal: amounts, difference: amounts, issues: [], hsnPreview: [] },
    trialBalance: book, profitAndLoss: book, balanceSheet: book, cash: book, bank: book,
    gstr3b: null, gstr1Filing: filingPeriod, gstr3bFiling: filingPeriod, gstr2bPurchases: null, supplierCredits: [],
  }
  for (const previewJson of [null, '{"fp":"092026","doc_issue":{"doc_det":[]}}']) {
    const report = { ...data, preflight: { ...data.preflight, previewJson } }
    const bundle = await buildAuditorPack(report, () => {})
    const entries = unzipSync(bundle.bytes)
    const { files, gstr1, gstin, appVersion, generatedAt } = JSON.parse(strFromU8(entries["manifest.json"]))
    expect(gstin).toBe(data.company.gstin)
    expect(appVersion).toBe(data.appVersion)
    expect(generatedAt).toBe(data.generatedAt)
    expect(gstr1.status).toBe(previewJson ? "preview" : "unavailable")
    expect(Object.keys(entries).sort()).toEqual(["manifest.json", ...files.map(({ path }: { path: string }) => path)].sort())
    for (const entry of files) {
      expect(entry.bytes).toBe(entries[entry.path].byteLength)
      expect(entry.sha256).toBe(createHash("sha256").update(entries[entry.path]).digest("hex"))
    }
    if (previewJson) expect(strFromU8(entries[gstr1.path])).toBe(previewJson)
    else expect(entries["gst/gstr1-preview.json"]).toBeUndefined()
    const register = read(entries["reports/sales-register.xlsx"])
    expect(register.Sheets.Report.A1.v).toBe("Date")
    expect(entries["reports/supplier-credit-note-register.xlsx"]).toBeDefined()
    expect(entries["gst/gstr-3b-working-report.xlsx"]).toBeUndefined()
    expect(entries["gst/filing-records.xlsx"]).toBeUndefined()
    expect(entries["gst/gstr2b-reconciliation.xlsx"]).toBeUndefined()
    expect(JSON.parse(strFromU8(entries["audit/audit-log.json"]))).toEqual([])
  }
})

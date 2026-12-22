import { randomBytes } from "node:crypto"
import { execFileSync } from "node:child_process"
import { existsSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { dirname, join } from "node:path"
import { auditPilotSnapshot } from "./owner-pilot-check.mjs"

const path = process.env.LEDGERLIT_OWNER_DATABASE
if (process.env.LEDGERLIT_OWNER_PILOT !== "1" || !path) throw new Error("Sample seeding is available only in the pilot service.")
const directory = dirname(path)
const pilotRoot = dirname(directory)
const passwordFile = join(pilotRoot, "owner-password")
const baselineFile = join(directory, "baseline.json")
if (existsSync(path)) {
  if (!existsSync(passwordFile) || !existsSync(baselineFile)) throw new Error("The pilot workspace is missing its original password or baseline.")
  auditPilotSnapshot(path)
} else {
  if (existsSync(directory)) throw new Error("The pilot workspace database is missing. Restore the pilot volume before starting.")
  if (!existsSync(passwordFile)) writeFileSync(passwordFile, randomBytes(24).toString("hex") + "\n", { mode: 0o600, flag: "wx" })
  const password = readFileSync(passwordFile, "utf8").trim()
  if (!/^[a-f0-9]{48}$/.test(password)) throw new Error("The generated pilot password file is invalid.")
  const folder = mkdtempSync(join(tmpdir(), "ledgerlit-owner-pilot-"))
  const pending = mkdtempSync(join(pilotRoot, ".seed-"))
  const fixture = join(folder, "fixture")
  const stagedDatabase = join(pending, "company.sqlite3")
  try {
    execFileSync(process.env.LEDGERLIT_PILOT_SAMPLE_ENGINE ?? "/usr/local/bin/ledgerlit-sample-books", [fixture], {
      env: { ...process.env, LEDGERLIT_SAMPLE_OWNER_PASSWORD: password },
    })
    const review = JSON.parse(execFileSync(process.env.LEDGERLIT_PILOT_STAGE_ENGINE ?? "/usr/local/bin/ledgerlit-stage-books",
      [join(fixture, "Original Demo Books.ledgerlit-backup"), stagedDatabase], { encoding: "utf8" }))
    const baseline = auditPilotSnapshot(stagedDatabase)
    if (review.invoiceCount !== baseline.invoices.length || review.stockValuePaise !== baseline.stock.reduce((sum, row) => sum + row.paise, 0)) {
      throw new Error("The staged pilot books differ from the migration check.")
    }
    writeFileSync(join(pending, "baseline.json"), JSON.stringify(baseline), { mode: 0o600, flag: "wx" })
    renameSync(pending, directory)
    console.log(`Restored and verified ${review.invoiceCount} sample invoices across ${review.verifiedTables} tables.`)
  } finally {
    rmSync(folder, { recursive: true, force: true })
    rmSync(pending, { recursive: true, force: true })
  }
}

await import("./owner-server.mjs")

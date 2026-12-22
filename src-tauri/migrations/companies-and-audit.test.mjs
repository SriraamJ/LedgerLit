import { randomUUID } from "node:crypto"
import { readFileSync } from "node:fs"
import { DatabaseSync } from "node:sqlite"
import { afterEach, beforeEach, describe, expect, it } from "vitest"

const migration = readFileSync(new URL("./0001_companies_and_audit.sql", import.meta.url), "utf8")
const time = "2026-11-24T12:00:00Z"
const device = randomUUID()
let db
let company
let owner

function createCompany(name) {
  const id = randomUUID()
  db.prepare(`INSERT INTO companies
    (id, legal_name, state_code, address_json, created_at, updated_at, device_id)
    VALUES (?, ?, '33', '{}', ?, ?, ?)`).run(id, name, time, time, device)
  return id
}

function createOwner(companyId) {
  const id = randomUUID()
  db.prepare(`INSERT INTO company_users
    (id, company_id, display_name, role, credential_hash, created_at, updated_at, device_id)
    VALUES (?, ?, 'Owner', 'owner', 'test-hash', ?, ?, ?)`).run(id, companyId, time, time, device)
  return id
}

function createFinancialYear(startsOn, endsBefore, companyId = company) {
  db.prepare(`INSERT INTO financial_years
    (id, company_id, starts_on, ends_before, created_at, updated_at, device_id)
    VALUES (?, ?, ?, ?, ?, ?, ?)`).run(randomUUID(), companyId, startsOn, endsBefore, time, time, device)
}

function insertPeriod(month, companyId = company, id = randomUUID(), replace = false) {
  db.prepare(`INSERT ${replace ? "OR REPLACE" : ""} INTO filing_periods
    (id, company_id, starts_on, created_at, updated_at, device_id)
    VALUES (?, ?, ?, ?, ?, ?)`).run(id, companyId, month, time, time, device)
  return id
}

function insertAudit({ id = randomUUID(), user = owner, action = "create",
  reason = null, newValues = "{}", replace = false } = {}) {
  db.prepare(`INSERT ${replace ? "OR REPLACE" : ""} INTO audit_events
    (id, company_id, actor_user_id, action, entity_type, entity_id,
     new_values_json, reason, created_at, updated_at, device_id)
    VALUES (?, ?, ?, ?, 'company', ?, ?, ?, ?, ?, ?)`)
    .run(id, company, user, action, company, newValues, reason, time, time, device)
  return id
}

beforeEach(() => {
  db = new DatabaseSync(":memory:", { enableForeignKeyConstraints: true })
  db.exec(migration)
  company = createCompany("Test company")
  owner = createOwner(company)
})

afterEach(() => db.close())

describe("company and audit migration", () => {
  it("allows adjacent and company-specific financial years while preventing overlap", () => {
    createFinancialYear("2017-04-01", "2018-04-01")
    createFinancialYear("2018-04-01", "2019-04-01")
    expect(() => createFinancialYear("2018-01-01", "2019-01-01"))
      .toThrow("Financial years must not overlap")
    createFinancialYear("2018-01-01", "2019-01-01", createCompany("Other company"))
    expect(() => db.exec("UPDATE financial_years SET starts_on = '2017-10-01', ends_before = '2018-10-01' WHERE starts_on = '2018-04-01'"))
      .toThrow("Financial years must not overlap")
  })

  it("retains a historical filing period and requires export before filing", () => {
    const period = insertPeriod("2017-07-01")
    expect(() => insertPeriod("2017-07-10")).toThrow()
    expect(() => db.prepare("UPDATE filing_periods SET gstr1_filed_at = ? WHERE id = ?")
      .run(time, period)).toThrow()
    db.prepare("UPDATE filing_periods SET gstr1_exported_at = ? WHERE id = ?").run(time, period)
    expect(() => db.prepare("UPDATE filing_periods SET gstr1_filed_at = ? WHERE id = ?")
      .run(time, period)).toThrow("requires locking")
    db.prepare("UPDATE filing_periods SET gstr1_exported_at = ?, gstr1_filed_at = ?, locked_at = ? WHERE id = ?")
      .run(time, time, time, period)
    expect(db.prepare("SELECT locked_at FROM filing_periods WHERE id = ?").get(period).locked_at)
      .toBe(time)
    expect(() => db.prepare("DELETE FROM filing_periods WHERE id = ?").run(period)).toThrow("retained")
    expect(() => insertPeriod("2017-07-01", company, randomUUID(), true)).toThrow("already exists")
  })

  it("keeps taxpayer history by effective date", () => {
    const add = db.prepare(`INSERT INTO taxpayer_registrations
      (id, company_id, effective_on, taxpayer_type, created_at, updated_at, device_id)
      VALUES (?, ?, ?, ?, ?, ?, ?)`)
    add.run(randomUUID(), company, "2017-07-01", "composition", time, time, device)
    add.run(randomUUID(), company, "2021-04-01", "regular", time, time, device)
    expect(() => add.run(randomUUID(), company, "2021-02-30", "regular", time, time, device))
      .toThrow()
    const lookup = db.prepare(`SELECT taxpayer_type FROM taxpayer_registrations
      WHERE company_id = ? AND deleted_at IS NULL AND effective_on <= ?
      ORDER BY effective_on DESC LIMIT 1`)
    expect(lookup.get(company, "2021-03-31").taxpayer_type).toBe("composition")
    expect(lookup.get(company, "2021-04-01").taxpayer_type).toBe("regular")
  })

  it("rejects an audit actor from another company and requires an unlock reason", () => {
    const otherOwner = createOwner(createCompany("Other company"))
    expect(() => insertAudit({ user: otherOwner })).toThrow("FOREIGN KEY")
    expect(() => insertAudit({ action: "unlock", reason: "  " })).toThrow()
    expect(() => insertAudit({ action: "unlock", reason: "Correct posting date" })).not.toThrow()
  })

  it("allows only appends and rejects malformed audit JSON", () => {
    db.exec("PRAGMA recursive_triggers = OFF")
    const id = insertAudit()
    expect(() => insertAudit({ newValues: "{" })).toThrow()
    expect(() => insertAudit({ id, replace: true })).toThrow("append-only")
    expect(() => db.prepare("UPDATE audit_events SET reason = 'Changed' WHERE id = ?").run(id))
      .toThrow("append-only")
    expect(() => db.prepare("DELETE FROM audit_events WHERE id = ?").run(id)).toThrow("append-only")
    expect(db.prepare("SELECT count(*) AS count FROM audit_events").get().count).toBe(1)
  })
})

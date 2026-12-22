import assert from "node:assert/strict"
import { createHash } from "node:crypto"
import { readFile } from "node:fs/promises"
import { DatabaseSync } from "node:sqlite"
import { setTimeout as delay } from "node:timers/promises"
import { chromium } from "@playwright/test"

const origin = new URL(process.env.LEDGERLIT_OWNER_ORIGIN)
const password = process.env.LEDGERLIT_TEST_LOCAL_PASSWORD
const original = process.env.LEDGERLIT_TEST_ORIGINAL_BOOKS
const staged = process.env.LEDGERLIT_OWNER_DATABASE
assert(origin.hostname === "127.0.0.1" && password && original && staged && staged !== original)
const hash = async () => createHash("sha256").update(await readFile(original)).digest("hex")
const originalHash = await hash()
const api = (path, token, body) => fetch(new URL(path, origin), {
  method: body === undefined ? "GET" : "POST", headers: {
    ...(token ? { Authorization: `Bearer ${token}` } : {}), ...(body === undefined ? {} : { "Content-Type": "application/json" }),
  }, body: body === undefined ? undefined : JSON.stringify(body),
})
const workspace = async token => {
  const response = await api("/api/owner/workspace", token)
  assert.equal(response.status, 200)
  return response.json()
}
const account = (snapshot, code) => snapshot.accounts.find(row => row.accountCode === code)?.netPaise ?? 0
const inspect = (path, operation) => {
  const db = new DatabaseSync(path, { readOnly: true })
  try { return operation(db) } finally { db.close() }
}

assert.equal((await api("/api/owner/workspace")).status, 401)
assert.equal((await api("/api/owner/session", null, { password: "invalid-fixture-password" })).status, 401)
const rejectedOrigin = await fetch(new URL("/api/owner/session", origin), { method: "OPTIONS", headers: { Origin: "https://unrelated.example" } })
assert.equal(rejectedOrigin.status, 403)
const login = await api("/api/owner/session", null, { password })
assert.equal(login.status, 200)
const { token } = await login.json()
const baseline = await workspace(token)
const invoiceRows = db => db.prepare("SELECT id,invoice_number AS reference,total_paise AS total FROM sales_invoices WHERE deleted_at IS NULL ORDER BY id").all()
const stockRows = db => db.prepare("SELECT product_id,location_id,remaining_milli,remaining_value_paise FROM stock_lots ORDER BY id").all()
const balances = db => db.prepare(`SELECT account_code AS accountCode,sum(debit_paise-credit_paise) AS netPaise FROM journal_lines
  WHERE deleted_at IS NULL AND posting_date<=date('now','+330 minutes') GROUP BY account_code ORDER BY account_code`).all().map(row => ({ ...row }))
assert.deepEqual(inspect(staged, invoiceRows), inspect(original, invoiceRows))
assert.deepEqual(inspect(staged, stockRows), inspect(original, stockRows))
assert.deepEqual(baseline.accounts, inspect(original, balances))
assert.equal(baseline.documents.filter(entry => entry.kind === "invoice").length, inspect(original, invoiceRows).length)

const cdp = "http://127.0.0.1:4204"
for (let remaining = 30; remaining > 0; remaining--) {
  try { if ((await (await fetch(cdp + "/json/list")).json()).length) break } catch { /* Wait for the isolated Windows preview. */ }
  await delay(500)
}
const windows = await chromium.connectOverCDP(cdp, { timeout: 5000 })
const browser = await chromium.launch({ channel: "msedge", headless: true })
try {
  const desktop = windows.contexts()[0].pages().find(page => page.url().includes("tauri.localhost")) ?? windows.contexts()[0].pages()[0]
  const mobile = await browser.newPage({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true })
  await mobile.goto(origin.href)
  desktop.setDefaultTimeout(16000)
  mobile.setDefaultTimeout(16000)
  await desktop.locator('select[name="userId"]').selectOption({ label: "Demo Owner · owner" })
  await desktop.getByLabel("Password or PIN").fill(password)
  await desktop.getByRole("button", { name: "Sign in", exact: true }).click()
  const online = desktop.getByRole("button", { name: "Online workspace", exact: true })
  const localBooks = () => desktop.evaluate(async () => {
    const invoke = window.__TAURI_INTERNALS__.invoke
    return {
      workspace: await invoke("get_workspace"),
      register: await invoke("get_register", { from: "2026-01-01", through: "2026-12-31" }),
    }
  })
  await online.waitFor()
  const localBefore = await localBooks()
  await online.click()
  for (const page of [desktop, mobile]) {
    await page.getByLabel("Owner password").fill(password)
    await page.getByRole("button", { name: "Sign in", exact: true }).click()
    await page.getByRole("heading", { name: "Sales workspace" }).waitFor()
    await page.getByRole("button", { name: "Sales invoices", exact: true }).click()
    await page.getByRole("button", { name: /DEMO-S\/000007/ }).waitFor()
    await page.getByRole("button", { name: "Quotations", exact: true }).click()
  }

  const customer = baseline.customers.find(entry => entry.name === "Demo - Counter Customer")
  const item = baseline.items.find(entry => entry.name === "Demo - Hex Bolt Kit")
  const series = baseline.series.find(entry => entry.prefix === "DEMO-S")
  assert(customer && item && series && item.stockMilli >= 2000)
  const select = label => mobile.locator(`label.field:has(> span:text-is("${label}")) select`)
  await mobile.getByRole("button", { name: "New quotation", exact: true }).click()
  await select("Customer").selectOption(customer.id)
  await select("Product 1").selectOption(item.id)
  const quoteRequest = mobile.waitForRequest(request => request.url().endsWith("/api/owner/documents") && request.method() === "POST")
  await mobile.getByRole("button", { name: "Save quotation", exact: true }).click()
  const quote = mobile.getByRole("heading", { name: /^Quotation QT\// })
  await quote.waitFor()
  const quoteNumber = (await quote.innerText()).replace("Quotation ", "")
  assert.equal((await api("/api/owner/documents", token, (await quoteRequest).postDataJSON())).status, 201)
  const quoted = await workspace(token)
  assert.deepEqual(quoted.items, baseline.items)
  assert.deepEqual(quoted.accounts, baseline.accounts)
  assert.equal(quoted.documents.filter(entry => entry.reference === quoteNumber).length, 1)

  await desktop.getByRole("button", { name: new RegExp(quoteNumber) }).click()
  await desktop.getByRole("button", { name: "Mark sent", exact: true }).click()
  await desktop.getByRole("button", { name: "Mark accepted", exact: true }).click()
  await desktop.locator('label.field:has(> span:text-is("Invoice series")) select').selectOption(series.id)
  const postedRequest = desktop.waitForRequest(request => request.url().endsWith("/api/owner/documents") && request.method() === "POST")
  const postedResponse = desktop.waitForResponse(response => response.url().endsWith("/api/owner/documents") && response.request().method() === "POST")
  await desktop.getByRole("button", { name: "Convert to invoice", exact: true }).click()
  const response = await postedResponse
  assert.equal(response.status(), 201, await response.text())
  const invoice = desktop.getByRole("heading", { name: /^Sales invoice DEMO-S\// })
  await invoice.waitFor()
  const invoiceNumber = (await invoice.innerText()).replace("Sales invoice ", "")
  assert.equal(invoiceNumber, "DEMO-S/000008")
  await mobile.getByText(`Converted to ${invoiceNumber}`, { exact: true }).waitFor()
  await mobile.getByRole("button", { name: "Sales invoices", exact: true }).click()
  await mobile.getByRole("button", { name: new RegExp(invoiceNumber) }).click()
  await mobile.getByRole("heading", { name: `Sales invoice ${invoiceNumber}`, exact: true }).waitFor()
  const posted = await workspace(token)
  assert.equal((await api("/api/owner/documents", token, (await postedRequest).postDataJSON())).status, 201)
  assert.deepEqual(await workspace(token), posted)
  const entry = posted.documents.find(row => row.reference === invoiceNumber)
  const after = posted.items.find(row => row.id === item.id)
  assert.equal(after.onHandMilli, item.onHandMilli - 1000)
  assert.equal(after.stockMilli, item.stockMilli - 1000)
  assert.equal(account(posted, "trade_receivables") - account(baseline, "trade_receivables"), entry.totals.amountDuePaise)
  assert.equal(account(baseline, "inventory") - account(posted, "inventory"), item.stockValuePaise - after.stockValuePaise)
  assert.equal(posted.accounts.reduce((net, row) => net + row.netPaise, 0), 0)
  assert.deepEqual(posted.accounts, inspect(staged, balances))
  for (const page of [desktop, mobile]) {
    await page.getByText("Stock and account balances", { exact: true }).click()
    const stock = page.locator("details dl > div").filter({ has: page.getByText(item.name, { exact: true }) })
    await stock.getByText(new RegExp(`${new Intl.NumberFormat("en-IN", { maximumFractionDigits: 3 }).format(after.onHandMilli / 1000)} on hand`)).waitFor()
  }

  await mobile.getByRole("button", { name: "New invoice", exact: true }).click()
  await select("Invoice series").selectOption(series.id)
  await select("Customer").selectOption(customer.id)
  await select("Product 1").selectOption(item.id)
  await mobile.getByRole("button", { name: "Post invoice", exact: true }).click()
  await mobile.getByRole("heading", { name: "Sales invoice DEMO-S/000009", exact: true }).waitFor()
  await desktop.getByRole("button", { name: /DEMO-S\/000009/ }).waitFor()
  const direct = await workspace(token)
  const directInvoice = direct.documents.find(row => row.reference === "DEMO-S/000009")
  assert.equal(direct.items.find(row => row.id === item.id).onHandMilli, item.onHandMilli - 2000)
  assert.equal(account(direct, "trade_receivables") - account(posted, "trade_receivables"), directInvoice.totals.amountDuePaise)
  assert.deepEqual(direct.accounts, inspect(staged, balances))
  assert.equal(await hash(), originalHash)
  await desktop.getByRole("button", { name: "Back to local books", exact: true }).click()
  await online.waitFor()
  assert.deepEqual(await localBooks(), localBefore)
  assert.equal((await api("/api/owner/sign-out", token, {})).status, 200)
  assert.equal((await api("/api/owner/workspace", token)).status, 401)
  console.log("Private owner access, migration parity, Windows-to-phone sync, retry safety, source books, and balancing journal verified.")
} finally {
  await browser.close().catch(() => {})
  await windows.close().catch(() => {})
}

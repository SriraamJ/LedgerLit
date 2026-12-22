import assert from "node:assert/strict"
import { setTimeout as delay } from "node:timers/promises"
import { chromium } from "@playwright/test"

const origin = process.env.LEDGERLIT_TEST_ORIGIN ?? "http://127.0.0.1:1421"
assert.equal(new URL(origin).hostname, "127.0.0.1", "Run against a disposable localhost demo.")
const token = process.env.LEDGERLIT_DEMO_TOKEN
assert(token)
const endpoint = "http://127.0.0.1:4203"
for (let remaining = 30; remaining > 0; remaining--) {
  try {
    const response = await fetch(endpoint + "/json/list")
    if (response.ok && (await response.json()).length) break
  } catch { /* Wait for the isolated Windows preview. */ }
  await delay(500)
}
const windows = await chromium.connectOverCDP(endpoint, { timeout: 5000 })
const browser = await chromium.launch({ channel: "msedge", headless: true })
try {
  const native = windows.contexts()[0].pages().find(page => page.url().includes("tauri.localhost")) ?? windows.contexts()[0].pages()[0]
  const mobile = await browser.newPage({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true })
  await mobile.goto(origin)
  for (const page of [native, mobile]) {
    page.setDefaultTimeout(12000)
    await page.getByLabel("Demo access code").fill(token)
    await page.getByRole("button", { name: "Open demo books", exact: true }).click()
    await page.getByRole("heading", { name: "Sales workspace" }).waitFor()
  }
  assert(await mobile.evaluate(() => document.querySelector(".online-demo").scrollWidth <= window.innerWidth))
  const select = label => mobile.locator(`label.field:has(> span:text-is("${label}")) select`)
  await mobile.getByRole("button", { name: "New quotation", exact: true }).click()
  await select("Customer").selectOption("harbor")
  await select("Product 1").selectOption("spanner")
  await mobile.getByRole("button", { name: "Save quotation", exact: true }).click()
  const quote = mobile.getByRole("heading", { name: /^Quotation DEMO-Q-/ })
  const quoteNumber = (await quote.innerText()).replace("Quotation ", "")
  const quoteInWindows = native.getByRole("button", { name: new RegExp(quoteNumber) })
  await quoteInWindows.waitFor()
  await quoteInWindows.click()
  await native.getByRole("button", { name: "Convert to invoice", exact: true }).click()
  const invoice = native.getByRole("heading", { name: /^Sales invoice DEMO-S-/ })
  const invoiceNumber = (await invoice.innerText()).replace("Sales invoice ", "")
  await mobile.getByText(`Converted to ${invoiceNumber}`, { exact: true }).waitFor()
  await mobile.getByRole("button", { name: "Sales invoices", exact: true }).click()
  await mobile.getByRole("button", { name: new RegExp(invoiceNumber) }).waitFor()
  console.log("The mobile-sized browser created a quotation, Windows picked it up automatically, and the converted invoice appeared back on mobile.")
} finally {
  await browser.close().catch(() => {})
  await windows.close().catch(() => {})
}

import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { dirname, join } from "node:path"
import { DatabaseSync } from "node:sqlite"
import { pathToFileURL } from "node:url"

const stockKey = (product, location) => JSON.stringify([product, location])
const stockMap = rows => new Map(rows.map(row => [stockKey(row.product, row.location), [row.milli, row.paise]]))
const accountMap = rows => new Map(rows.map(row => [row.account, row.paise]))
const total = (rows, field) => rows.reduce((sum, row) => sum + row[field], 0)
const entries = map => [...map].filter(([, values]) => Array.isArray(values) ? values.some(Boolean) : values !== 0).sort(([a], [b]) => a.localeCompare(b))

export function auditPilotSnapshot(path) {
  const books = new DatabaseSync(path, { readOnly: true })
  try {
    const workspace = books.prepare("SELECT id,legal_name FROM companies WHERE deleted_at IS NULL").all()
    assert.equal(workspace.length, 1, "A rehearsal database must contain one company.")
    assert.equal(workspace[0].legal_name, "DEMO - Indigo Workshop Supplies", "Use synthetic pilot books only.")
    const company = workspace[0].id
    const invoices = books.prepare(`SELECT id,invoice_number AS reference,invoice_date AS date,total_paise AS totalPaise,tax_paise AS taxPaise
      FROM sales_invoices WHERE company_id=? AND deleted_at IS NULL ORDER BY id`).all(company)
    const stock = books.prepare(`SELECT product_id AS product,location_id AS location,sum(remaining_milli) AS milli,sum(remaining_value_paise) AS paise
      FROM stock_lots WHERE company_id=? AND deleted_at IS NULL GROUP BY product_id,location_id ORDER BY product_id,location_id`).all(company)
    const accounts = books.prepare(`SELECT account_code AS account,sum(debit_paise-credit_paise) AS paise
      FROM journal_lines WHERE company_id=? AND deleted_at IS NULL GROUP BY account_code ORDER BY account_code`).all(company)
    const products = books.prepare(`SELECT id,name FROM products WHERE company_id=? AND deleted_at IS NULL ORDER BY name,id`).all(company)
    const quotations = books.prepare(`SELECT id,invoice_id AS invoiceId,json_extract(snapshot,'$.reference') AS reference
      FROM quotations WHERE company_id=? ORDER BY id`).all(company)
    const posting = books.prepare(`SELECT source_id AS invoiceId,account_code AS account,sum(debit_paise-credit_paise) AS paise
      FROM journal_lines WHERE company_id=? AND source_type='sales_invoice' AND deleted_at IS NULL GROUP BY source_id,account_code`).all(company)
    const issues = books.prepare(`SELECT m.source_id AS invoiceId,m.product_id AS product,l.location_id AS location,
      sum(m.quantity_milli) AS milli,sum(m.value_paise) AS paise FROM stock_movements m
      JOIN stock_lots l ON l.company_id=m.company_id AND l.id=m.lot_id
      WHERE m.company_id=? AND m.source_type='sales_invoice' AND m.deleted_at IS NULL
      GROUP BY m.source_id,m.product_id,l.location_id`).all(company)
    return JSON.parse(JSON.stringify({ invoices, stock, accounts, products, quotations, posting, issues }))
  } finally { books.close() }
}

function verifyPilot(baseline, current, expectedReference, allowNewInvoices) {
  const original = new Map(baseline.invoices.map(invoice => [invoice.id, invoice]))
  assert.deepEqual(current.invoices.filter(invoice => original.has(invoice.id)), baseline.invoices, "Existing invoices changed.")
  const newInvoices = current.invoices.filter(invoice => !original.has(invoice.id))
  if (expectedReference) {
    const posted = newInvoices.find(invoice => invoice.reference === expectedReference)
    assert(posted, "The test invoice is missing or part of the opening books.")
    assert(current.quotations.some(quote => quote.invoiceId === posted.id), "The requested invoice must come from the synced quotation.")
  } else if (!allowNewInvoices) {
    assert.equal(newInvoices.length, 0, "Use the synced invoice reference to reconcile the pilot after posting.")
  }
  const expectedStock = stockMap(baseline.stock)
  const expectedAccounts = accountMap(baseline.accounts)
  for (const invoice of newInvoices) {
    const accounting = current.posting.filter(row => row.invoiceId === invoice.id)
    const movement = current.issues.filter(row => row.invoiceId === invoice.id)
    assert.equal(total(accounting, "paise"), 0, `Journal for ${invoice.reference} did not balance.`)
    assert.equal(accounting.find(row => row.account === "trade_receivables")?.paise, invoice.totalPaise, `Receivable for ${invoice.reference} did not match.`)
    assert(movement.length && movement.every(row => row.milli < 0 && row.paise <= 0), `Stock issue for ${invoice.reference} is missing or invalid.`)
    const inventoryPosting = accounting.find(row => row.account === "inventory")?.paise ?? 0
    assert.equal(inventoryPosting, total(movement, "paise"), `Inventory value for ${invoice.reference} did not match.`)
    for (const row of accounting) expectedAccounts.set(row.account, (expectedAccounts.get(row.account) ?? 0) + row.paise)
    for (const row of movement) {
      const key = stockKey(row.product, row.location)
      const [milli, paise] = expectedStock.get(key) ?? [0, 0]
      expectedStock.set(key, [milli + row.milli, paise + row.paise])
    }
  }
  assert.deepEqual(entries(stockMap(current.stock)), entries(expectedStock), "Stock by product and warehouse did not reconcile.")
  assert.deepEqual(entries(accountMap(current.accounts)), entries(expectedAccounts), "Account balances did not reconcile.")
  const journal = total(current.accounts, "paise")
  assert.equal(journal, 0, "The company journal did not balance.")
  return {
    status: "matched",
    startingInvoices: baseline.invoices.length,
    currentInvoices: current.invoices.length,
    verifiedInvoice: expectedReference ?? null,
    stockValuePaise: total(current.stock, "paise"),
    receivablesPaise: accountMap(current.accounts).get("trade_receivables") ?? 0,
    journalDifferencePaise: journal,
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const path = process.env.LEDGERLIT_OWNER_DATABASE
  if (process.env.LEDGERLIT_OWNER_PILOT !== "1" || !path) throw new Error("Run this check only for the synthetic owner pilot.")
  const baseline = JSON.parse(readFileSync(join(dirname(path), "baseline.json"), "utf8"))
  const allowNewInvoices = process.argv[2] === "--all"
  console.log(JSON.stringify(verifyPilot(baseline, auditPilotSnapshot(path), allowNewInvoices ? undefined : process.argv[2], allowNewInvoices)))
}

import assert from "node:assert/strict"
import { randomUUID } from "node:crypto"
import pg from "pg"

const origin = new URL(process.env.LEDGERLIT_TEST_ORIGIN ?? "http://127.0.0.1:1421")
assert.equal(origin.hostname, "127.0.0.1", "Run this test only against a disposable localhost demo.")
const token = process.env.LEDGERLIT_DEMO_TOKEN
const database = process.env.LEDGERLIT_DEMO_DATABASE_URL
assert(token && database)
assert.equal(new URL(database).hostname, "127.0.0.1", "Use a disposable local database for this test.")
const headers = { Authorization: `Bearer ${token}`, "Content-Type": "application/json" }
const read = async () => {
  const response = await fetch(new URL("/api/demo", origin), { headers })
  assert.equal(response.status, 200)
  return response.json()
}
const send = async input => {
  const response = await fetch(new URL("/api/documents", origin), { method: "POST", headers, body: JSON.stringify(input) })
  return [response.status, await response.json()]
}
const pool = new pg.Pool({ connectionString: database })
try {
  assert.equal((await fetch(new URL("/api/demo", origin))).status, 401)
  const baseline = await read()
  const item = baseline.items.find(row => row.stockMilli > 2000)
  assert(item)
  const customerId = baseline.customers[0].id
  const stock = async id => (await read()).items.find(row => row.id === id).stockMilli
  const input = { id: randomUUID(), kind: "quotation", customerId, lines: [{ itemId: item.id, quantityMilli: 1000 }] }
  const [quoted, quote] = await send(input)
  assert.equal(quoted, 201)
  assert.equal(await stock(item.id), item.stockMilli)
  assert.equal((await pool.query("SELECT count(*)::int AS count FROM demo_journal WHERE invoice_id=$1", [quote.id])).rows[0].count, 0)
  assert.equal((await read()).documents.find(record => record.id === quote.id).reference, quote.reference)

  const conversion = { id: randomUUID(), kind: "invoice", quotationId: quote.id }
  const [first, retry] = await Promise.all([send(conversion), send(conversion)])
  assert.equal(first[0], 201)
  assert.deepEqual(first, retry)
  const invoice = first[1]
  assert.equal((await send({ ...conversion, id: randomUUID() }))[0], 409)
  assert.deepEqual(invoice.totals, quote.totals)
  assert.equal(await stock(item.id), item.stockMilli - 1000)
  assert.equal((await read()).documents.find(record => record.id === quote.id).convertedTo, invoice.reference)
  const journal = await pool.query("SELECT sum(debit_paise-credit_paise)::int AS imbalance FROM demo_journal WHERE invoice_id=$1", [invoice.id])
  assert.equal(journal.rows[0].imbalance, 0)

  const available = await stock(item.id)
  const lines = [{ itemId: item.id, quantityMilli: Math.ceil(available * 2 / 3) }]
  const attempts = await Promise.all([
    send({ id: randomUUID(), kind: "invoice", customerId, lines }),
    send({ id: randomUUID(), kind: "invoice", customerId, lines }),
  ])
  assert.deepEqual(attempts.map(([status]) => status).sort(), [201, 409])
  assert.equal(await stock(item.id), available - lines[0].quantityMilli)
  assert.equal((await send({ ...input, customerId: baseline.customers[1].id }))[0], 409)
  console.log("Verified quote-to-invoice conversion, retry idempotency, balanced journal, and competing sales against the same stock.")
} finally {
  await pool.end()
}

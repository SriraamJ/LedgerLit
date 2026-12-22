import { calculateInvoiceTax } from "@ledgerlit/gst-tax"

export class InputError extends Error {
  constructor(message, status = 400) {
    super(message)
    this.status = status
  }
}

const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i
const supplierState = "33"
const businessDate = () => new Intl.DateTimeFormat("sv-SE", { dateStyle: "short", timeZone: "Asia/Kolkata" }).format(new Date())

function documentRequest(body) {
  if (!body || typeof body !== "object" || typeof body.id !== "string" || !uuid.test(body.id) || !["quotation", "invoice"].includes(body.kind)) {
    throw new InputError("Choose a quotation or sales invoice.")
  }
  const { id, kind, quotationId, customerId, lines } = body
  if (quotationId != null) {
    if (kind !== "invoice" || typeof quotationId !== "string" || !uuid.test(quotationId)) throw new InputError("Choose a valid quotation.")
    return { id, kind, quotationId }
  }
  if (typeof customerId !== "string" || !Array.isArray(lines) || lines.length === 0 || lines.length > 40) {
    throw new InputError("Choose a customer and enter between 1 and 40 lines.")
  }
  const items = new Set()
  for (const line of lines) {
    if (!line || typeof line.itemId !== "string" || items.has(line.itemId)
      || !Number.isSafeInteger(line.quantityMilli) || line.quantityMilli <= 0 || line.quantityMilli > 1000000) {
      throw new InputError("Use each product once and enter a quantity between 0.001 and 1,000.")
    }
    items.add(line.itemId)
  }
  return { id, kind, customerId, lines: lines.map(({ itemId, quantityMilli }) => ({ itemId, quantityMilli })) }
}

export async function listDemo(pool) {
  const { rows: [snapshot] } = await pool.query(`
    SELECT
      (SELECT coalesce(json_agg(c ORDER BY c.name), '[]') FROM
        (SELECT id,name,state_code AS "stateCode" FROM demo_customer) c) AS customers,
      (SELECT coalesce(json_agg(i ORDER BY i.name), '[]') FROM
        (SELECT id,name,price_paise AS "pricePaise",gst_bps AS "gstBps",stock_milli AS "stockMilli" FROM demo_item) i) AS items,
      (SELECT coalesce(json_agg(d.record ORDER BY d.created_at DESC,d.id), '[]') FROM
        (SELECT original.id, original.created_at, original.snapshot ||
            jsonb_build_object('convertedTo',converted.reference) AS record
         FROM demo_document original LEFT JOIN demo_document converted ON converted.quotation_id=original.id
         ORDER BY original.created_at DESC,original.id LIMIT 100) d) AS documents
  `)
  return snapshot
}

async function priceDocument(connection, request) {
  let customerId = request.customerId
  let lines
  if (request.quotationId) {
    const { rows: [quote] } = await connection.query(
      "SELECT customer_id,snapshot FROM demo_document WHERE id=$1 AND kind='quotation'", [request.quotationId])
    if (!quote) throw new InputError("Quotation was not found.", 404)
    const { rowCount } = await connection.query("SELECT 1 FROM demo_document WHERE quotation_id=$1", [request.quotationId])
    if (rowCount) throw new InputError("This quotation already has an invoice.", 409)
    customerId = quote.customer_id
    lines = quote.snapshot.lines
  } else {
    const { rows } = await connection.query(
      "SELECT id,name,price_paise AS \"unitPricePaise\",gst_bps AS \"gstBps\" FROM demo_item WHERE id=ANY($1)",
      [request.lines.map(line => line.itemId)])
    const products = new Map(rows.map(row => [row.id, row]))
    lines = request.lines.map(line => {
      const item = products.get(line.itemId)
      if (!item) throw new InputError("A selected product is no longer available.")
      return { itemId: line.itemId, name: item.name, quantityMilli: line.quantityMilli, unitPricePaise: item.unitPricePaise, gstBps: item.gstBps }
    })
  }
  const { rows: [customer] } = await connection.query("SELECT id,name,state_code FROM demo_customer WHERE id=$1", [customerId])
  if (!customer) throw new InputError("Customer was not found.", 404)
  const tax = calculateInvoiceTax({
    taxpayer: "regular", supplierStateCode: supplierState,
    placeOfSupply: { kind: "domestic", stateCode: customer.state_code, localTax: "sgst" },
    lines: lines.map(({ quantityMilli, unitPricePaise, gstBps }) => ({ quantityMilli, unitPricePaise, gstRateBps: gstBps, treatment: "taxable" })),
  })
  return {
    customer: { id: customer.id, name: customer.name, stateCode: customer.state_code },
    lines: lines.map((line, index) => ({ ...line, netPaise: tax.lines[index].netValuePaise })),
    totals: tax.totals,
  }
}

async function postStockAndJournal(connection, invoice) {
  let stockCost = 0
  for (const line of invoice.lines) {
    const { rows: [item] } = await connection.query(
      "UPDATE demo_item SET stock_milli=stock_milli-$2 WHERE id=$1 AND stock_milli >= $2 RETURNING cost_paise",
      [line.itemId, line.quantityMilli])
    if (!item) throw new InputError(`Insufficient stock for ${line.name}.`, 409)
    const cost = Number((BigInt(item.cost_paise) * BigInt(line.quantityMilli) + 500n) / 1000n)
    await connection.query("INSERT INTO demo_stock_issue VALUES ($1,$2,$3,$4)", [invoice.id, line.itemId, line.quantityMilli, cost])
    stockCost += cost
  }
  const { amountDuePaise, netValuePaise, igstPaise, cgstPaise, sgstPaise } = invoice.totals
  const journal = [
    ["trade_receivables", amountDuePaise, 0], ["sales", 0, netValuePaise],
    ["output_igst", 0, igstPaise], ["output_cgst", 0, cgstPaise], ["output_sgst", 0, sgstPaise],
    ["cost_of_goods_sold", stockCost, 0], ["inventory", 0, stockCost],
  ]
  for (const [account, debit, credit] of journal) {
    if (debit || credit) await connection.query("INSERT INTO demo_journal VALUES ($1,$2,$3,$4)", [invoice.id, account, debit, credit])
  }
}

export async function createDocument(pool, body) {
  const request = documentRequest(body)
  const connection = await pool.connect()
  try {
    await connection.query("BEGIN")
    // Serialize postings for this single demo company across both clients.
    await connection.query("SELECT singleton FROM demo_workspace WHERE singleton FOR UPDATE")
    const { rows: [old] } = await connection.query(
      "SELECT snapshot,request=$2::jsonb AS same_request FROM demo_document WHERE id=$1", [request.id, JSON.stringify(request)])
    if (old) {
      if (!old.same_request) throw new InputError("This request was already used for a different document.", 409)
      await connection.query("COMMIT")
      return old.snapshot
    }
    const priced = await priceDocument(connection, request)
    const quotation = request.kind === "quotation"
    const numberSql = quotation
      ? "UPDATE demo_workspace SET quote_number=quote_number+1 WHERE singleton RETURNING quote_number AS number"
      : "UPDATE demo_workspace SET invoice_number=invoice_number+1 WHERE singleton RETURNING invoice_number AS number"
    const { rows: [{ number }] } = await connection.query(numberSql)
    const record = {
      id: request.id, kind: request.kind, reference: `DEMO-${quotation ? "Q" : "S"}-${String(number).padStart(5, "0")}`,
      date: businessDate(), quotationId: request.quotationId ?? null, ...priced,
    }
    await connection.query("INSERT INTO demo_document (id,kind,reference,customer_id,request,snapshot,quotation_id) VALUES ($1,$2,$3,$4,$5,$6,$7)",
      [record.id, record.kind, record.reference, record.customer.id, JSON.stringify(request), JSON.stringify(record), record.quotationId])
    if (!quotation) await postStockAndJournal(connection, record)
    await connection.query("COMMIT")
    return record
  } catch (error) {
    await connection.query("ROLLBACK")
    throw error
  } finally { connection.release() }
}

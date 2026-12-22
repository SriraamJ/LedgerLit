import { useEffect, useState } from "react"
import { Button, Empty, Field, Notice } from "./components"
import { call, dayLabel, errorText, money, quantity, type Outstanding, type Party, type RegisterRow } from "./data"
import { entryName, type Statement } from "./party-reports"
import type { ReportColumn, ReportContext } from "./report-export"

const tabs = ["Purchase history", "Last prices", "Unpaid bills", "Payment history"] as const
export type SupplierTab = typeof tabs[number]

type PurchaseLine = {
  id: string
  billId: string
  billDate: string
  reference: string
  payablePaise: number
  productId: string
  productName: string
  uqc: string | null
  quantityMilli: number
  unitPricePaise: number
  netPaise: number
  cancellationDate: string | null
}

type SupplierData = {
  get_supplier_purchase_history: PurchaseLine[]
  list_outstanding_documents: Outstanding[]
  party_statement: Statement
}

function fetchSupplierData<K extends keyof SupplierData>(command: K, id: string, day: string) {
  const args = command === "get_supplier_purchase_history" ? { id, through: day }
    : command === "list_outstanding_documents"
      ? { direction: "supplier_payment", asOf: day, partyId: id, limit: 100, offset: 0, allRows: true }
      : { partyId: id, kind: "supplier", from: "2017-07-01", through: day }
  return call<SupplierData[K]>(command, args)
}

function useSupplierData<K extends keyof SupplierData>(command: K, id: string, day: string, enabled: boolean) {
  const [result, setResult] = useState<{ data?: SupplierData[K]; error?: string }>({})
  useEffect(() => {
    if (!enabled) return
    let active = true
    setResult({})
    void fetchSupplierData(command, id, day).then(
      data => { if (active) setResult({ data }) },
      reason => { if (active) setResult({ error: errorText(reason) }) },
    )
    return () => { active = false }
  }, [command, id, day, enabled])
  return result
}

function latestPrices(lines: PurchaseLine[]) {
  const lastBillByProduct = new Map<string, string>()
  // The backend orders bills newest first. Keep each rate on the last active bill.
  return lines.filter(line => {
    if (line.cancellationDate) return false
    const lastBill = lastBillByProduct.get(line.productId)
    if (!lastBill) lastBillByProduct.set(line.productId, line.billId)
    return !lastBill || lastBill === line.billId
  })
}

const paymentKinds = new Set(["payment", "payment_reversal", "supplier_refund", "supplier_credit_application"])
function supplierPayments(statement?: Statement) {
  return (statement?.rows ?? []).filter(row => paymentKinds.has(row.kind)).reverse()
}

const priceColumns: ReportColumn[] = [
  ["product", "Product"], ["date", "Bill date"], ["bill", "Bill reference"], ["quantity", "Quantity", "milli"],
  ["unit", "Unit"], ["price", "Unit price before discount and GST", "paise"],
]
function priceRow(line: PurchaseLine) {
  return [line.productName, line.billDate, line.reference, line.quantityMilli, line.uqc, line.unitPricePaise]
}

export function SupplierAccount({ party, day, context, initialTab = "Purchase history", onDocument, onStatement }: {
  party: Party
  day: string
  context: ReportContext
  initialTab?: SupplierTab
  onDocument: (row: RegisterRow, tab: SupplierTab) => void
  onStatement: (tab: SupplierTab) => void
}) {
  const [tab, setTab] = useState(initialTab)
  const [product, setProduct] = useState("")
  const [search, setSearch] = useState("")
  const [exporting, setExporting] = useState(false)
  const [exportError, setExportError] = useState("")
  const purchaseTab = tab === "Purchase history" || tab === "Last prices"
  const prices = tab === "Last prices"
  const purchases = useSupplierData("get_supplier_purchase_history", party.id, day, purchaseTab)
  const unpaid = useSupplierData("list_outstanding_documents", party.id, day, tab === "Unpaid bills")
  const statement = useSupplierData("party_statement", party.id, day, tab === "Payment history")
  const current = purchaseTab ? purchases : tab === "Unpaid bills" ? unpaid : statement
  const allLines = purchases.data ?? []
  const products = new Map<string, string>()
  for (const line of allLines) {
    if (!products.has(line.productId)) products.set(line.productId, line.productName)
  }
  const term = search.trim().toLowerCase()
  const lines = (prices ? latestPrices(allLines) : allLines).filter(line =>
    (!product || line.productId === product) &&
    `${line.productName} ${line.reference}`.toLowerCase().includes(term))
  const bills = unpaid.data ?? []
  const totalDue = bills.reduce((total, bill) => total + bill.outstandingPaise, 0)
  const overdue = bills.reduce((total, bill) => bill.dueDate && bill.dueDate < day ? total + bill.outstandingPaise : total, 0)
  const payments = supplierPayments(statement.data)

  async function exportWorkbook() {
    setExporting(true)
    setExportError("")
    try {
      const [history, balances, ledger, { saveReportWorkbook }] = await Promise.all([
        fetchSupplierData("get_supplier_purchase_history", party.id, day),
        fetchSupplierData("list_outstanding_documents", party.id, day),
        fetchSupplierData("party_statement", party.id, day),
        import("./report-workbook"),
      ])
      saveReportWorkbook({
        ...context, id: "supplier-account", title: "Supplier account", worksheetName: "Purchase history",
        details: { Supplier: party.name, ...(party.gstin ? { "Supplier GSTIN": party.gstin } : {}), "As of": day },
        columns: [...priceColumns, ["net", "Net before GST", "paise"], ["status", "Status"], ["cancelledOn", "Cancelled on"]],
        rows: history.map(line => [...priceRow(line), line.netPaise, line.cancellationDate ? "Cancelled" : "Posted", line.cancellationDate]),
        worksheets: [
          { name: "Last prices", columns: priceColumns, rows: latestPrices(history).map(priceRow) },
          {
            name: "Unpaid bills",
            columns: [["bill", "Bill reference"], ["date", "Bill date"], ["due", "Due date"], ["total", "Original amount", "paise"],
              ["paid", "Paid", "paise"], ["credits", "Credits applied", "paise"], ["open", "Outstanding", "paise"]],
            rows: balances.map(bill => [bill.documentReference, bill.documentDate, bill.dueDate ?? null, bill.totalPaise,
              bill.paidPaise, bill.creditedPaise, bill.outstandingPaise]),
          },
          {
            name: "Payment history",
            columns: [["date", "Date"], ["kind", "Entry"], ["ref", "Reference"], ["amount", "Amount", "paise"]],
            rows: supplierPayments(ledger).map(row => [row.date, entryName(row, "supplier"), row.reference, Math.max(row.debitPaise, row.creditPaise)]),
          },
        ],
      }, `ledgerlit-supplier-account-${day}.xlsx`)
    } catch (reason) { setExportError(errorText(reason)) }
    finally { setExporting(false) }
  }

  function purchase(id: string, reference: string, date: string, totalPaise: number, cancellationDate?: string | null) {
    onDocument({ id, kind: "purchase", reference, date, totalPaise, cancellationDate, party: party.name }, tab)
  }

  return <div className="drawer-body stack">
    <div className="page-actions">
      {tabs.map(name => <Button key={name} variant={tab === name ? "primary" : "secondary"} aria-pressed={tab === name} onClick={() => setTab(name)}>{name}</Button>)}
      <Button onClick={() => onStatement(tab)}>Account statement</Button>
      <Button disabled={exporting} onClick={() => void exportWorkbook()}>{exporting ? "Preparing Excel…" : "Export supplier account"}</Button>
    </div>
    {exportError && <Notice danger>{exportError}</Notice>}
    {current.error && <Notice danger>{current.error}</Notice>}
    {!current.data && !current.error && <p role="status">Loading {tab.toLowerCase()}…</p>}
    {purchaseTab && purchases.data && <>
      <div className="fields-two">
        <Field label="Product"><select value={product} onChange={event => setProduct(event.target.value)}>
          <option value="">All products</option>
          {[...products].sort((a, b) => a[1].localeCompare(b[1])).map(([id, name]) => <option key={id} value={id}>{name}</option>)}
        </select></Field>
        <Field label="Find item or bill"><input value={search} onChange={event => setSearch(event.target.value)} /></Field>
      </div>
      {prices && <p className="subtle">Unit prices before discounts and GST, from each product’s latest active bill.</p>}
      {lines.length ? <div className="table-scroll"><table className="ledger-table">
        <thead><tr><th scope="col">Product</th><th scope="col">Date and bill</th><th scope="col" className="numeric">Quantity</th>
          <th scope="col" className="numeric">Unit price</th>{!prices && <th scope="col" className="numeric">Net before GST</th>}</tr></thead>
        <tbody>{lines.map(line => <tr key={line.id}>
          <td>{line.productName}</td>
          <td><button className="document-link" onClick={() => purchase(line.billId, line.reference, line.billDate, line.payablePaise, line.cancellationDate)}>{line.reference}</button>
            <div className="subtle">{dayLabel(line.billDate)}{line.cancellationDate && " · Cancelled"}</div></td>
          <td className="numeric">{quantity(line.quantityMilli)}{line.uqc && ` ${line.uqc}`}</td>
          <td className="numeric">{money(line.unitPricePaise)}</td>{!prices && <td className="numeric">{money(line.netPaise)}</td>}
        </tr>)}</tbody>
      </table></div> : <Empty title={prices ? "No matching purchase prices" : "No matching purchase history"} />}
    </>}
    {tab === "Unpaid bills" && unpaid.data && <>
      <dl className="detail-grid"><div><dt>Total unpaid</dt><dd>{money(totalDue)}</dd></div><div><dt>Overdue</dt><dd>{money(overdue)}</dd></div></dl>
      {bills.length ? <div className="table-scroll"><table className="ledger-table">
        <thead><tr><th scope="col">Bill</th><th scope="col">Due date</th><th scope="col" className="numeric">Original amount</th><th scope="col" className="numeric">Unpaid</th></tr></thead>
        <tbody>{bills.map(bill => <tr key={bill.documentId}><td>
          {bill.openingBalance ? bill.documentReference : <button className="document-link"
            onClick={() => purchase(bill.documentId, bill.documentReference, bill.documentDate, bill.totalPaise)}>{bill.documentReference}</button>}
          <div className="subtle">{dayLabel(bill.documentDate)}{bill.openingBalance && " · Opening balance"}</div>
        </td><td>{bill.dueDate ? dayLabel(bill.dueDate) : "—"}</td><td className="numeric">{money(bill.totalPaise)}</td>
          <td className="numeric">{money(bill.outstandingPaise)}</td></tr>)}</tbody>
      </table></div> : <Empty title="No unpaid supplier bills" />}
    </>}
    {tab === "Payment history" && statement.data && (payments.length ? <div className="table-scroll"><table className="ledger-table">
      <thead><tr><th scope="col">Date</th><th scope="col">Entry</th><th scope="col">Reference</th><th scope="col" className="numeric">Amount</th></tr></thead>
      <tbody>{payments.map(row => {
        const label = entryName(row, "supplier")
        const reference = row.reference || label
        const amount = Math.max(row.debitPaise, row.creditPaise)
        const opensPayment = row.kind === "payment" || row.kind === "payment_reversal"
        return <tr key={`${row.kind}/${row.documentId}`}>
          <td>{dayLabel(row.date)}</td><td>{label}</td>
          <td>{opensPayment ? <button className="document-link" onClick={() => onDocument({
            id: row.documentId, kind: "payment", reference, date: row.date, party: party.name, totalPaise: amount,
          }, tab)}>{reference}</button> : reference}</td>
          <td className="numeric">{money(amount)}</td>
        </tr>
      })}</tbody>
    </table></div> : <Empty title="No supplier payments or settlements" />)}
  </div>
}

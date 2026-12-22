import { useState, type FormEvent } from "react"
import { Button, Empty, Field, Notice } from "./components"
import { call, dayLabel, decimalUnits, errorText, money, type Outstanding, type Party } from "./data"
import { ReportExport, type ExportReport, type ReportContext } from "./report-export"
import { agingBuckets, outstandingAging } from "./outstanding-aging"

type StatementRow = {
  date: string; kind: string; documentId: string; reference: string | null
  debitPaise: number; creditPaise: number; balancePaise: number
}
export type Statement = {
  companyName: string; partyName: string; kind: Party["kind"]; from: string; through: string
  openingPaise: number; closingPaise: number; rows: StatementRow[]
  advanceAvailablePaise?: number | null
}

export function entryName(row: StatementRow, kind: Party["kind"]) {
  switch (row.kind) {
    case "sales_invoice": return "Sales invoice"
    case "sales_invoice_cancellation": return "Invoice cancellation"
    case "sales_credit_note": return "Credit note"
    case "customer_refund": return "Customer refund"
    case "customer_advance": return "Advance received"
    case "customer_advance_application": return "Advance applied"
    case "purchase_bill": return "Supplier bill"
    case "purchase_bill_cancellation": return "Purchase bill cancellation"
    case "purchase_credit_note": return "Supplier credit note"
    case "supplier_refund": return "Supplier refund received"
    case "supplier_credit_application": return "Supplier credit applied"
    case "party_opening_balance": return "Opening balance"
    case "payment_reversal": return "Payment reversal"
    case "payment": return kind === "customer" ? "Receipt" : "Supplier payment"
    default: return "Journal entry"
  }
}

function decimalPaise(value: number) {
  const magnitude = BigInt(Math.abs(value))
  return `${value < 0 ? "-" : ""}${magnitude / 100n}.${String(magnitude % 100n).padStart(2, "0")}`
}

// Quote text and neutralize spreadsheet formulas without changing numeric balance cells.
function csvText(text: string) {
  const escaped = /^[\s]*[=+@-]|^[\t\r\n]/.test(text) ? "'" + text : text
  return '"' + escaped.replaceAll('"', '""') + '"'
}

function downloadStatement(report: Statement) {
  const lines = [
    [csvText(report.companyName), csvText(report.partyName), csvText(report.kind), csvText(report.from), csvText(report.through), ""],
    ["Date", "Entry", "Reference", "Debit (INR)", "Credit (INR)", "Balance (INR)"],
    [csvText(report.from), "Opening balance", "", "", "", decimalPaise(report.openingPaise)],
    ...report.rows.map((row) => [csvText(row.date), csvText(entryName(row, report.kind)), csvText(row.reference ?? ""),
      decimalPaise(row.debitPaise), decimalPaise(row.creditPaise), decimalPaise(row.balancePaise)]),
    [csvText(report.through), "Closing balance", "", "", "", decimalPaise(report.closingPaise)],
    ...(report.advanceAvailablePaise == null ? [] : [[csvText(report.through), "Advance available", "", "", "", decimalPaise(report.advanceAvailablePaise)]]),
  ]
  const payload = "\uFEFF" + lines.map((row) => row.join(",")).join("\r\n") + "\r\n"
  const url = URL.createObjectURL(new Blob([payload], { type: "text/csv;charset=utf-8" }))
  const link = document.createElement("a")
  link.href = url
  link.download = `ledgerlit-${report.kind}-statement-${report.from}-to-${report.through}.csv`
  document.body.append(link)
  link.click()
  link.remove()
  window.setTimeout(() => URL.revokeObjectURL(url), 1000)
}

export function OpeningBalanceForm({ party, day, onPosted }: { party: Party; day: string; onPosted: () => void }) {
  const [shown, setShown] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    const data = new FormData(event.currentTarget)
    setBusy(true)
    setError("")
    try {
      await call("record_opening_balance", { input: { partyId: party.id, kind: party.kind, date: data.get("date"),
        reference: data.get("reference"), amountPaise: decimalUnits(String(data.get("amount")).trim(), 2, "opening balance") } })
      setShown(false)
      onPosted()
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }
  if (!shown) return <Button onClick={() => setShown(true)}>Record opening balance</Button>
  return <form className="stack" onSubmit={(event) => void submit(event)}>
    <h3>Record opening balance</h3>
    <p className="subtle">Enter the amount {party.kind === "customer" ? "the customer owed you" : "you owed the supplier"} when switching to LedgerLit.</p>
    <div className="fields-two">
      <Field label="Opening date"><input name="date" type="date" min="2017-07-01" max={day} defaultValue={day} required disabled={busy} /></Field>
      <Field label="Outstanding amount (₹)"><input name="amount" inputMode="decimal" required disabled={busy} /></Field>
    </div>
    <Field label="Previous books reference"><input name="reference" maxLength={120} required disabled={busy} /></Field>
    {error && <Notice danger>{error}</Notice>}
    <div className="page-actions">
      <Button onClick={() => { setShown(false); setError("") }} disabled={busy}>Cancel</Button>
      <Button variant="primary" type="submit" disabled={busy}>{busy ? "Saving…" : "Save opening balance"}</Button>
    </div>
  </form>
}

export function PartyStatement({ party, day, context }: { party: Party; day: string; context: ReportContext }) {
  const [from, setFrom] = useState(day.slice(0, 7) + "-01")
  const [through, setThrough] = useState(day)
  const [report, setReport] = useState<Statement | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")

  async function run() {
    setReport(null)
    setError("")
    setBusy(true)
    try { setReport(await call<Statement>("party_statement", { partyId: party.id, kind: party.kind, from, through })) }
    catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }
  function load(): ExportReport {
    if (!report) throw new Error("Run the statement before exporting.")
    return {
      ...context, companyName: report.companyName, id: "party-statement", title: "Party statement", filePeriod: `${report.from}-to-${report.through}`,
      details: { Party: report.partyName, ...(party.gstin ? { "Party GSTIN": party.gstin } : {}), From: report.from, Through: report.through },
      columns: [["date", "Date"], ["kind", "Entry"], ["reference", "Reference"],
        ["debitPaise", "Debit (INR)", "paise"], ["creditPaise", "Credit (INR)", "paise"], ["balancePaise", "Balance (INR)", "paise"]],
      totals: [{ key: "openingPaise", label: "Opening balance (INR)", value: report.openingPaise, unit: "paise" },
        { key: "closingPaise", label: "Closing balance (INR)", value: report.closingPaise, unit: "paise" },
        ...(report.advanceAvailablePaise == null ? [] : [{ key: "advanceAvailablePaise", label: "Advance available (INR)", value: report.advanceAvailablePaise, unit: "paise" as const }])],
      rows: report.rows.map((row) => [row.date, entryName(row, report.kind), row.reference, row.debitPaise, row.creditPaise, row.balancePaise]),
    }
  }

  return <div className="drawer-body">
    <form className="stack" onSubmit={(event) => { event.preventDefault(); void run() }}
      onChange={() => { setReport(null); setError("") }}>
      <div className="fields-two">
        <Field label="From"><input type="date" min="2017-07-01" max={through || day} required disabled={busy} value={from} onChange={(event) => setFrom(event.target.value)} /></Field>
        <Field label="Through"><input type="date" min={from || "2017-07-01"} max={day} required disabled={busy} value={through} onChange={(event) => setThrough(event.target.value)} /></Field>
      </div>
      <div className="page-actions">
        {report && <Button onClick={() => downloadStatement(report)}>Download CSV</Button>}
        <Button type="submit" variant="primary" disabled={busy}>{busy ? "Loading…" : "Run statement"}</Button>
      </div>
    </form>
    {error && <Notice danger>{error}</Notice>}
    {report && <>
      <ReportExport key={`${report.from}-${report.through}`} load={load} />
      <dl className="detail-grid"><div><dt>Opening balance</dt><dd>{money(report.openingPaise)}</dd></div><div><dt>Closing balance</dt><dd>{money(report.closingPaise)}</dd></div>
        {report.advanceAvailablePaise != null && <div><dt>Advance available</dt><dd>{money(report.advanceAvailablePaise)}</dd></div>}</dl>
      <p className="subtle">{party.kind === "customer"
        ? "Positive balances are owed by the customer. Negative balances represent a credit owed to the customer."
        : "Positive balances are owed to the supplier."}</p>
      {report.rows.length ? <div className="table-scroll detail-table"><table className="ledger-table"><thead><tr>
        <th scope="col">Date</th><th scope="col">Entry</th><th scope="col" className="numeric">Debit</th>
        <th scope="col" className="numeric">Credit</th><th scope="col" className="numeric">Balance</th>
      </tr></thead><tbody>
        {report.rows.map((row) => <tr key={`${row.kind}-${row.documentId}`}><td className="nowrap">{dayLabel(row.date)}</td>
          <td>{entryName(row, report.kind)}{row.reference && <div className="subtle">{row.reference}</div>}</td>
          <td className="numeric">{row.debitPaise ? money(row.debitPaise) : "—"}</td><td className="numeric">{row.creditPaise ? money(row.creditPaise) : "—"}</td>
          <td className="numeric amount">{money(row.balancePaise)}</td></tr>)}
      </tbody></table></div> : <Empty title="No activity in this date range" />}
    </>}
  </div>
}

const pageSize = 100
const partyPageSize = 20
export function OutstandingReport({ day, context, onReminder }: { day: string; context: ReportContext; onReminder?: (partyId: string) => void }) {
  const [asOf, setAsOf] = useState(day)
  const [overdueOnly, setOverdueOnly] = useState(false)
  const [kind, setKind] = useState<Party["kind"]>("customer")
  const [report, setReport] = useState<ReturnType<typeof outstandingAging> | null>(null)
  const [page, setPage] = useState(0)
  const [partyPage, setPartyPage] = useState(0)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const direction = kind === "customer" ? "customer_receipt" : "supplier_payment"
  async function run() {
    setError("")
    setReport(null)
    setBusy(true)
    try {
      const rows = await call<Outstanding[]>("list_outstanding_documents", {
        direction, asOf, limit: pageSize + 1, offset: 0, partyId: null, allRows: true,
      })
      setReport(outstandingAging(overdueOnly ? rows.filter(row => row.dueDate && row.dueDate < asOf) : rows, asOf))
      setPage(0)
      setPartyPage(0)
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }
  function load(): ExportReport {
    if (!report) throw new Error("Run the Outstanding report before exporting.")
    return {
      ...context, id: `outstanding-${kind}s`, title: `Outstanding ${kind === "customer" ? "invoices" : "bills"}`, filePeriod: asOf,
      details: { "As of": asOf, "Age basis": "Document date", "Filter": overdueOnly ? "Overdue only" : "All outstanding" },
      totals: [
        ...agingBuckets.map(({ key, label }) => ({ key: key + "Paise", label: label + " (INR)", value: report.totals[key], unit: "paise" as const })),
        { key: "totalPaise", label: "Total outstanding (INR)", value: report.totals.totalPaise, unit: "paise" },
      ],
      columns: [["documentReference", "Document"], ["partyName", "Party"], ["documentDate", "Date"], ["dueDate", "Due date"], ["dueStatus", "Due status"], ["ageDays", "Age (days)"],
        ["agingBucket", "Aging bucket"],
        ["totalPaise", "Document amount (INR)", "paise"], ["paidPaise", "Paid (INR)", "paise"], ["creditedPaise", "Credited (INR)", "paise"],
        ["outstandingPaise", "Outstanding (INR)", "paise"]],
      rows: report.documents.map(({ row, ageDays, bucket }) => [row.documentReference, row.partyName, row.documentDate, row.dueDate ?? null, row.dueDate && row.dueDate < asOf ? "Overdue" : "", ageDays, bucket.label,
        row.totalPaise, row.paidPaise, row.creditedPaise, row.outstandingPaise]),
      worksheets: [{
        name: "Aging by party",
        columns: [["partyName", kind === "customer" ? "Customer" : "Supplier"], ["partyId", "Party ID"],
          ...agingBuckets.map(({ key, label }): ExportReport["columns"][number] => [key, label + " (INR)", "paise"]),
          ["totalPaise", "Total outstanding (INR)", "paise"]],
        rows: report.parties.map(({ id, name, balances }) => [name, id, ...agingBuckets.map(({ key }) => balances[key]), balances.totalPaise]),
      }],
    }
  }
  return <div className="drawer-body">
    <form className="stack" onSubmit={(event) => { event.preventDefault(); void run() }}
      onChange={() => { setReport(null); setError("") }}>
      <div className="fields-two">
        <Field label="As of"><input type="date" min="2017-07-01" max={day} required disabled={busy} value={asOf} onChange={(event) => setAsOf(event.target.value)} /></Field>
        <Field label="Show"><select disabled={busy} value={kind} onChange={(event) => setKind(event.target.value as Party["kind"])}>
          <option value="customer">Customer invoices</option><option value="supplier">Supplier bills</option>
        </select></Field>
      </div>
      <div className="page-actions"><label className="check-field"><input type="checkbox" checked={overdueOnly} disabled={busy} onChange={event => setOverdueOnly(event.target.checked)} />Overdue only</label><Button type="submit" variant="primary" disabled={busy}>{busy ? "Loading…" : "Show outstanding"}</Button></div>
    </form>
    {error && <Notice danger>{error}</Notice>}
    {report && <ReportExport key={`${asOf}-${kind}`} load={load} disabled={busy} />}
    {report && (report.documents.length ? <>
      <p className="subtle">Age is measured from the document date to the selected date.</p>
      <section className="stack" aria-label="Outstanding aging">
        <h3>Aging by {kind}</h3>
        <div className="table-scroll detail-table"><table className="ledger-table"><thead><tr>
          <th scope="col">{kind === "customer" ? "Customer" : "Supplier"}</th>
          {agingBuckets.map(({ key, label }) => <th key={key} scope="col" className="numeric">{label}</th>)}
          <th scope="col" className="numeric">Total</th>
          {onReminder && kind === "customer" && <th scope="col">Actions</th>}
        </tr></thead><tbody>
          {report.parties.slice(partyPage * partyPageSize, (partyPage + 1) * partyPageSize).map(({ id, name, balances }) => <tr key={id}>
            <th scope="row">{name}</th>
            {agingBuckets.map(({ key }) => <td key={key} className="numeric">{money(balances[key])}</td>)}
            <td className="numeric amount">{money(balances.totalPaise)}</td>
            {onReminder && kind === "customer" && <td><Button onClick={() => onReminder(id)} aria-label={`Remind ${name}`}>Remind</Button></td>}
          </tr>)}
        </tbody><tfoot><tr className="total-row">
          <th scope="row">All {kind}s</th>
          {agingBuckets.map(({ key }) => <td key={key} className="numeric">{money(report.totals[key])}</td>)}
          <td className="numeric amount">{money(report.totals.totalPaise)}</td>
          {onReminder && kind === "customer" && <td />}
        </tr></tfoot></table></div>
        {report.parties.length > partyPageSize && <div className="page-actions">
          <Button disabled={partyPage === 0} onClick={() => setPartyPage(partyPage - 1)}>Previous parties</Button>
          <Button disabled={(partyPage + 1) * partyPageSize >= report.parties.length} onClick={() => setPartyPage(partyPage + 1)}>Next parties</Button>
        </div>}
      </section>
      <h3>Outstanding documents</h3>
      <div className="table-scroll detail-table"><table className="ledger-table"><thead><tr>
        <th scope="col">Document</th><th scope="col">Party</th><th scope="col">Date</th><th scope="col">Due date</th><th scope="col" className="numeric">Age (days)</th>
        <th scope="col">Aging bucket</th><th scope="col" className="numeric">Outstanding</th>
      </tr></thead><tbody>{report.documents.slice(page * pageSize, (page + 1) * pageSize).map(({ row, ageDays, bucket }) => <tr key={row.documentId}>
        <td>{row.documentReference}</td><td>{row.partyName}</td><td className="nowrap">{dayLabel(row.documentDate)}</td>
        <td className="nowrap">{row.dueDate ? dayLabel(row.dueDate) : "—"}{row.dueDate && row.dueDate < asOf && <div className="low-stock-label">Overdue</div>}</td>
        <td className="numeric">{ageDays}</td><td>{bucket.label}</td>
        <td className="numeric amount">{money(row.outstandingPaise)}</td>
      </tr>)}</tbody></table></div>
      {report.documents.length > pageSize && <div className="page-actions">
        <Button disabled={page === 0} onClick={() => setPage(page - 1)}>Previous documents</Button>
        <Button disabled={(page + 1) * pageSize >= report.documents.length} onClick={() => setPage(page + 1)}>Next documents</Button>
      </div>}
    </> : <Empty title={overdueOnly ? "No overdue documents on this date" : "No outstanding documents on this date"} />)}
  </div>
}

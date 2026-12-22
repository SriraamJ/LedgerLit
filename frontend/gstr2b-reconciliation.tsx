import { useState, type FormEvent } from "react"
import { FileArrowUpIcon } from "@phosphor-icons/react"
import { Button, Empty, Field, Notice } from "./components"
import { call, dayLabel, decimalUnits, errorText, money, monthLabel, monthRange } from "./data"
import { readStatement, type Statement } from "./gstr2b-import"
import { invoiceTax, matchDocumentName, matchPurchases, reconciliationReport, signedDocumentAmount, statementBooksFrom, statusLabels, validateStatementIdentity, type MatchStatus, type PurchaseForMatch, type Reconciliation } from "./gstr2b-match"
import { ReportExport, type ReportContext } from "./report-export"

const pageSize = 100
const statusNames = Object.keys(statusLabels) as MatchStatus[]

export function Gstr2bReconciliation({ companyId, month, context, busy, setBusy }: {
  companyId: string; month: string; context: ReportContext; busy: boolean; setBusy: (busy: boolean) => void
}) {
  const [imported, setImported] = useState<{ file: string; data: Statement } | null>(null)
  const [tolerance, setTolerance] = useState("0.00")
  const [confirmed, setConfirmed] = useState(false)
  const [result, setResult] = useState<{ data: Reconciliation; tolerancePaise: number } | null>(null)
  const [error, setError] = useState("")
  const [progress, setProgress] = useState("")
  const [filter, setFilter] = useState<MatchStatus | "all">("all")
  const [page, setPage] = useState(0)
  const statement = imported?.data
  const needsConfirmation = Boolean(statement && (!statement.gstin || !statement.month))
  const rows = result?.data.rows.filter((row) => filter === "all" || row.status === filter) ?? []

  async function load(file: File | undefined) {
    setImported(null)
    setResult(null)
    setConfirmed(false)
    setError("")
    if (!file || busy) return
    setBusy(true)
    setProgress("Reading statement…")
    try {
      const data = await readStatement(file)
      validateStatementIdentity(data, context.gstin, month)
      setImported({ file: file.name, data })
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false); setProgress("") }
  }

  async function match(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!statement || !context.gstin || busy || (needsConfirmation && !confirmed)) return
    setError("")
    setResult(null)
    setBusy(true)
    setProgress("Matching purchase bills…")
    try {
      const tolerancePaise = decimalUnits(tolerance.trim(), 2, "tolerance")
      const { through } = monthRange(month)
      const first = statementBooksFrom(statement, month)
      const purchases = await call<PurchaseForMatch[]>("get_gstr2b_purchases", { companyId, from: first, through })
      setResult({ data: matchPurchases(statement, purchases, month, tolerancePaise), tolerancePaise })
      setFilter("all")
      setPage(0)
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false); setProgress("") }
  }

  return <div className="drawer-body">
    <p className="subtle">Compare B2B invoices and supplier notes for {monthLabel(month)}. Amendments show the original books entry for review when available.</p>
    {!context.gstin && <Notice>Add the company GSTIN before matching a GSTR-2B statement.</Notice>}
    <form className="stack" onSubmit={(event) => void match(event)}>
      <div className="fields-two">
        <Field label="GSTR-2B statement" hint="Excel (.xlsx), JSON, or Portal ZIP up to 20 MB">
          <input type="file" accept=".xlsx,.json,.zip" disabled={busy || !context.gstin} onChange={(event) => {
            const file = event.target.files?.[0]
            event.target.value = ""
            void load(file)
          }} />
        </Field>
        <Field label="Tolerance (₹)" hint="Applied to taxable value, each GST component and total GST">
          <input inputMode="decimal" value={tolerance} onChange={(event) => { setTolerance(event.target.value); setResult(null) }} required disabled={busy} />
        </Field>
      </div>
      {imported && <p className="subtle">{imported.file} · {imported.data.invoices.length} B2B {imported.data.invoices.length === 1 ? "document" : "documents"}</p>}
      {statement && statement.skipped.length > 0 && <Notice>Other sections in this file include {statement.skipped.join(", ")}.</Notice>}
      {needsConfirmation && <label className="check-option"><input type="checkbox" checked={confirmed} disabled={busy}
        onChange={(event) => { setConfirmed(event.target.checked); setResult(null) }} />
        <span>I confirm this workbook belongs to GSTIN {context.gstin} for {monthLabel(month)}.</span>
      </label>}
      <div className="page-actions">
        <Button type="submit" variant="primary" disabled={!statement || !context.gstin || busy || (needsConfirmation && !confirmed)}>
          <FileArrowUpIcon />Match purchases
        </Button>
      </div>
    </form>
    {progress && <p className="subtle" role="status">{progress}</p>}
    {error && <Notice danger>{error}</Notice>}
    {result && imported && <section className="stack" aria-label="Reconciliation results">
      <div className="simple-row"><h3>Reconciliation results</h3>
        <ReportExport load={() => reconciliationReport(result.data, imported.data, context, month, result.tolerancePaise, imported.file)} />
      </div>
      <div className="table-scroll detail-table"><table className="ledger-table"><thead><tr>
        <th scope="col">Status</th><th scope="col" className="numeric">Rows</th><th scope="col" className="numeric">Books taxable / GST</th>
        <th scope="col" className="numeric">GSTR-2B taxable / GST</th>
      </tr></thead><tbody>{statusNames.map((status) => {
        const total = result.data.totals[status]
        return <tr key={status}><th scope="row">{statusLabels[status]}</th><td className="numeric">{total.count}</td>
          <td className="numeric">{money(total.booksTaxable)}<div className="subtle">{money(total.booksTax)}</div></td>
          <td className="numeric">{money(total.statementTaxable)}<div className="subtle">{money(total.statementTax)}</div></td></tr>
      })}</tbody></table></div>
      {result.data.excludedBills > 0 && <p className="subtle">{result.data.excludedBills} purchase {result.data.excludedBills === 1 ? "bill has" : "bills have"} no supplier GSTIN and fall outside B2B matching.</p>}
      <p className="subtle">The Portal ITC column shows the statement’s reported status. Matching compares documents and amounts.</p>
      <div className="filter-select"><select aria-label="Filter by match status" value={filter}
        onChange={(event) => { setFilter(event.target.value as MatchStatus | "all"); setPage(0) }}>
        <option value="all">All results</option>
        {statusNames.map((status) => <option key={status} value={status}>{statusLabels[status]}</option>)}
      </select></div>
      {rows.length ? <div className="table-scroll detail-table"><table className="ledger-table"><thead><tr>
        <th scope="col">Document</th><th scope="col">Status</th>
        <th scope="col" className="numeric">Books taxable / GST</th><th scope="col" className="numeric">GSTR-2B taxable / GST</th>
        <th scope="col">Portal ITC</th>
      </tr></thead><tbody>{rows.slice(page * pageSize, (page + 1) * pageSize).map((row, index) => {
        const invoice = row.statement ?? row.purchase!
        return <tr key={page * pageSize + index}>
          <td><strong>{invoice.reference}</strong><div className="subtle">{invoice.supplier} · {invoice.gstin}</div><div className="subtle">{matchDocumentName(invoice)} · {dayLabel(invoice.date)}</div></td>
          <td>{statusLabels[row.status]}{row.detail && <div className="subtle">{row.detail}</div>}</td>
          <td className="numeric">{row.purchase ? <>{money(signedDocumentAmount(row.purchase, row.purchase.taxablePaise))}<div className="subtle">{money(invoiceTax(row.purchase))}</div></> : "—"}</td>
          <td className="numeric">{row.statement ? <>{money(signedDocumentAmount(row.statement, row.statement.taxablePaise))}<div className="subtle">{money(invoiceTax(row.statement))}</div></> : "—"}</td>
          <td>{row.statement?.itc ?? "—"}</td>
        </tr>
      })}</tbody></table></div> : <Empty title="No rows in this category" />}
      {rows.length > pageSize && <div className="page-actions">
        <Button disabled={page === 0} onClick={() => setPage(page - 1)}>Previous</Button>
        <Button disabled={(page + 1) * pageSize >= rows.length} onClick={() => setPage(page + 1)}>Next</Button>
      </div>}
    </section>}
  </div>
}

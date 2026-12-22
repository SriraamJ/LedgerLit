import { useMemo, useState } from "react"
import { Button, Field, Notice, Overlay } from "./components"
import { dayLabel, errorText, money, monthLabel, shiftMonth } from "./data"
import { readIffFile, reconcileIff, type IffDocument, type IffStatement, type IffStatus } from "./gstr1-iff"
import { ReportExport, type ReportContext } from "./report-export"

const labels: Record<IffStatus, string> = {
  matched: "Already furnished",
  difference: "Differences",
  duplicate: "Duplicate number",
  onlyInIff: "Only in IFF",
  remaining: "Review for quarterly reporting",
  coverageIncomplete: "IFF coverage incomplete",
}
type MonthCheck = { statement: IffStatement; name: string } | "no-iff"

export function IffReconciliation({ books, firstMonth, lastMonth, context, onClose }: {
  books: IffDocument[]; firstMonth: string; lastMonth: string
  context: ReportContext & { gstin: string }; onClose: () => void
}) {
  const [checked, setChecked] = useState<Record<string, MonthCheck>>({})
  const [loading, setLoading] = useState<string | null>(null)
  const [error, setError] = useState("")
  const [filter, setFilter] = useState<IffStatus | "all">("all")
  const [page, setPage] = useState(0)
  const secondMonth = shiftMonth(firstMonth, 1)
  const months = [firstMonth, secondMonth]
  const statements = Object.values(checked).flatMap(entry => entry === "no-iff" ? [] : [entry.statement])
  const coverageComplete = months.every(month => Object.hasOwn(checked, month))
  const results = useMemo(() => reconcileIff(books, Object.values(checked).flatMap(entry =>
    entry === "no-iff" ? [] : [entry.statement]), coverageComplete, lastMonth), [books, checked, coverageComplete, lastMonth])
  const counts = results.reduce<Partial<Record<IffStatus, number>>>((total, entry) => {
    total[entry.status] = (total[entry.status] ?? 0) + 1
    return total
  }, {})
  const visible = filter === "all" ? results : results.filter(entry => entry.status === filter)
  const pageSize = 25
  const skipped = statements.flatMap(statement => statement.skipped.map(details => ({ month: statement.month, details })))

  function setMonth(month: string, value?: MonthCheck) {
    setChecked(previous => {
      const next = { ...previous }
      if (value) next[month] = value
      else delete next[month]
      return next
    })
    setPage(0)
  }

  async function load(month: string, file: File) {
    setError("")
    setLoading(month)
    setMonth(month)
    try {
      setMonth(month, { statement: await readIffFile(file, context.gstin, month), name: file.name })
    } catch (reason) { setError(errorText(reason)) }
    finally { setLoading(null) }
  }

  return <Overlay title="IFF reconciliation" subtitle={`${monthLabel(firstMonth)} to ${monthLabel(lastMonth)}`}
    wide busy={loading !== null} onClose={onClose}>
    <div className="drawer-body stack">
      <p className="subtle">Use the filed IFF download for each of the first two months. Mark a month as having no IFF only if you confirmed it on the GST Portal.</p>
      <div className="fields-two">{months.map(month => {
        const check = checked[month]
        return <div key={month} className="stack">
          <h3>{monthLabel(month)}</h3>
          <Field label="Filed IFF JSON or ZIP"><input type="file" accept=".json,.zip,application/json,application/zip" disabled={loading !== null}
            onChange={event => {
              const file = event.target.files?.[0]
              event.target.value = ""
              if (file) void load(month, file)
            }} /></Field>
          <small>{loading === month ? "Reading IFF…" : check === "no-iff" ? "No IFF filed" : check?.name ?? "Awaiting confirmation"}</small>
          <div className="page-actions">
            {check ? <Button disabled={loading !== null} onClick={() => { setError(""); setMonth(month) }}>Clear</Button>
              : <Button disabled={loading !== null} onClick={() => { setError(""); setMonth(month, "no-iff") }}>No IFF filed</Button>}
          </div>
        </div>
      })}</div>
      {error && <Notice danger>{error}</Notice>}
      {skipped.length > 0 && <details><summary>{skipped.length} IFF records require manual review</summary>
        <ul>{skipped.map((entry, index) => <li key={index}>{monthLabel(entry.month)} · {entry.details}</li>)}</ul>
      </details>}
      <div className="inline-form">
        <Field label="Reconciliation results"><select value={filter} onChange={event => { setFilter(event.target.value as typeof filter); setPage(0) }}>
          <option value="all">All records ({results.length})</option>
          {(Object.keys(labels) as IffStatus[]).map(status => <option value={status} key={status}>{labels[status]} ({counts[status] ?? 0})</option>)}
        </select></Field>
        <ReportExport load={() => ({
          ...context, id: "iff-reconciliation", title: "IFF reconciliation", filePeriod: lastMonth,
          details: { "Quarter starts": firstMonth, "Quarter ends": lastMonth,
            ...Object.fromEntries(months.map(month => [monthLabel(month),
              checked[month] === "no-iff" ? "No IFF filed" : checked[month]?.name ?? "Awaiting confirmation"])) },
          columns: [["status", "Status"], ["type", "Document type"], ["number", "Document number"],
            ["bookDate", "Book date"], ["iffDate", "IFF document date"], ["iffMonth", "IFF month"],
            ["bookGstin", "Book recipient GSTIN"], ["iffGstin", "IFF recipient GSTIN"],
            ["bookValue", "Book value (INR)", "paise"], ["iffValue", "IFF value (INR)", "paise"], ["difference", "Review details"]],
          rows: results.map(({ status, book, filed, details }) => [
            labels[status], book?.kind ?? filed?.kind ?? "", book?.number ?? filed?.number ?? "",
            book?.date ?? null, filed?.date ?? null, filed?.month ?? null,
            book?.buyerGstin ?? null, filed?.buyerGstin ?? null, book?.valuePaise ?? null, filed?.valuePaise ?? null, details,
          ]).concat(skipped.map(entry => ["Manual review", "", "", null, null, entry.month, null, null, null, null, entry.details])),
        })} />
      </div>
      {visible.length ? <div className="table-scroll"><table className="ledger-table detail-table">
        <thead><tr><th>Document</th><th>Status</th><th>Books</th><th>IFF</th><th>Review details</th></tr></thead>
        <tbody>{visible.slice(page * pageSize, (page + 1) * pageSize).map(({ status, book, filed, details }, index) => {
          const document = book ?? filed!
          return <tr key={index}><td>{document.number}<br /><small>{document.kind === "credit" ? "Credit note" : "Invoice"} · {dayLabel(document.date)}</small></td>
            <td>{labels[status]}</td><td>{book ? money(book.valuePaise) : "—"}</td><td>{filed ? money(filed.valuePaise) : "—"}</td>
            <td>{details || monthLabel(filed!.month)}</td></tr>
        })}</tbody>
      </table></div> : <p className="subtle">No records in this view.</p>}
      {visible.length > pageSize && <div className="page-actions">
        <Button disabled={page === 0} onClick={() => setPage(page - 1)}>Previous</Button>
        <span>Page {page + 1} of {Math.ceil(visible.length / pageSize)}</span>
        <Button disabled={(page + 1) * pageSize >= visible.length} onClick={() => setPage(page + 1)}>Next</Button>
      </div>}
    </div>
  </Overlay>
}

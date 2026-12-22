import { useEffect, useRef, useState } from "react"
import { Button, Notice, Overlay } from "./components"
import { call, dayLabel, documentName, errorText, money } from "./data"
import type { Amounts, DocumentKind, FilingFrequency, FilingIssue } from "./data"
import { ReportExport } from "./report-export"
import { GstFilingRecord } from "./gst-filing-record"
import type { ExportReport, ReportColumn, ReportContext } from "./report-export"

const periodSections = {
  taxable_outward: "3.1(a) Taxable outward supplies",
  nil_exempt: "3.1(c) Nil-rated and exempt outward supplies",
  reverse_charge_due: "3.1(d) Inward supplies liable to reverse charge",
  non_gst: "3.1(e) Non-GST outward supplies",
  interstate_unregistered: "3.2 Interstate sales to unregistered customers",
  reverse_charge_settled: "Reverse-charge settlements posted",
  claimed_rcm_itc: "4(A)(3) Reverse-charge ITC claims recorded",
  claimed_other_itc: "4(A)(5) Other purchase ITC claims recorded",
} as const
const reviewSections = {
  reviewed_rcm_itc: "Reviewed reverse-charge ITC available to claim",
  reviewed_other_itc: "Reviewed other purchase ITC available to claim",
  itc_pending_review: "ITC pending eligibility review",
  itc_awaiting_rcm_payment: "ITC awaiting reverse-charge payment",
} as const
const labels = { ...periodSections, ...reviewSections }
type Section = keyof typeof labels
type SourceKind = Exclude<DocumentKind, "payment">
type Breakdown = { section: Section; placeOfSupply: string | null; amounts: Amounts }
type Summary = Breakdown & { records: number }
type Detail = Breakdown & {
  id: string; kind: SourceKind; number: string; date: string; party: string; postingReference: string | null
}
export type Gstr3bReport = {
  from: string; through: string; filingMonth: string; itcAsOf: string; frequency: FilingFrequency
  summary: Summary[]; details: Detail[]; issues: FilingIssue[]
}

const amountColumns: ReportColumn[] = [
  ["value", "Taxable or supply value", "paise"], ["igst", "IGST", "paise"],
  ["cgst", "CGST", "paise"], ["sgst", "SGST / UTGST", "paise"],
]
const zero: Amounts = { netPaise: 0, igstPaise: 0, cgstPaise: 0, sgstPaise: 0, utgstPaise: 0 }
const amountValues = (a: Amounts) => [a.netPaise, a.igstPaise, a.cgstPaise, a.sgstPaise + a.utgstPaise]
const summaryKey = (row: Summary) => [row.section, row.placeOfSupply].join("/")
const filingRange = (report: Gstr3bReport) => `${dayLabel(report.from)} to ${dayLabel(report.through)} · ${report.frequency === "quarterly" ? "Quarterly" : "Monthly"}`
const scope = "Covers LedgerLit transactions and recorded claims. Reconcile with the GST Portal and include any adjustments made outside LedgerLit."

function summaryRows(report: Gstr3bReport, sections: Section[]): Summary[] {
  return sections.flatMap(section => {
    const matches = report.summary.filter(row => row.section === section)
    return matches.length ? matches : [{ section, placeOfSupply: null, amounts: zero, records: 0 }]
  })
}

export function gstr3bExport(report: Gstr3bReport, context: ReportContext): ExportReport {
  const period = summaryRows(report, Object.keys(periodSections) as Section[])
  const review = summaryRows(report, Object.keys(reviewSections) as Section[])
  const columns: ReportColumn[] = [["section", "Section"], ["pos", "Place of supply code"], ...amountColumns, ["records", "Records"]]
  const rows = (items: Summary[]) => items.map(row => [
    labels[row.section], row.placeOfSupply, ...amountValues(row.amounts), row.records,
  ])
  return {
    ...context, id: "gstr-3b-working-report", title: "GSTR-3B working report", filePeriod: report.filingMonth.slice(0, 7),
    details: { "Filing period": filingRange(report), "ITC review as of": dayLabel(report.itcAsOf), "Coverage": scope },
    columns, rows: rows([...period, ...review]),
    worksheets: [{
      name: "Source records",
      columns: [["section", "Section"], ["type", "Document type"], ["number", "Document number"], ["date", "Document or posting date"],
        ["party", "Party"], ["pos", "Place of supply code"], ["posting", "Settlement or filing reference"], ...amountColumns],
      rows: report.details.map(row => [
        labels[row.section], documentName[row.kind], row.number, row.date, row.party, row.placeOfSupply, row.postingReference,
        ...amountValues(row.amounts),
      ]),
    }, {
      name: "Review issues",
      columns: [["document", "Document"], ["line", "Line"], ["issue", "Issue"]],
      rows: report.issues.map(issue => [issue.documentNumber, issue.linePosition, issue.message]),
    }],
  }
}

function SummaryTable({ rows, selected, select }: { rows: Summary[]; selected: Summary | null; select: (row: Summary) => void }) {
  return <div className="table-scroll"><table className="ledger-table detail-table">
    <thead><tr><th>Section</th>{amountColumns.map(([key, label]) => <th key={key} className="numeric">{label}</th>)}
      <th className="numeric">Sources</th></tr></thead>
    <tbody>{rows.map(row => <tr key={summaryKey(row)}>
      <td>{labels[row.section]}{row.placeOfSupply && <><br /><small>Place of supply code {row.placeOfSupply}</small></>}</td>
      {amountValues(row.amounts).map((value, i) => <td key={amountColumns[i][0]} className="numeric">{money(value)}</td>)}
      <td className="numeric">{row.records > 0
        ? <Button aria-label={`View ${row.records} source records for ${labels[row.section]}${row.placeOfSupply ? `, state ${row.placeOfSupply}` : ""}`}
            aria-pressed={selected !== null && summaryKey(selected) === summaryKey(row)} onClick={() => select(row)}>{row.records}</Button>
        : "—"}</td>
    </tr>)}</tbody>
  </table></div>
}

export function Gstr3bWorkingReport({ month, context, onClose, openDocument, canWrite }: {
  month: string; context: ReportContext; onClose: () => void; openDocument: (id: string, kind: SourceKind) => Promise<void>; canWrite: boolean
}) {
  const [report, setReport] = useState<Gstr3bReport | null>(null)
  const [readError, setReadError] = useState("")
  const [openError, setOpenError] = useState("")
  const [selected, setSelected] = useState<Summary | null>(null)
  const [limit, setLimit] = useState(25)
  const sourceHeading = useRef<HTMLHeadingElement>(null)
  useEffect(() => {
    let active = true
    call<Gstr3bReport>("gstr3b_working_report", { month: month + "-01" }).then(
      data => { if (active) setReport(data) },
      reason => { if (active) setReadError(errorText(reason)) },
    )
    return () => { active = false }
  }, [month])
  useEffect(() => { if (selected) sourceHeading.current?.focus() }, [selected])

  const period = report ? summaryRows(report, Object.keys(periodSections) as Section[]) : []
  const review = report ? summaryRows(report, Object.keys(reviewSections) as Section[]) : []
  const taxFor = (section: Section) => amountValues(period.find(row => row.section === section)?.amounts ?? zero)
    .slice(1).reduce((sum, value) => sum + value, 0)
  const details = selected && report ? report.details.filter(row =>
    row.section === selected.section && (!selected.placeOfSupply || selected.placeOfSupply === row.placeOfSupply)) : []
  function select(row: Summary) {
    setOpenError("")
    setLimit(25)
    setSelected(row)
  }

  return <Overlay wide title="GSTR-3B working report" subtitle={report ? filingRange(report) : context.companyName} onClose={onClose}>
    <div className="drawer-body stack">
      {readError && <Notice danger>{readError}</Notice>}
      {!report && !readError && <p className="subtle" role="status">Reading filing-period records…</p>}
      {report && <>
        <div className="inline-form"><p className="subtle">{scope}</p>
          <ReportExport load={() => gstr3bExport(report, context)} /></div>
        {report.issues.length > 0 && <Notice danger>
          <details><summary>Review {report.issues.length} {report.issues.length === 1 ? "issue" : "issues"} before using the totals</summary>
            <ul>{report.issues.map((issue, i) => <li key={i}>
              {[issue.documentNumber, issue.linePosition && `line ${issue.linePosition}`, issue.message].filter(Boolean).join(" · ")}
            </li>)}</ul>
          </details>
        </Notice>}
        <h3>Filing-period activity</h3>
        <SummaryTable rows={period} selected={selected} select={select} />
        <GstFilingRecord form="gstr3b" month={month} canWrite={canWrite}
          working={{ outwardTaxPaise: taxFor("taxable_outward"), reverseChargePaise: taxFor("reverse_charge_due") }} />
        <h3>ITC review as of {dayLabel(report.itcAsOf)}</h3>
        <p className="subtle">Open amounts on bills dated through the end of the selected filing period.</p>
        <SummaryTable rows={review} selected={selected} select={select} />
        {selected && <section className="stack" aria-label="Source records">
          <h3 ref={sourceHeading} tabIndex={-1}>Source records · {labels[selected.section]}{selected.placeOfSupply && ` · State ${selected.placeOfSupply}`}</h3>
          {openError && <Notice danger>{openError}</Notice>}
          <div className="table-scroll"><table className="ledger-table detail-table">
            <thead><tr><th>Document</th><th>Party</th><th>Document or posting date</th>
              {amountColumns.map(([key, label]) => <th key={key} className="numeric">{label}</th>)}</tr></thead>
            <tbody>{details.slice(0, limit).map((row, i) => <tr key={i}>
              <td><Button onClick={() => { setOpenError(""); void openDocument(row.id, row.kind).catch(reason => setOpenError(errorText(reason))) }}>{row.number}</Button>
                <br /><small>{documentName[row.kind]}{row.postingReference && ` · ${row.postingReference}`}</small></td>
              <td>{row.party}</td><td>{dayLabel(row.date)}</td>
              {amountValues(row.amounts).map((value, j) => <td key={amountColumns[j][0]} className="numeric">{money(value)}</td>)}
            </tr>)}</tbody>
          </table></div>
          {details.length > limit && <Button onClick={() => setLimit(limit + 25)}>Show more source records</Button>}
        </section>}
      </>}
    </div>
  </Overlay>
}

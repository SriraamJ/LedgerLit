import { useEffect, useRef, useState } from "react"
import { createPortal, flushSync } from "react-dom"
import { DownloadSimpleIcon } from "@phosphor-icons/react"
import { Button, Notice } from "./components"
import { errorText } from "./data"
import "./document-print.css"

export type ReportCell = string | number | null
export type ReportUnit = "paise" | "milli" | "bps"
export type ReportColumn = [key: string, label: string, unit?: ReportUnit]
export type ReportContext = { companyName: string; gstin?: string | null; sample?: boolean }
export type ExportReport = ReportContext & {
  id: string
  title: string
  filePeriod?: string
  details?: Record<string, string>
  totals?: { key: string; label: string; value: number; unit?: ReportUnit }[]
  columns: ReportColumn[]
  rows: ReportCell[][]
  worksheetName?: string
  worksheets?: { name: string; columns: ReportColumn[]; rows: ReportCell[][] }[]
}

export function fixedReportValue(value: number, unit: ReportUnit) {
  if (!Number.isSafeInteger(value)) throw new Error("A report amount exceeds the supported range.")
  const scale = unit === "milli" ? 3 : 2
  const digits = String(Math.abs(value)).padStart(scale + 1, "0")
  return `${value < 0 ? "-" : ""}${digits.slice(0, -scale)}.${digits.slice(-scale)}`
}

export function reportDetails(report: ExportReport) {
  return {
    Company: report.companyName,
    ...(report.gstin ? { GSTIN: report.gstin } : {}),
    ...(report.sample ? { Workspace: "Sample data" } : {}),
    ...report.details,
  }
}

function jsonReport(report: ExportReport) {
  return JSON.stringify({
    report: report.id,
    companyName: report.companyName,
    gstin: report.gstin ?? null,
    sample: report.sample ?? false,
    filters: report.details ?? {},
    totals: Object.fromEntries((report.totals ?? []).map(({ key, value }) => [key, value])),
    rows: report.rows.map((row) => Object.fromEntries(report.columns.map(([key], index) => [key, row[index] ?? null]))),
  }, null, 2)
}

function downloadJson(report: ExportReport, filename: string) {
  const url = URL.createObjectURL(new Blob([jsonReport(report)], { type: "application/json" }))
  const link = document.createElement("a")
  link.href = url
  link.download = filename + ".json"
  document.body.append(link)
  link.click()
  link.remove()
  window.setTimeout(() => URL.revokeObjectURL(url), 1000)
}

function display(value: ReportCell, unit?: ReportUnit) {
  return typeof value === "number" && unit ? fixedReportValue(value, unit) : value ?? "—"
}

function PrintableReport({ report }: { report: ExportReport }) {
  return <article className={`print-document print-report${report.columns.length > 7 ? " print-report-wide" : ""}`}>
    <header className="print-heading"><div><h1>{report.title}</h1><p>{report.companyName}</p></div>
      <dl>{Object.entries(reportDetails(report)).filter(([key]) => key !== "Company").map(([key, value]) =>
        <div key={key}><dt>{key}</dt><dd>{value}</dd></div>)}</dl>
    </header>
    {!!report.totals?.length && <dl className="print-report-totals">{report.totals.map(({ key, label, value, unit }) =>
      <div key={key}><dt>{label}</dt><dd>{display(value, unit)}</dd></div>)}</dl>}
    {report.rows.length ? <table className="print-lines"><thead><tr>{report.columns.map(([key, label, unit]) =>
      <th key={key} scope="col" className={unit ? "print-number" : undefined}>{label}</th>)}</tr></thead>
      <tbody>{report.rows.map((row, index) => <tr key={index}>{report.columns.map(([key, , unit], column) =>
        <td key={key} className={unit ? "print-number" : undefined}>{display(row[column] ?? null, unit)}</td>)}</tr>)}</tbody>
    </table> : <p>No rows match this report.</p>}
  </article>
}

export function ReportExport({ load, disabled = false }: { load: () => ExportReport | Promise<ExportReport>; disabled?: boolean }) {
  const [format, setFormat] = useState("xlsx")
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const [print, setPrint] = useState<ExportReport | null>(null)
  const mounted = useRef(false)
  useEffect(() => {
    mounted.current = true
    const clearPrint = () => setPrint(null)
    window.addEventListener("afterprint", clearPrint)
    return () => {
      mounted.current = false
      window.removeEventListener("afterprint", clearPrint)
    }
  }, [])

  async function run() {
    if (busy || disabled) return
    setBusy(true)
    setError("")
    try {
      const report = await load()
      if (!mounted.current) return
      const filename = ["ledgerlit", report.sample ? "sample" : null, report.id, report.filePeriod].filter(Boolean).join("-")
      if (format === "xlsx") {
        const { saveReportWorkbook } = await import("./report-workbook")
        if (mounted.current) saveReportWorkbook(report, filename + ".xlsx")
      } else if (format === "json") {
        downloadJson(report, filename)
      } else {
        const originalTitle = document.title
        try {
          document.title = filename
          flushSync(() => setPrint(report))
          window.print()
        } catch (reason) {
          setPrint(null)
          throw reason
        } finally {
          document.title = originalTitle
        }
      }
    } catch (reason) { if (mounted.current) setError(errorText(reason)) }
    finally { if (mounted.current) setBusy(false) }
  }

  return <div className="report-export">
    <div className="page-actions">
      <div className="filter-select"><select aria-label="Export format" value={format} disabled={busy || disabled}
        onChange={(event) => { setFormat(event.target.value); setError("") }}>
        <option value="xlsx">Excel</option><option value="pdf">PDF</option><option value="json">JSON</option>
      </select></div>
      <Button disabled={busy || disabled} onClick={() => void run()}><DownloadSimpleIcon />{busy ? "Preparing…" : format === "pdf" ? "Print / Save PDF" : "Export report"}</Button>
    </div>
    {error && <Notice danger>{error}</Notice>}
    {print && createPortal(<PrintableReport report={print} />, document.body)}
  </div>
}

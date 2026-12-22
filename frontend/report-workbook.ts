import { utils, write, writeFileXLSX, type WorkSheet } from "xlsx"
import { fixedReportValue, reportDetails, type ExportReport, type ReportCell, type ReportUnit } from "./report-export"

function spreadsheetValue(value: ReportCell, unit?: ReportUnit) {
  if (typeof value !== "number" || !unit) return value
  const decimal = fixedReportValue(value, unit)
  // Excel displays at most 15 significant digits in a numeric cell.
  return Math.abs(value) >= 1e15 ? decimal : Number(decimal)
}

function setNumberFormat(sheet: WorkSheet, row: number, column: number, unit?: ReportUnit) {
  if (!unit) return
  const cell = sheet[utils.encode_cell({ r: row, c: column })]
  if (cell?.t === "n") cell.z = unit === "milli" ? "#,##0.000" : "#,##0.00"
}

function dataSheet({ rows, columns }: Pick<ExportReport, "rows" | "columns">) {
  if (rows.length >= 1_048_576) throw new Error("This report exceeds Excel’s row limit. Choose a smaller range or export JSON.")
  const sheet = utils.aoa_to_sheet([
    columns.map(([, title]) => title),
    ...rows.map((row) => columns.map(([, , unit], column) => spreadsheetValue(row[column] ?? null, unit))),
  ])
  sheet["!cols"] = columns.map(([, label, unit]) => ({ wch: Math.max(label.length + 3, unit ? 18 : 24) }))
  sheet["!autofilter"] = { ref: sheet["!ref"]! }
  for (const [index, [, , unit]] of columns.entries()) {
    if (unit) for (let row = 1; row <= rows.length; row++) setNumberFormat(sheet, row, index, unit)
  }
  return sheet
}

export function reportWorkbook(report: ExportReport) {
  const workbook = utils.book_new()
  const sheet = dataSheet(report)
  const details = Object.entries(reportDetails(report))
  const totals = report.totals ?? []
  const summary = utils.aoa_to_sheet([
    ["Report", report.title],
    ...details,
    ...totals.map(({ label, value, unit }) => [label, spreadsheetValue(value, unit)]),
  ])
  totals.forEach(({ unit }, index) => setNumberFormat(summary, index + details.length + 1, 1, unit))
  summary["!cols"] = [{ wch: 29 }, { wch: 40 }]
  utils.book_append_sheet(workbook, sheet, report.worksheetName ?? "Report")
  utils.book_append_sheet(workbook, summary, "Summary")
  for (const worksheet of report.worksheets ?? []) {
    utils.book_append_sheet(workbook, dataSheet(worksheet), worksheet.name)
  }
  return workbook
}

export function saveReportWorkbook(report: ExportReport, filename: string) {
  writeFileXLSX(reportWorkbook(report), filename, { compression: true })
}

export function reportWorkbookBytes(report: ExportReport): Uint8Array<ArrayBuffer> {
  const bytes: ArrayBuffer = write(reportWorkbook(report), { type: "array", bookType: "xlsx", compression: true })
  return new Uint8Array(bytes)
}

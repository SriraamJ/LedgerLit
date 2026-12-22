import { useEffect, useState } from "react"
import { Button, Empty, Field, Notice } from "./components"
import { call, dayLabel, decimalUnits, errorText, money } from "./data"

const columns = ["Date", "Description", "Amount", "Reference"]
type StatementInput = { date: string; description: string; amountPaise: number; reference: string }
type Statement = StatementInput & { id: string; matchId: string | null }
type BookLine = { id: string; date: string; description: string; amountPaise: number; matched: boolean }
type Reconciliation = {
  statement: Statement[]; book: BookLine[]; statementNetPaise: number; bookNetPaise: number; bookClosingPaise: number
}

function statementDate(input: string) {
  if (/^\d{4}-\d{2}-\d{2}$/.test(input)) return input
  const parsed = /^(\d{2})[-/](\d{2})[-/](\d{4})$/.exec(input)
  if (!parsed) throw new Error("Enter a date as YYYY-MM-DD or DD/MM/YYYY.")
  return `${parsed[3]}-${parsed[2]}-${parsed[1]}`
}

export async function readBankCsv(file: File): Promise<StatementInput[]> {
  if (file.size > 2_000_000) throw new Error("Choose a CSV file under 2 MB.")
  const { read, utils } = await import("xlsx")
  const text = (await file.text()).replace(/^\uFEFF/, "")
  const workbook = read(text, { type: "string", FS: ",", raw: true })
  const sheet = workbook.Sheets[workbook.SheetNames[0]]
  if (!sheet) throw new Error("The statement file is empty.")
  const lines = utils.sheet_to_json<string[]>(sheet, { header: 1, defval: "", raw: true, blankrows: false })
  const [headers, ...rows] = lines
  if (headers?.length !== columns.length || !columns.every((name, i) => headers[i].trim().toLowerCase() === name.toLowerCase())) {
    throw new Error("Use the CSV template and keep its column names in order.")
  }
  if (!rows.length || rows.length > 5000) throw new Error("Import between 1 and 5,000 statement entries at a time.")
  return rows.map((row, i) => {
    try {
      const [date, description, amount, reference] = row.map(value => String(value).trim())
      if (!description) throw new Error("Enter a description.")
      const signed = /^([+-]?)(\d+(?:\.\d{1,2})?)$/.exec(amount)
      if (!signed) throw new Error("Enter a signed rupee amount with up to two decimals.")
      const amountPaise = decimalUnits(signed[2], 2, "amount") * (signed[1] === "-" ? -1 : 1)
      if (!amountPaise) throw new Error("Enter a nonzero amount.")
      return { date: statementDate(date), description, amountPaise, reference }
    } catch (reason) { throw new Error(`Row ${i + 2}. ${errorText(reason)}`) }
  })
}

function downloadTemplate() {
  const url = URL.createObjectURL(new Blob([columns.join(",") + "\r\n"], { type: "text/csv" }))
  const link = document.createElement("a")
  link.href = url
  link.download = "ledgerlit-bank-statement-template.csv"
  link.click()
  window.setTimeout(() => URL.revokeObjectURL(url), 1000)
}

export function BankReconciliation({ month, canWrite }: { month: string; canWrite: boolean }) {
  const [data, setData] = useState<Reconciliation>()
  const [file, setFile] = useState<File>()
  const [refresh, setRefresh] = useState(0)
  const [error, setError] = useState("")
  const [notice, setNotice] = useState("")
  const [busy, setBusy] = useState(false)
  const [selection, setSelection] = useState<{ statementId: string; bookId: string }>()
  const fiscalMonth = month + "-01"

  useEffect(() => {
    let active = true
    call<Reconciliation>("get_bank_reconciliation", { month: fiscalMonth }).then(
      result => { if (active) setData(result) },
      reason => { if (active) setError(errorText(reason)) },
    )
    return () => { active = false }
  }, [fiscalMonth, refresh])

  async function importStatement() {
    if (busy || !file) return
    setBusy(true); setError(""); setNotice("")
    try {
      const input = await readBankCsv(file)
      const imported = await call<number>("import_bank_statement", { month: fiscalMonth, rows: input })
      setNotice(`${imported} new statement entries imported. ${input.length - imported} already present.`)
      setRefresh(current => current + 1)
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  async function match(statementId: string, journalId: string | null) {
    if (busy) return
    setBusy(true); setError(""); setNotice("")
    try {
      await call("set_bank_match", { statementId, journalId })
      setSelection(undefined)
      setNotice(journalId ? "Bank match saved." : "Bank match removed.")
      setRefresh(current => current + 1)
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  const unmatchedBook = data?.book.filter(row => !row.matched) ?? []
  const unmatchedStatement = data?.statement.filter(row => !row.matchId).length ?? 0
  const selected = data?.statement.find(row => row.id === selection?.statementId)
  const candidates = selected ? unmatchedBook.filter(row => row.amountPaise === selected.amountPaise) : []

  function choose(row: Statement) {
    const sameAmount = unmatchedBook.filter(entry => entry.amountPaise === row.amountPaise)
    const exact = sameAmount.filter(entry => entry.date === row.date ||
      Boolean(row.reference && entry.description.toLowerCase() === row.reference.toLowerCase()))
    setSelection({ statementId: row.id, bookId: exact.length === 1 ? exact[0].id : "" })
  }

  return <div className="drawer-body stack">
    {error && <Notice danger>{error}</Notice>}
    {notice && <p role="status">{notice}</p>}
    {canWrite && <section className="stack">
      <Field label="Bank statement CSV" hint="Use positive rupee amounts for deposits and negative amounts for withdrawals. Import one month of statements at a time.">
        <input type="file" accept=".csv,text/csv" onChange={event => setFile(event.target.files?.[0])} disabled={busy} />
      </Field>
      <div className="page-actions">
        <Button onClick={downloadTemplate}>Download CSV template</Button>
        <Button variant="primary" disabled={!file || busy} onClick={() => void importStatement()}>Import statement</Button>
      </div>
    </section>}
    {data && <>
      <dl className="document-totals">
        <div><dt>Statement activity</dt><dd>{money(data.statementNetPaise)}</dd></div>
        <div><dt>Bank book activity</dt><dd>{money(data.bookNetPaise)}</dd></div>
        <div><dt>Bank book closing balance</dt><dd>{money(data.bookClosingPaise)}</dd></div>
        <div><dt>Activity difference</dt><dd>{money(data.statementNetPaise - data.bookNetPaise)}</dd></div>
        <div><dt>Unmatched entries</dt><dd>{unmatchedStatement} statement · {unmatchedBook.length} bank book</dd></div>
      </dl>
      {selected && selection && <section className="stack" aria-label="Review bank match">
        <Field label={`Bank book entry for ${selected.description}`}>
          <select autoFocus value={selection.bookId} disabled={busy} onChange={event => setSelection({ ...selection, bookId: event.target.value })}>
            <option value="">Choose a bank book entry</option>
            {candidates.map(row => <option key={row.id} value={row.id}>{dayLabel(row.date)} · {row.description} · {money(row.amountPaise)}</option>)}
          </select>
        </Field>
        {!candidates.length && <Notice>No unmatched bank book entry has this amount in the selected month.</Notice>}
        <div className="page-actions"><Button disabled={busy} onClick={() => setSelection(undefined)}>Back</Button>
          <Button variant="primary" disabled={busy || !candidates.some(row => row.id === selection.bookId)}
            onClick={() => void match(selected.id, selection.bookId)}>Confirm match</Button></div>
      </section>}
      <h3>Statement entries</h3>
      {!data.statement.length ? <Empty title="No statement entries for this month" /> : <div className="table-scroll"><table className="ledger-table">
        <thead><tr><th>Date</th><th>Description</th><th className="numeric">Amount</th><th>Match</th></tr></thead>
        <tbody>{data.statement.map(row => <tr key={row.id}><td>{dayLabel(row.date)}</td><td>{row.description}
          {row.reference && <div className="subtle">{row.reference}</div>}</td><td className="numeric">{money(row.amountPaise)}</td>
          <td>{row.matchId ? <>Matched {canWrite && <Button disabled={busy} onClick={() => void match(row.id, null)}>Undo</Button>}</>
            : canWrite ? <Button disabled={busy} onClick={() => choose(row)}>Review match</Button> : "Unmatched"}</td></tr>)}</tbody>
      </table></div>}
      <h3>Unmatched bank book entries</h3>
      {!unmatchedBook.length ? <Empty title="No unmatched bank book entries" /> : <div className="table-scroll"><table className="ledger-table">
        <thead><tr><th>Date</th><th>Description</th><th className="numeric">Amount</th></tr></thead>
        <tbody>{unmatchedBook.map(row => <tr key={row.id}><td>{dayLabel(row.date)}</td><td>{row.description}</td>
          <td className="numeric">{money(row.amountPaise)}</td></tr>)}</tbody>
      </table></div>}
    </>}
    {!data && !error && <p role="status">Loading bank reconciliation…</p>}
  </div>
}

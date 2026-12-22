import { useEffect, useState } from "react"
import { Button, Field, Notice, Overlay } from "./components"
import { call, dayLabel, errorText, money } from "./data"

type Year = { id: string; startsOn: string; endsBefore: string; closedAt: string | null }
type DebitCredit = { debitPaise: number; creditPaise: number }
type ClosingRow = {
  accountCode: string; accountName: string; beforeClose: DebitCredit; entry: DebitCredit; nextOpening: DebitCredit
}
type Review = {
  year: Year; postingDate: string; profitOrLossPaise: number; rows: ClosingRow[]; token: string; reason: string | null
}

function balance(entry: DebitCredit) {
  if (entry.debitPaise) return `${money(entry.debitPaise)} Dr`
  if (entry.creditPaise) return `${money(entry.creditPaise)} Cr`
  return "—"
}

function yearLabel(year: Year) {
  const end = new Date(`${year.endsBefore}T00:00:00Z`)
  end.setUTCDate(end.getUTCDate() - 1)
  return `${dayLabel(year.startsOn)} to ${dayLabel(end.toISOString().slice(0, 10))}${year.closedAt ? " · Closed" : ""}`
}

export function YearEndClose({ day, canWrite, onClose, onPosted }: {
  day: string; canWrite: boolean; onClose: () => void; onPosted: () => void
}) {
  const [years, setYears] = useState<Year[]>([])
  const [yearId, setYearId] = useState("")
  const [review, setReview] = useState<Review | null>(null)
  const [reason, setReason] = useState("")
  const [confirmed, setConfirmed] = useState(false)
  const [loading, setLoading] = useState(true)
  const [posting, setPosting] = useState(false)
  const [error, setError] = useState("")

  useEffect(() => {
    let active = true
    call<Year[]>("list_financial_years").then(data => {
      if (!active) return
      setYears(data)
      setYearId([...data].reverse().find(year => !year.closedAt)?.id ?? data[0]?.id ?? "")
    }, reason => { if (active) setError(errorText(reason)) })
      .finally(() => { if (active) setLoading(false) })
    return () => { active = false }
  }, [])

  async function load() {
    if (!yearId || loading || posting) return
    setLoading(true)
    setReview(null)
    setConfirmed(false)
    setError("")
    try { setReview(await call<Review>("review_year_end", { yearId })) }
    catch (reason) { setError(errorText(reason)) }
    finally { setLoading(false) }
  }

  async function post() {
    if (!review || !confirmed || posting) return
    setPosting(true)
    setError("")
    try {
      await call("close_financial_year", { yearId: review.year.id, token: review.token, reason: reason.trim() })
      onPosted()
    } catch (reason) {
      setConfirmed(false)
      setError(errorText(reason))
    } finally { setPosting(false) }
  }

  const canClose = canWrite && review && !review.year.closedAt && day >= review.year.endsBefore
  return <Overlay title="Financial year close" wide busy={loading || posting} onClose={onClose}>
    <div className="drawer-body stack">
      <div className="inline-form">
        <Field label="Financial year"><select value={yearId} disabled={loading || posting} onChange={event => {
          setYearId(event.target.value); setReview(null); setReason(""); setConfirmed(false); setError("")
        }}>
          {!years.length && <option value="">{loading ? "Loading…" : "No financial years"}</option>}
          {years.map(year => <option key={year.id} value={year.id}>{yearLabel(year)}</option>)}
        </select></Field>
        <Button onClick={() => void load()} disabled={loading || posting || !yearId}>Review year-end</Button>
      </div>
      {error && <Notice danger>{error}</Notice>}
      {review && <>
        <dl className="detail-grid">
          <div><dt>{review.profitOrLossPaise < 0 ? "Loss transferred" : "Profit transferred"}</dt><dd>{money(Math.abs(review.profitOrLossPaise))}</dd></div>
          <div><dt>Closing entry date</dt><dd>{dayLabel(review.postingDate)}</dd></div>
          <div><dt>Next year starts</dt><dd>{dayLabel(review.year.endsBefore)}</dd></div>
        </dl>
        {review.year.closedAt && <p className="subtle">Closed on {dayLabel(review.year.closedAt)}. {review.reason}</p>}
        {review.rows.length ? <div className="table-scroll"><table className="ledger-table detail-table">
          <thead><tr><th>Account</th><th className="numeric">Before close</th><th className="numeric">Closing entry</th><th className="numeric">Next year opening</th></tr></thead>
          <tbody>{review.rows.map(row => <tr key={row.accountCode}><td>{row.accountName}</td>
            <td className="numeric">{balance(row.beforeClose)}</td><td className="numeric">{balance(row.entry)}</td>
            <td className="numeric">{balance(row.nextOpening)}</td></tr>)}</tbody>
        </table></div> : <p className="subtle">There are no balances to transfer.</p>}
        {!review.year.closedAt && day < review.year.endsBefore && <Notice>Closing becomes available on {dayLabel(review.year.endsBefore)}.</Notice>}
        {canClose && <>
          <Field label="Closing reason"><textarea rows={2} maxLength={500} value={reason} disabled={posting}
            onChange={event => { setReason(event.target.value); setConfirmed(false) }} /></Field>
          <label className="check-field"><input type="checkbox" checked={confirmed} disabled={posting}
            onChange={event => setConfirmed(event.target.checked)} />I confirm the reviewed balances and want to lock this financial year.</label>
        </>}
      </>}
    </div>
    <div className="drawer-actions">
      <Button disabled={posting} onClick={onClose}>Done</Button>
      {canClose && <Button variant="primary" disabled={!reason.trim() || !confirmed || posting || loading} onClick={() => void post()}>
        {posting ? "Closing…" : "Confirm year-end close"}
      </Button>}
    </div>
  </Overlay>
}

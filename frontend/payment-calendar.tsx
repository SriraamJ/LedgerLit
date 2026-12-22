import { useEffect, useState } from "react"
import { Button, Empty, Notice } from "./components"
import { call, dayLabel, errorText, money, type Outstanding, type RegisterRow } from "./data"
import type { PaymentStart } from "./payment-form"

const directions = ["customer_receipt", "supplier_payment"] as const
type Direction = typeof directions[number]
type DueBill = Outstanding & { direction: Direction }
type ScheduledBill = DueBill & { dueDate: string }
const directionLabels = { customer_receipt: "Customer receipts", supplier_payment: "Supplier payments" }

export function PaymentCalendar({ day, revision, onOpen, onRecordPayment }: {
  day: string
  revision: number
  onOpen: (row: RegisterRow) => void
  onRecordPayment?: (initial: PaymentStart) => void
}) {
  const [filter, setFilter] = useState<Direction | "all">("all")
  const [showUndated, setShowUndated] = useState(false)
  const [result, setResult] = useState<{ bills?: DueBill[]; error?: string }>({})
  useEffect(() => {
    let active = true
    setResult({})
    void Promise.all(directions.map(async direction => {
      const bills = await call<Outstanding[]>("list_outstanding_documents", {
        direction, asOf: day, partyId: null, limit: 100, offset: 0, allRows: true,
      })
      return bills.map(bill => ({ ...bill, direction }))
    })).then(([receipts, payments]) => {
      if (active) setResult({ bills: [...receipts, ...payments] })
    }, reason => {
      if (active) setResult({ error: errorText(reason) })
    })
    return () => { active = false }
  }, [day, revision])

  if (result.error) return <Notice danger>{result.error}</Notice>
  if (!result.bills) return <p role="status">Loading due payments…</p>
  const end = new Date(Date.parse(day) + 7 * 86400000).toISOString().slice(0, 10)
  const visible = result.bills.filter(bill => filter === "all" || bill.direction === filter)
  const scheduled = visible.filter((bill): bill is ScheduledBill => Boolean(bill.dueDate)).sort((a, b) =>
    a.dueDate.localeCompare(b.dueDate) || a.partyName.localeCompare(b.partyName) ||
    a.documentReference.localeCompare(b.documentReference))
  const undated = visible.filter(bill => !bill.dueDate && !bill.openingBalance).sort((a, b) =>
    a.documentDate.localeCompare(b.documentDate) || a.partyName.localeCompare(b.partyName) ||
    a.documentReference.localeCompare(b.documentReference))
  const sections: { title: string; rows: DueBill[] }[] = showUndated
    ? [{ title: "No due date", rows: undated }]
    : [
      { title: "Overdue", rows: scheduled.filter(bill => bill.dueDate < day) },
      { title: "Due today", rows: scheduled.filter(bill => bill.dueDate === day) },
      { title: "Next 7 days", rows: scheduled.filter(bill => bill.dueDate > day && bill.dueDate <= end) },
  ]

  return <div className="stack">
    <div className="page-actions">
      {(["all", ...directions] as const).map(direction => <Button key={direction}
        aria-pressed={direction === filter} variant={direction === filter ? "primary" : "secondary"}
        onClick={() => setFilter(direction)}>{direction === "all" ? "All payments" : directionLabels[direction]}</Button>)}
      <Button aria-pressed={showUndated} variant={showUndated ? "primary" : "secondary"}
        onClick={() => setShowUndated(visible => !visible)}>No due date ({undated.length})</Button>
    </div>
    {sections.map(({ title, rows }) => <section key={title} className="panel" aria-label={title}>
      <div className="panel-head"><h2>{title}</h2>
        <div className="page-actions">{directions.filter(direction => filter === "all" || filter === direction).map(direction =>
          <span key={direction} className="subtle">{directionLabels[direction]} <strong>{money(rows.reduce((total, bill) =>
            bill.direction === direction ? total + bill.outstandingPaise : total, 0))}</strong></span>)}</div>
      </div>
      {rows.length ? <div className="table-scroll"><table className="ledger-table">
        <thead><tr><th scope="col">{showUndated ? "Bill date" : "Due date"}</th><th scope="col">Document</th><th scope="col">Party</th>
          <th scope="col">Type</th><th scope="col" className="numeric">Outstanding</th>
          {onRecordPayment && <th scope="col">Actions</th>}</tr></thead>
        <tbody>{rows.map(bill => <tr key={`${bill.direction}/${bill.documentId}`}>
          <td>{dayLabel(showUndated ? bill.documentDate : bill.dueDate ?? bill.documentDate)}</td>
          <td>{bill.openingBalance ? bill.documentReference : <button className="document-link" onClick={() => onOpen({
            id: bill.documentId,
            kind: bill.direction === "customer_receipt" ? "sale" : "purchase",
            reference: bill.documentReference,
            date: bill.documentDate,
            party: bill.partyName,
            totalPaise: bill.totalPaise,
            dueDate: bill.dueDate,
          })}>{bill.documentReference}</button>}</td>
          <td>{bill.partyName}</td>
          <td>{bill.direction === "customer_receipt" ? "Incoming" : "Outgoing"}</td>
          <td className="numeric">{money(bill.outstandingPaise)}</td>
          {onRecordPayment && <td><Button aria-label={`Record payment for ${bill.documentReference}`}
            onClick={() => onRecordPayment({ direction: bill.direction, partyId: bill.partyId, documentId: bill.documentId })}>Record payment</Button></td>}
        </tr>)}</tbody>
      </table></div> : <Empty title={showUndated ? "No unpaid bills without a due date" : "No payments due in this period"} />}
    </section>)}
  </div>
}

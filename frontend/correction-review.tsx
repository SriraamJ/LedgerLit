import { useEffect, useRef } from "react"
import { dayLabel, money, quantity } from "./data"

export type CorrectionSide = {
  id: string; reference: string; date: string; dueDate: string | null
  party: { name: string }; placeOfSupply: string
  netPaise: number; gstPaise: number; totalPaise: number; balancePaise: number
  lines: Array<{ productName: string; quantityMilli: number; netPaise: number; tax: Record<string, number> }>
}
export type Correction = { original: CorrectionSide; replacement: CorrectionSide; reviewToken: string; posted: boolean }

export function CorrectionReview({ correction }: { correction: Correction }) {
  const { original, replacement } = correction
  const section = useRef<HTMLElement>(null)
  useEffect(() => section.current?.focus(), [])
  return <section ref={section} tabIndex={-1} className="stack" aria-label="Correction review">
    <h3>Review correction</h3>
    <div className="table-scroll"><table className="ledger-table">
      <thead><tr><th>Field</th><th>Original</th><th>Replacement</th></tr></thead>
      <tbody>{[
        ["Reference", original.reference, replacement.reference],
        ["Party", original.party.name, replacement.party.name],
        ["Bill date", dayLabel(original.date), dayLabel(replacement.date)],
        ["Due date", original.dueDate ? dayLabel(original.dueDate) : "—", replacement.dueDate ? dayLabel(replacement.dueDate) : "—"],
        ["Net value", money(original.netPaise), money(replacement.netPaise)],
        ["GST", money(original.gstPaise), money(replacement.gstPaise)],
        ["Total", money(original.totalPaise), money(replacement.totalPaise)],
        ["Outstanding balance", money(original.balancePaise), money(replacement.balancePaise)],
      ].map(([label, before, after]) => <tr key={label}><th scope="row">{label}</th><td>{before}</td><td>{after}</td></tr>)}</tbody>
    </table></div>
    <div className="fields-two">{[original, replacement].map((side, index) => <div key={side.id}>
      <h4>{index === 0 ? "Original items" : "Replacement items"}</h4>
      <ul>{side.lines.map((line, position) => <li key={position}>
        {line.productName} · {quantity(line.quantityMilli)} · {money(line.netPaise)}
      </li>)}</ul>
    </div>)}</div>
  </section>
}

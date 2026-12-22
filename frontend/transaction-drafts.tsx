import { useEffect, useState } from "react"
import { Button, Empty, Notice } from "./components"
import { call, dayLabel, errorText, type SaleTreatment } from "./data"

export type DraftKind = "sale" | "purchase"
export type DraftLine = {
  key: string; productId: string; search: string; quantity: string; price: string
  rate: string; discount: string; treatment: SaleTreatment; itcStatus: "eligible" | "ineligible" | "blocked"
  supplierBatchNumber?: string; expiryDate?: string
}
export type DraftData = {
  partyId: string; saleType: string; customerName: string; customerPhone: string; customerGstin: string
  customerState: string; customerAddress: string; supplierName: string; paymentMode: string; cash: string
  bank: string; partySearch: string; date: string; dueDate?: string; pos: string; seriesId: string; reference: string; rcm: boolean
  locationId: string; lines: DraftLine[]; replacementReference: string | null; cashRequestId: string; bankRequestId: string
  correctionOriginalId?: string
  quotationId?: string
  quotationReference?: string
  salesOrderId?: string
  salesOrderReference?: string
  branchId?: string
  salespersonId?: string
  customerPricing?: boolean
  creditOverrideReason?: string
}
type DraftSummary = {
  id: string; kind: DraftKind; partyName: string; date: string; reference: string; updatedAt: string; revision: number
}
export type SavedDraft = DraftSummary & { data: DraftData }

function draftTitle(row: DraftSummary) {
  return row.partyName || (row.kind === "sale" ? "Untitled sales invoice" : "Untitled purchase bill")
}

export function TransactionDrafts({ kind, onOpen, onBusy }: {
  kind: DraftKind; onOpen: (draft: SavedDraft) => void; onBusy: (busy: boolean) => void
}) {
  const [rows, setRows] = useState<DraftSummary[] | null>(null)
  const [error, setError] = useState("")
  const [confirm, setConfirm] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [refresh, setRefresh] = useState(0)

  useEffect(() => {
    let active = true
    call<DraftSummary[]>("list_transaction_drafts", { kind }).then(
      result => { if (active) setRows(result) },
      reason => { if (active) setError(errorText(reason)) },
    )
    return () => { active = false }
  }, [kind, refresh])

  async function act(row: DraftSummary, discard: boolean) {
    if (busy) return
    setBusy(true)
    onBusy(true)
    setError("")
    try {
      if (discard) {
        await call("discard_transaction_draft", { kind, id: row.id, revision: row.revision })
        setRows(current => current?.filter(entry => entry.id !== row.id) ?? [])
        setConfirm(null)
      } else {
        onOpen(await call<SavedDraft>("get_transaction_draft", { id: row.id }))
      }
    } catch (reason) {
      setError(errorText(reason))
      setConfirm(null)
      setRefresh(current => current + 1)
    } finally { setBusy(false); onBusy(false) }
  }

  return <div className="drawer-body">
    {error && <Notice danger>{error}</Notice>}
    {rows === null ? (!error && <p role="status">Loading drafts…</p>)
      : !rows.length ? <Empty title="No saved drafts">Edits to a new bill or correction are saved here until you post or discard the draft.</Empty>
      : <div className="table-scroll"><table className="ledger-table"><thead><tr>
        <th scope="col">Draft</th><th scope="col">Bill date</th><th scope="col">Last saved</th><th scope="col">Actions</th>
      </tr></thead><tbody>{rows.map(row => <tr key={row.id}>
        <td className="amount">{draftTitle(row)}{row.reference && <div className="subtle">{row.reference}</div>}</td>
        <td>{row.date ? dayLabel(row.date) : "—"}</td>
        <td>{new Date(row.updatedAt).toLocaleString("en-IN", { dateStyle: "medium", timeStyle: "short" })}</td>
        <td><div className="page-actions">{confirm === row.id ? <>
          <Button variant="danger" disabled={busy} onClick={() => void act(row, true)}>Discard draft</Button>
          <Button disabled={busy} onClick={() => setConfirm(null)}>Keep draft</Button>
        </> : <>
          <Button disabled={busy} onClick={() => void act(row, false)} aria-label={`Continue ${draftTitle(row)}`}>Continue</Button>
          <Button variant="quiet" disabled={busy} onClick={() => setConfirm(row.id)} aria-label={`Discard ${draftTitle(row)}`}>Discard</Button>
        </>}</div></td>
      </tr>)}</tbody></table></div>}
  </div>
}

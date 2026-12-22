import { useState, type FormEvent } from "react"
import { Button, Field, Notice } from "./components"
import { call, dayLabel, decimalUnits, errorText, money, quantity, type RegisterRow, type Workspace } from "./data"

export interface CreditNoteResult {
  id: string; invoiceId: string; noteNumber: string; noteDate: string
  netPaise: number; taxPaise: number; totalPaise: number
  receivableCreditPaise: number; refundPayablePaise: number; stockRestoredPaise: number
}

type Adjustment = "goods_return" | "price_correction"
type LineDraft = { kind: Adjustment; value: string }
type CreditNoteInput = {
  requestId: string; invoiceId: string; seriesId: string; noteDate: string; reason: string
  taxTreatment: { kind: "commercial" } | { kind: "gst"; eligibilityReference: string; annualReturnFiledOn: string | null }
  lines: { linePosition: number; adjustment: { kind: "goods_return"; quantityMilli: number } | { kind: "price_correction"; netPaise: number } }[]
}

export function CreditNoteForm({ row, snapshot, day, workspace, refreshWorkspace, onPosted, onBack, busy, setBusy }: {
  row: RegisterRow; snapshot: Record<string, unknown>; day: string; workspace: Workspace
  refreshWorkspace: () => Promise<void>; onPosted: (note: CreditNoteResult) => void; onBack: () => void; setBusy: (busy: boolean) => void; busy: boolean
}) {
  const [date, setDate] = useState(day)
  const [seriesId, setSeriesId] = useState("")
  const [addingSeries, setAddingSeries] = useState(false)
  const [prefix, setPrefix] = useState("CN")
  const [gst, setGst] = useState(false)
  const [adjustments, setAdjustments] = useState<Record<number, LineDraft>>({})
  const [review, setReview] = useState<{ input: CreditNoteInput; result: CreditNoteResult } | null>(null)
  const [error, setError] = useState("")
  const originalLines = snapshot.lines as Record<string, unknown>[]
  const series = (workspace.creditSeries ?? []).filter((item) => item.startsOn <= date && date < item.endsBefore)
  const selectedSeries = series.find((item) => item.id === seriesId) ?? series[0]

  function changeLine(position: number, draft?: LineDraft) {
    setAdjustments((previous) => {
      const next = { ...previous }
      if (draft) next[position] = draft
      else delete next[position]
      return next
    })
  }

  async function createSeries() {
    if (!prefix.trim() || !date) return
    setBusy(true)
    setError("")
    try {
      const id = await call<string>("create_credit_note_series", { date, prefix })
      setAddingSeries(false)
      setSeriesId(id)
      await refreshWorkspace()
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy || review) return
    const form = new FormData(event.currentTarget)
    const field = (name: string) => String(form.get(name) ?? "").trim()
    setBusy(true)
    setError("")
    try {
      if (!selectedSeries) throw new Error("Choose a credit note series for the posting date.")
      const lines: CreditNoteInput["lines"] = Object.entries(adjustments).map(([position, draft]) => ({
        linePosition: Number(position),
        adjustment: draft.kind === "goods_return"
          ? { kind: "goods_return", quantityMilli: decimalUnits(draft.value, 3, "return quantity") }
          : { kind: "price_correction", netPaise: decimalUnits(draft.value, 2, "credit amount") },
      }))
      const input: CreditNoteInput = {
        requestId: crypto.randomUUID(), invoiceId: row.id, seriesId: selectedSeries.id, noteDate: date, reason: field("reason"), lines,
        taxTreatment: gst ? { kind: "gst", eligibilityReference: field("reference"), annualReturnFiledOn: field("annualReturn") || null } : { kind: "commercial" },
      }
      setReview({ input, result: await call<CreditNoteResult>("preview_sales_credit_note", { input }) })
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  async function post() {
    if (busy || !review) return
    setBusy(true)
    setError("")
    try {
      onPosted(await call<CreditNoteResult>("post_sales_credit_note", { input: review.input, reviewed: review.result }))
    } catch (reason) {
      const message = errorText(reason)
      if (message.includes("since review")) setReview(null)
      setError(message)
    } finally { setBusy(false) }
  }

  return <form className="drawer-form" onSubmit={(event) => void submit(event)} onChange={() => { setReview(null); setError("") }}>
    <div className="drawer-body">
      <dl className="detail-grid"><div><dt>Original invoice</dt><dd>{row.reference} · {dayLabel(row.date)}</dd></div><div><dt>Customer</dt><dd>{row.party}</dd></div></dl>
      {error && <Notice danger>{error}</Notice>}
      <div className="fields-two">
        <Field label="Credit note date"><input type="date" min={row.date} max={day} required value={date} disabled={busy} onChange={(event) => setDate(event.target.value)} /></Field>
        <Field label="Credit note series"><select required disabled={busy || !series.length} value={selectedSeries?.id ?? ""} onChange={(event) => setSeriesId(event.target.value)}>
          {!series.length && <option value="">No series for this date</option>}
          {series.map((item) => <option key={item.id} value={item.id}>{item.prefix}</option>)}
        </select></Field>
      </div>
      {!addingSeries && <div><Button variant="quiet" disabled={busy} onClick={() => setAddingSeries(true)}>Add credit note series</Button></div>}
      {addingSeries && <div className="inline-form">
        <Field label="Series prefix"><input value={prefix} maxLength={8} disabled={busy} onChange={(event) => setPrefix(event.target.value)} /></Field>
        <Button onClick={() => void createSeries()} disabled={busy || !prefix.trim() || date < row.date || date > day}>Save series</Button>
        <Button variant="quiet" disabled={busy} onClick={() => setAddingSeries(false)}>Cancel</Button>
      </div>}
      <Field label="Reason"><textarea name="reason" required maxLength={1000} rows={2} disabled={busy} /></Field>
      <Field label="Tax treatment"><select value={gst ? "gst" : "commercial"} disabled={busy} onChange={(event) => setGst(event.target.value === "gst")}>
        <option value="commercial">Commercial credit</option>
        {(snapshot.documentType === "tax_invoice" || snapshot.documentType === "invoice_cum_bill_of_supply") && <option value="gst">GST adjustment</option>}
      </select></Field>
      {gst && <div className="fields-two">
        <Field label="GST eligibility review reference"><input name="reference" maxLength={200} required disabled={busy} /></Field>
        <Field label="Annual return filing date" hint="If already filed"><input name="annualReturn" type="date" max={day} disabled={busy} /></Field>
      </div>}
      <h3>Invoice items</h3>
      {originalLines.map((line, index) => {
        const position = index + 1
        const draft = adjustments[position]
        const name = String(line.productName ?? "Item")
        return <div className="entry-line" key={position}>
          <label className="check-field"><input type="checkbox" checked={!!draft} disabled={busy}
            onChange={(event) => changeLine(position, event.target.checked ? { kind: "goods_return", value: "" } : undefined)} />{position}. {name}</label>
          <p className="subtle">Originally invoiced {quantity(Number(line.quantityMilli))} · {money(Number(line.netPaise))} before GST</p>
          {draft && <div className="fields-two">
            <Field label={`Adjustment for line ${position}`}><select value={draft.kind} disabled={busy}
              onChange={(event) => changeLine(position, { kind: event.target.value as Adjustment, value: "" })}>
              <option value="goods_return">Goods return</option><option value="price_correction">Price correction</option>
            </select></Field>
            <Field label={draft.kind === "goods_return" ? `Return quantity for line ${position}` : `Credit amount for line ${position} (₹)`}>
              <input inputMode="decimal" required disabled={busy} value={draft.value} onChange={(event) => changeLine(position, { ...draft, value: event.target.value })} />
            </Field>
          </div>}
        </div>
      })}
      {review && <section aria-label="Credit note review">
        <h3>Review credit note</h3>
        <dl className="document-totals">
          <div><dt>Net credit</dt><dd>{money(review.result.netPaise)}</dd></div>
          <div><dt>GST credit</dt><dd>{money(review.result.taxPaise)}</dd></div>
          <div><dt>Reduces customer balance</dt><dd>{money(review.result.receivableCreditPaise)}</dd></div>
          {review.result.refundPayablePaise > 0 && <div><dt>Refund payable</dt><dd>{money(review.result.refundPayablePaise)}</dd></div>}
          <div className="document-grand"><dt>Total credit</dt><dd>{money(review.result.totalPaise)}</dd></div>
        </dl>
      </section>}
    </div>
    <div className="drawer-actions">
      <Button disabled={busy} onClick={onBack}>Back to invoice</Button>
      {review
        ? <Button variant="primary" disabled={busy} onClick={() => void post()}>{busy ? "Posting…" : "Post credit note"}</Button>
        : <Button variant="primary" type="submit" disabled={busy || !selectedSeries || !Object.keys(adjustments).length}>{busy ? "Working…" : "Review credit note"}</Button>}
    </div>
  </form>
}

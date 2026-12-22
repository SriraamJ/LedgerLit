import { useEffect, useState, type FormEvent } from "react"
import { Button, Empty, Field, Notice, Overlay } from "./components"
import { call, dayLabel, decimalUnits, errorText, money, quantity, saleTreatments, titleCase, type SaleTreatment, type Workspace } from "./data"
import { defaultLocalTax, gstStateLabel, gstStates } from "./gst-states"
import { QuotationDelivery } from "./quotation-delivery"
import { ReportExport, type ExportReport } from "./report-export"
import { quotationReport, type QuoteReportKind } from "./quotation-reports"

type Status = "draft" | "sent" | "accepted" | "rejected" | "cancelled" | "expired"
type QuoteLine = {
  productId: string; productName: string; uqc: string | null; hsnSac?: string | null; quantityMilli: number; unitPricePaise: number
  discountPaise: number; treatment: SaleTreatment; gstBps: number; netPaise: number; gstPaise: number
}
export type Quotation = {
  id: string; reference: string; revision: number; status: Status; customerId: string; customerName: string
  placeOfSupply: string; issuedOn: string; validUntil: string; terms: string; lines: QuoteLine[]
  netPaise: number; gstPaise: number; totalPaise: number; invoiceId: string | null; invoiceNumber: string | null
  customerAddress?: string | null; customerGstin?: string | null; followUpOn?: string | null; invoiceDate?: string | null
  activeSalesOrderId?: string
}
type History = { recordedAt: string; quotation: Quotation }
type Editor = { source?: Quotation; copy?: boolean }
type Entry = { key: string; productId: string; quantity: string; price: string; discount: string; treatment: SaleTreatment }

const blankLine = (): Entry => ({ key: crypto.randomUUID(), productId: "", quantity: "1", price: "", discount: "0", treatment: "taxable" })
const statusLabel = (quote: Quotation) => quote.invoiceId ? "Invoiced" : titleCase(quote.status)
const followUpDue = (quote: Quotation, day: string) => Boolean(quote.followUpOn && quote.followUpOn <= day
  && !quote.invoiceId && quote.status !== "cancelled" && quote.status !== "rejected")

export function Quotations({ workspace, day, canWrite, booksRevision, onInvoice, onOrder, openOrder }: {
  workspace: Workspace; day: string; canWrite: boolean; booksRevision: number; onInvoice: (quote: Quotation) => void
  onOrder: (quote: Quotation) => void; openOrder: (id: string) => void
}) {
  const [rows, setRows] = useState<Quotation[] | null>(null)
  const [customer, setCustomer] = useState("")
  const [status, setStatus] = useState("")
  const [dueOnly, setDueOnly] = useState(false)
  const [opened, setOpened] = useState<string>()
  const [editor, setEditor] = useState<Editor>()
  const [revision, setRevision] = useState(0)
  const [history, setHistory] = useState<History[] | null>(null)
  const [historyOpen, setHistoryOpen] = useState(false)
  const [error, setError] = useState("")
  const [busy, setBusy] = useState(false)
  const [cancel, setCancel] = useState(false)
  const customers = workspace.parties.filter(party => party.kind === "customer")
  const quote = rows?.find(row => row.id === opened)
  const dueCount = (rows ?? []).filter(row => followUpDue(row, day)).length
  const visible = rows?.filter(row => (!customer || row.customerId === customer)
    && (!status || (status === "invoiced" ? row.invoiceId != null : !row.invoiceId && row.status === status))
    && (!dueOnly || followUpDue(row, day)))

  useEffect(() => {
    let active = true
    call<Quotation[]>("list_quotations").then(
      data => { if (active) setRows(data) },
      reason => { if (active) setError(errorText(reason)) },
    )
    return () => { active = false }
  }, [revision, booksRevision])
  useEffect(() => {
    if (!opened || !historyOpen) return
    let active = true
    call<History[]>("get_quotation_history", { id: opened }).then(
      rows => { if (active) setHistory(rows) },
      reason => { if (active) setError(errorText(reason)) },
    )
    return () => { active = false }
  }, [opened, historyOpen, revision])

  function view(id?: string) {
    setOpened(id); setHistory(null); setHistoryOpen(false); setCancel(false); setError("")
  }
  async function changeStatus(target: Status) {
    if (!quote || busy) return
    setBusy(true); setError("")
    try {
      await call("set_quotation_status", { id: quote.id, revision: quote.revision, status: target })
      setRevision(value => value + 1)
      setCancel(false)
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  return <section className="panel register-panel">
    <div className="panel-head"><div className="fields-two">
      <Field label="Customer"><select value={customer} onChange={event => setCustomer(event.target.value)}>
        <option value="">All customers</option>{customers.map(party => <option key={party.id} value={party.id}>{party.name}</option>)}
      </select></Field>
      <Field label="Status"><select value={status} onChange={event => setStatus(event.target.value)}>
        <option value="">All statuses</option>{["draft", "sent", "accepted", "rejected", "expired", "cancelled", "invoiced"].map(value =>
          <option key={value} value={value}>{titleCase(value)}</option>)}
      </select></Field>
    </div>{canWrite && <Button variant="primary" onClick={() => { view(); setEditor({}) }}>New quotation</Button>}</div>
    <div className="panel-body stack">
      {(dueCount > 0 || dueOnly) && <div className="page-actions"><Button onClick={() => {
        setDueOnly(value => !value)
        if (!dueOnly) { setCustomer(""); setStatus("") }
      }}>{dueOnly ? "Show all quotations" : `Follow-ups due (${dueCount})`}</Button></div>}
      {rows && <QuotationReports quotes={rows} workspace={workspace} day={day} customer={customer} />}
    </div>
    {!opened && error && <div className="panel-body"><Notice danger>{error}</Notice></div>}
    {visible ? visible.length > 0 ? <div className="table-scroll"><table className="ledger-table">
      <thead><tr><th>Quotation</th><th>Customer</th><th>Valid until</th><th>Status</th><th>Follow-up</th><th className="numeric">Total</th></tr></thead>
      <tbody>{visible.map(row => <tr key={row.id}><td><button className="document-link" onClick={() => view(row.id)}>{row.reference}</button></td>
        <td>{row.customerName}</td><td>{dayLabel(row.validUntil)}</td><td>{statusLabel(row)}</td>
        <td>{row.followUpOn ? <>{dayLabel(row.followUpOn)}{followUpDue(row, day) && <div className="subtle">Due</div>}</> : "—"}</td>
        <td className="numeric">{money(row.totalPaise)}</td></tr>)}</tbody>
    </table></div> : <Empty title="No quotations in this view" /> : !error && <p className="panel-body" role="status">Loading quotations…</p>}
    {quote && !editor && <Overlay wide title={quote.reference} subtitle={quote.customerName} busy={busy} onClose={() => view()}>
      <div className="drawer-body stack">
        {error && <Notice danger>{error}</Notice>}
        <dl className="detail-grid"><div><dt>Status</dt><dd>{statusLabel(quote)}</dd></div><div><dt>Valid until</dt><dd>{dayLabel(quote.validUntil)}</dd></div>
          <div><dt>Place of supply</dt><dd>{gstStateLabel(quote.placeOfSupply)}</dd></div><div><dt>Revision</dt><dd>{quote.revision}</dd></div></dl>
        {quote.invoiceNumber && <Notice>Converted to invoice {quote.invoiceNumber}.</Notice>}
        <QuoteAmounts quote={quote} />
        {quote.terms && <section><h3>Terms and conditions</h3><p style={{ whiteSpace: "pre-wrap" }}>{quote.terms}</p></section>}
        <QuotationDelivery key={quote.id} quote={quote} workspace={workspace} canShare={canWrite} />
        {canWrite && !quote.invoiceId && quote.status !== "cancelled" && quote.status !== "rejected" &&
          <QuotationFollowUp key={`${quote.id}:${quote.revision}`} quote={quote} day={day} onSaved={() => setRevision(value => value + 1)} />}
        <div className="page-actions">
          {canWrite && !quote.invoiceId && ["draft","sent","rejected","expired"].includes(quote.status) && <Button onClick={() => setEditor({ source: quote })}>Edit quotation</Button>}
          {canWrite && <Button onClick={() => setEditor({ source: quote, copy: true })}>Duplicate</Button>}
          <Button onClick={() => setHistoryOpen(value => !value)}>{historyOpen ? "Hide history" : "Revision history"}</Button>
          {canWrite && quote.status === "draft" && <Button disabled={busy} onClick={() => void changeStatus("sent")}>Mark sent</Button>}
          {canWrite && quote.status === "sent" && <>
            <Button disabled={busy} onClick={() => void changeStatus("accepted")}>Mark accepted</Button>
            <Button disabled={busy} onClick={() => void changeStatus("rejected")}>Mark rejected</Button>
          </>}
          {quote.activeSalesOrderId ? <Button onClick={() => { view(); openOrder(quote.activeSalesOrderId!) }}>Open sales order</Button>
            : canWrite && !quote.invoiceId && quote.status === "accepted" && <>
              <Button variant="primary" onClick={() => { view(); onOrder(quote) }}>Create sales order</Button>
              <Button onClick={() => { view(); onInvoice(quote) }}>Create sales invoice</Button>
            </>}
          {canWrite && !quote.invoiceId && !quote.activeSalesOrderId && quote.status !== "cancelled" && !cancel && <Button onClick={() => setCancel(true)}>Cancel quotation</Button>}
          {cancel && <><Button variant="danger" disabled={busy} onClick={() => void changeStatus("cancelled")}>Confirm cancellation</Button>
            <Button onClick={() => setCancel(false)}>Keep quotation</Button></>}
        </div>
        {historyOpen && <section className="stack"><h3>Revision history</h3>{history ? history.map(item =>
          <details key={item.quotation.revision}><summary>Revision {item.quotation.revision} · {statusLabel(item.quotation)} · {new Date(item.recordedAt).toLocaleString()}</summary>
            <p>{item.quotation.customerName} · Valid until {dayLabel(item.quotation.validUntil)}</p>
            <QuoteAmounts quote={item.quotation} />
            {item.quotation.terms && <p style={{ whiteSpace: "pre-wrap" }}>{item.quotation.terms}</p>}
          </details>) : <p role="status">Loading history…</p>}</section>}
      </div>
    </Overlay>}
    {editor && <QuoteEditor workspace={workspace} day={day} editor={editor} close={() => setEditor(undefined)}
      saved={quote => { setRows(current => [quote, ...(current ?? []).filter(row => row.id !== quote.id)]); setRevision(value => value + 1); setEditor(undefined); view(quote.id) }} />}
  </section>
}

function QuotationReports({ quotes, workspace, day, customer }: { quotes: Quotation[]; workspace: Workspace; day: string; customer: string }) {
  const [kind, setKind] = useState<QuoteReportKind>("pending")
  const [from, setFrom] = useState("")
  const [through, setThrough] = useState("")
  const load = () => quotationReport({ quotes, kind, from, through, customerId: customer, today: day,
    context: { companyName: workspace.name, gstin: workspace.gstin } })
  const invalid = Boolean(from && through && from > through)
  let report: ExportReport | undefined
  let error = ""
  try { if (!invalid) report = load() } catch (reason) { error = errorText(reason) }
  return <details>
    <summary>Quotation reports</summary>
    <div className="stack">
      <div className="fields-two">
        <Field label="Report"><select value={kind} onChange={event => setKind(event.target.value as QuoteReportKind)}>
          <option value="pending">Pending quotations</option><option value="conversion">Quotation conversion</option>
        </select></Field>
        <Field label="Issued from"><input type="date" value={from} onChange={event => setFrom(event.target.value)} /></Field>
        <Field label="Issued through"><input type="date" value={through} min={from || undefined} onChange={event => setThrough(event.target.value)} /></Field>
      </div>
      {invalid && <Notice danger>Choose an end date on or after the start date.</Notice>}
      {error && <Notice danger>{error}</Notice>}
      {report && <dl className="document-totals">{report.totals?.map(({ key, label, value, unit }) =>
        <div key={key}><dt>{label}</dt><dd>{unit === "paise" ? money(value) : unit === "bps" ? `${(value / 100).toFixed(2)}%` : value}</dd></div>)}</dl>}
      {report && (report.rows.length ? <div className="table-scroll"><table className="ledger-table">
        <caption>{report.rows.length > 20 ? `Showing 20 of ${report.rows.length} rows. Export for the complete report.` : report.title}</caption>
        <thead><tr>{report.columns.map(([key, label]) => <th scope="col" key={key}>{label}</th>)}</tr></thead>
        <tbody>{report.rows.slice(0, 20).map((cells, row) => <tr key={String(cells[0] ?? row)}>{report.columns.map(([key, , unit], index) =>
          <td key={key}>{unit === "paise" && typeof cells[index] === "number" ? money(Number(cells[index])) : cells[index] ?? "—"}</td>)}</tr>)}</tbody>
      </table></div> : <Empty title="No quotations match this report" />)}
      <ReportExport load={load} disabled={invalid || Boolean(error)} />
    </div>
  </details>
}

function QuotationFollowUp({ quote, day, onSaved }: { quote: Quotation; day: string; onSaved: () => void }) {
  const [date, setDate] = useState(quote.followUpOn ?? "")
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  async function save(date: string | null) {
    if (busy) return
    setBusy(true); setError("")
    try { await call("set_quotation_follow_up", { id: quote.id, revision: quote.revision, date }); onSaved() }
    catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }
  return <section className="stack" aria-label="Quotation follow-up">
    {followUpDue(quote, day) && <Notice>Follow-up due {dayLabel(quote.followUpOn!)}.</Notice>}
    <form className="inline-form" onSubmit={event => { event.preventDefault(); void save(date) }}>
      <Field label="Follow-up date"><input type="date" required min={day} value={date} onChange={event => setDate(event.target.value)} disabled={busy} /></Field>
      <Button type="submit" disabled={busy || !date || date < day || date === quote.followUpOn}>Set follow-up</Button>
      {quote.followUpOn && <Button onClick={() => void save(null)} disabled={busy}>Clear follow-up</Button>}
    </form>
    {error && <Notice danger>{error}</Notice>}
  </section>
}

function QuoteAmounts({ quote }: { quote: Quotation }) {
  return <><div className="table-scroll"><table className="ledger-table">
    <thead><tr><th>Item</th><th>Qty / unit</th><th className="numeric">Price</th><th className="numeric">Discount</th><th className="numeric">Net</th><th className="numeric">GST</th></tr></thead>
    <tbody>{quote.lines.map((line, index) => <tr key={index}><td>{line.productName}</td><td>{quantity(line.quantityMilli)} {line.uqc}</td>
      <td className="numeric">{money(line.unitPricePaise)}</td><td className="numeric">{money(line.discountPaise)}</td>
      <td className="numeric">{money(line.netPaise)}</td><td className="numeric">{money(line.gstPaise)} · {line.gstBps / 100}%</td></tr>)}</tbody>
  </table></div>
  <dl className="document-totals"><div><dt>Net value</dt><dd>{money(quote.netPaise)}</dd></div><div><dt>GST</dt><dd>{money(quote.gstPaise)}</dd></div>
    <div className="document-grand"><dt>Total</dt><dd>{money(quote.totalPaise)}</dd></div></dl></>
}

function QuoteEditor({ workspace, day, editor, close, saved }: {
  workspace: Workspace; day: string; editor: Editor; close: () => void; saved: (quote: Quotation) => void
}) {
  const source = editor.source
  const [customerId, setCustomer] = useState(source?.customerId ?? "")
  const [place, setPlace] = useState(source?.placeOfSupply ?? workspace.stateCode)
  const [validUntil, setValidUntil] = useState(source && source.validUntil >= day ? source.validUntil : day)
  const [terms, setTerms] = useState(source?.terms ?? "")
  const [lines, setLines] = useState<Entry[]>(() => source?.lines.map(line => ({
    key: crypto.randomUUID(), productId: line.productId, quantity: String(line.quantityMilli / 1000),
    price: String(line.unitPricePaise / 100), discount: String(line.discountPaise / 100), treatment: line.treatment,
  })) ?? [blankLine()])
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const customers = workspace.parties.filter(party => party.kind === "customer")
  const update = (key: string, patch: Partial<Entry>) => setLines(previous => previous.map(line => line.key === key ? { ...line, ...patch } : line))
  const editing = source && !editor.copy

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    setBusy(true); setError("")
    try {
      const input = {
        customerId, placeOfSupply: place, localTax: defaultLocalTax(workspace.stateCode), validUntil, terms,
        lines: lines.map(line => ({
          productId: line.productId, quantityMilli: decimalUnits(line.quantity, 3, "quantity"),
          unitPricePaise: decimalUnits(line.price, 2, "unit price"), discountPaise: decimalUnits(line.discount || "0", 2, "discount"),
          treatment: line.treatment,
        })),
      }
      saved(await call<Quotation>("save_quotation", { id: editing ? source.id : null, revision: editing ? source.revision : null, input }))
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  return <Overlay wide preserve title={editing ? `Edit ${source.reference}` : "New quotation"} busy={busy} onClose={close}>
    <form className="drawer-form" onSubmit={event => void submit(event)}>
      <div className="drawer-body stack" inert={busy}>
        {error && <Notice danger>{error}</Notice>}
        {(!customers.length || !workspace.products.length) && <Notice>Add a customer and a product before creating a quotation.</Notice>}
        <div className="fields-two">
          <Field label="Customer"><select required value={customerId} onChange={event => {
            setCustomer(event.target.value)
            setPlace(customers.find(party => party.id === event.target.value)?.stateCode ?? workspace.stateCode)
          }}><option value="">Choose a customer</option>{customers.map(party => <option key={party.id} value={party.id}>{party.name}</option>)}</select></Field>
          <Field label="Valid until"><input type="date" min={day} required value={validUntil} onChange={event => setValidUntil(event.target.value)} /></Field>
          <Field label="Place of supply"><select required value={place} onChange={event => setPlace(event.target.value)}>
            {Object.keys(gstStates).sort().map(code => <option key={code} value={code}>{gstStateLabel(code)}</option>)}
          </select></Field>
        </div>
        {lines.map((line, index) => {
          const item = workspace.products.find(product => product.id === line.productId)
          return <div key={line.key} className="entry-line stack">
            <div className="fields-two"><Field label={`Item ${index + 1}`}><select value={line.productId} required onChange={event => {
              const product = workspace.products.find(item => item.id === event.target.value)
              update(line.key, { productId: event.target.value, price: product ? String(product.pricePaise / 100) : "" })
            }}><option value="">Choose an item</option>{workspace.products.map(product => <option key={product.id} value={product.id}>{product.name}</option>)}</select></Field>
            <Field label={item?.uqc ? `Quantity (${item.uqc})` : "Quantity"}><input type="number" step="0.001" min="0.001" required value={line.quantity} onChange={event => update(line.key, { quantity: event.target.value })} /></Field>
            <Field label="Unit price (₹)"><input type="number" step="0.01" min="0" required value={line.price} onChange={event => update(line.key, { price: event.target.value })} /></Field>
            <Field label="Line discount (₹)"><input type="number" step="0.01" min="0" value={line.discount} onChange={event => update(line.key, { discount: event.target.value })} /></Field>
            <Field label="GST treatment"><select value={line.treatment} onChange={event => update(line.key, { treatment: event.target.value as SaleTreatment })}>
              {Object.entries(saleTreatments).map(([key, label]) => <option key={key} value={key}>{label}</option>)}
            </select></Field>
            {item && <p className="subtle">GST rate {workspace.taxpayerType === "regular" && line.treatment === "taxable" ? item.gstBps / 100 : 0}%</p>}</div>
            {lines.length > 1 && <Button onClick={() => setLines(previous => previous.filter(entry => entry.key !== line.key))}>Remove item {index + 1}</Button>}
          </div>
        })}
        <Button disabled={lines.length >= 200} onClick={() => setLines(previous => [...previous, blankLine()])}>Add item</Button>
        <Field label="Terms and conditions"><textarea rows={4} maxLength={4000} value={terms} onChange={event => setTerms(event.target.value)} /></Field>
      </div>
      <div className="drawer-actions"><Button disabled={busy} onClick={close}>Close</Button>
        <Button type="submit" variant="primary" disabled={busy || !customers.length || !workspace.products.length}>
          {busy ? "Saving…" : editing ? "Save revision" : "Save quotation"}</Button></div>
    </form>
  </Overlay>
}

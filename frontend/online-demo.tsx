import { useEffect, useRef, useState, type FormEvent } from "react"
import { ArrowClockwiseIcon, FileTextIcon, PlusIcon, PrinterIcon, ReceiptIcon, XIcon } from "@phosphor-icons/react"
import { calculateInvoiceTax } from "@ledgerlit/gst-tax"
import { Button, Empty, Field, Notice } from "./components"
import { dayLabel, decimalUnits, errorText, money, quantity } from "./data"
import "./online-demo.css"

type Customer = { id: string; name: string; stateCode: string }
type Item = { id: string; name: string; pricePaise: number; gstBps: number; stockMilli: number; onHandMilli?: number; stockValuePaise?: number }
type Kind = "quotation" | "invoice"
type Totals = ReturnType<typeof calculateInvoiceTax>["totals"]
type Line = { itemId: string; quantityMilli: number; unitPricePaise: number; name: string; netPaise: number }
type Document = { id: string; kind: Kind; reference: string; date: string; customer: Customer; lines?: Line[]; totals: Pick<Totals, "amountDuePaise" | "supplierTaxPaise">; convertedTo?: string | null; status?: string; revision?: number; cancelled?: boolean }
type Snapshot = { customers: Customer[]; items: Item[]; documents: Document[]; companyName?: string;
  series?: { id: string; prefix: string }[]; locations?: { id: string | null; name: string }[];
  accounts?: { accountCode: string; netPaise: number }[] }
type LineEdit = { key: string; itemId: string; quantity: string }
type Draft = { kind: Kind; customerId: string; lines: { itemId: string; quantityMilli: number }[] } | { kind: "invoice"; quotationId: string }
const titles = { quotation: "Quotation", invoice: "Sales invoice" }
const blankLine = (): LineEdit => ({ key: crypto.randomUUID(), itemId: "", quantity: "1" })

export function OnlineDemo({ origin, onBack, ownerWorkspace = false }: { origin: string; onBack?: () => void; ownerWorkspace?: boolean }) {
  const [token, setToken] = useState("")
  const [snapshot, setSnapshot] = useState<Snapshot>()
  const [synced, setSynced] = useState<Date>()
  const [revision, refresh] = useState(0)
  const [loadError, setLoadError] = useState("")
  const [postError, setPostError] = useState("")
  const [filter, setFilter] = useState<Kind>("quotation")
  const [form, setForm] = useState<Kind>()
  const [customerId, setCustomer] = useState("")
  const [lines, setLines] = useState<LineEdit[]>([])
  const [busy, setBusy] = useState(false)
  const [activeDocument, setActiveDocument] = useState<Document>()
  const [series, setSeries] = useState("")
  const [location, setLocation] = useState("")
  const request = useRef<{ payload: string; id: string } | undefined>(undefined)
  const seriesId = series || (snapshot?.series?.length === 1 ? snapshot.series[0].id : "")

  async function api<T>(path: string, key: string, options?: RequestInit): Promise<T> {
    const response = await fetch(origin + path, { ...options, headers: {
      ...(key ? { Authorization: `Bearer ${key}` } : {}), ...(options?.body ? { "Content-Type": "application/json" } : {}),
    } })
    const result = await response.json()
    if (!response.ok) throw new OnlineRequestError(response.status, result.error ?? "The online workspace could not be reached.")
    return result as T
  }

  useEffect(() => {
    if (!token) return
    const controller = new AbortController()
    let running = false
    async function read() {
      if (running) return
      running = true
      try {
        const books = await api<Snapshot>(ownerWorkspace ? "/api/owner/workspace" : "/api/demo", token, { signal: controller.signal })
        if (!controller.signal.aborted) {
          setSnapshot(books)
          setSynced(new Date())
          setLoadError("")
        }
      } catch (reason) {
        if (!controller.signal.aborted) {
          if (ownerWorkspace && reason instanceof OnlineRequestError && reason.status === 401) clearSession()
          setLoadError(errorText(reason))
        }
      }
      finally { running = false }
    }
    void read()
    const interval = window.setInterval(() => void read(), 4000)
    window.addEventListener("focus", read)
    return () => {
      controller.abort()
      window.clearInterval(interval)
      window.removeEventListener("focus", read)
    }
  }, [origin, ownerWorkspace, token, revision])

  function clearSession() {
    setToken("")
    setSnapshot(undefined)
    setSynced(undefined)
    setLoadError("")
    setPostError("")
    setForm(undefined)
    setActiveDocument(undefined)
    setSeries("")
    setLocation("")
    request.current = undefined
  }

  async function signOut() {
    if (ownerWorkspace && token) {
      try { await api("/api/owner/sign-out", token, { method: "POST" }) }
      catch { /* Discard the local session even if the service is unreachable. */ }
    }
    clearSession()
  }

  async function signIn(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    const input = new FormData(event.currentTarget).get("accessCode")
    if (typeof input !== "string" || !input.trim()) return
    setLoadError("")
    if (!ownerWorkspace) {
      setToken(input.trim())
      refresh(value => value + 1)
      return
    }
    setBusy(true)
    try {
      const { token } = await api<{ token: string }>("/api/owner/session", "", { method: "POST", body: JSON.stringify({ password: input }) })
      setToken(token)
      refresh(value => value + 1)
    } catch (reason) { setLoadError(errorText(reason)) }
    finally { setBusy(false) }
  }

  function begin(kind: Kind) {
    setFilter(kind)
    setCustomer("")
    setLines([blankLine()])
    setActiveDocument(undefined)
    setPostError("")
    request.current = undefined
    setForm(kind)
  }

  async function post(draft: Draft) {
    if (busy) return
    if (ownerWorkspace && draft.kind === "invoice" && !seriesId) { setPostError("Choose an invoice series."); return }
    const body = ownerWorkspace && draft.kind === "invoice" ? { ...draft, seriesId, locationId: location || null } : draft
    const payload = JSON.stringify(body)
    if (request.current?.payload !== payload) request.current = { payload, id: crypto.randomUUID() }
    setBusy(true)
    setPostError("")
    try {
      const document = await api<Document>(ownerWorkspace ? "/api/owner/documents" : "/api/documents", token, {
        method: "POST", body: JSON.stringify({ ...body, id: request.current.id }),
      })
      request.current = undefined
      setForm(undefined)
      setFilter(document.kind)
      setActiveDocument(document)
      refresh(value => value + 1)
    } catch (reason) { setPostError(errorText(reason)) }
    finally { setBusy(false) }
  }

  async function openDocument(entry: Document) {
    setForm(undefined)
    setPostError("")
    if (!ownerWorkspace) { setActiveDocument(entry); return }
    setBusy(true)
    try { setActiveDocument(await api<Document>(`/api/owner/document?${new URLSearchParams({ id: entry.id, kind: entry.kind })}`, token)) }
    catch (reason) { setPostError(errorText(reason)) }
    finally { setBusy(false) }
  }

  async function advanceQuote(quote: Document, status: "sent" | "accepted") {
    setBusy(true)
    setPostError("")
    try {
      const updated = await api<Document>("/api/owner/quotation-status", token, {
        method: "POST", body: JSON.stringify({ id: quote.id, revision: quote.revision, status }),
      })
      setActiveDocument(updated)
      refresh(value => value + 1)
    } catch (reason) { setPostError(errorText(reason)) }
    finally { setBusy(false) }
  }

  const customer = snapshot?.customers.find(entry => entry.id === customerId)
  const catalogue = new Map(snapshot?.items.map(item => [item.id, item]))
  function currentLines() {
    return lines.map(line => {
      const item = catalogue.get(line.itemId)
      if (!item) throw new Error("Choose a product for every line.")
      return { item, quantityMilli: decimalUnits(line.quantity, 3, "quantity") }
    })
  }
  async function submit(event: FormEvent) {
    event.preventDefault()
    if (!form) return
    try {
      await post({ kind: form, customerId, lines: currentLines().map(({ item, quantityMilli }) => ({ itemId: item.id, quantityMilli })) })
    } catch (reason) { setPostError(errorText(reason)) }
  }
  let preview: Totals | undefined
  if (!ownerWorkspace && form && customer) {
    try {
      preview = calculateInvoiceTax({
        taxpayer: "regular", supplierStateCode: "33",
        placeOfSupply: { kind: "domestic", stateCode: customer.stateCode, localTax: "sgst" },
        lines: currentLines().map(({ item, quantityMilli }) => ({
          quantityMilli, unitPricePaise: item.pricePaise, gstRateBps: item.gstBps, treatment: "taxable",
        })),
      }).totals
    } catch { /* Wait for complete lines before showing a preview. */ }
  }
  const syncedDocument = snapshot?.documents.find(entry => entry.id === activeDocument?.id)
  const opened = ownerWorkspace && activeDocument ? {
    ...activeDocument, ...(syncedDocument && (syncedDocument.revision ?? 0) >= (activeDocument.revision ?? 0) ? syncedDocument : {}),
  } : syncedDocument ?? activeDocument

  const invoiceSettings = ownerWorkspace && <div className="fields-two">
    <Field label="Invoice series"><select required value={seriesId} disabled={busy} onChange={event => setSeries(event.target.value)}>
      <option value="">Choose invoice series</option>{snapshot?.series?.map(entry => <option key={entry.id} value={entry.id}>{entry.prefix}</option>)}
    </select></Field>
    <Field label="Stock location"><select value={location} disabled={busy} onChange={event => setLocation(event.target.value)}>
      {snapshot?.locations?.map(entry => <option key={entry.id ?? "main"} value={entry.id ?? ""}>{entry.name}</option>)}
    </select></Field>
  </div>

  async function returnToLocal() {
    if (form && !window.confirm("Discard the unsaved online document and return to your local books?")) return
    if (ownerWorkspace) await signOut()
    onBack?.()
  }

  return <div className="online-demo">
    <header className="online-bar"><div className="online-brand"><span className="online-brand-icon"><ReceiptIcon /></span><span>LedgerLit</span></div>
      <div className="page-actions">
        {onBack && <Button variant="quiet" disabled={busy} onClick={returnToLocal}>Back to local books</Button>}
        {token && <Button variant="quiet" disabled={busy} onClick={signOut}>Sign out</Button>}
      </div>
    </header>
    <main className="online-main stack">
      {!snapshot ? <section className="panel online-sign-in">
        <h1>{ownerWorkspace || onBack ? "Online workspace" : "Online sales demo"}</h1>
        <p className="subtle">{ownerWorkspace ? "Sign in to your company as its owner." : "Use the same demo books on your phone and Windows."}</p>
        {onBack && !ownerWorkspace && <p className="subtle">Use sample customer and sales data for this workspace.</p>}
        {loadError && <Notice danger>{loadError}</Notice>}
        <form className="stack" onSubmit={event => void signIn(event)}>
          <Field label={ownerWorkspace ? "Owner password" : "Demo access code"}><input type="password" name="accessCode" autoComplete="current-password" required /></Field>
          <Button type="submit" variant="primary" disabled={busy}>{ownerWorkspace ? "Sign in" : "Open demo books"}</Button>
        </form>
      </section> : <>
        <div className="online-heading">
          <div><h1>Sales workspace</h1><p className="subtle">{snapshot.companyName ?? "Demo books"} · {synced ? `Updated ${synced.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}` : "Connecting…"}</p></div>
          <Button variant="quiet" onClick={() => refresh(value => value + 1)}><ArrowClockwiseIcon />Refresh</Button>
        </div>
        {loadError && <Notice danger>{loadError} Last loaded figures are shown.</Notice>}
        {postError && <Notice danger>{postError}</Notice>}
        <div className="online-actions">
          <Button onClick={() => begin("quotation")} disabled={busy}><PlusIcon />New quotation</Button>
          <Button variant="primary" onClick={() => begin("invoice")} disabled={busy}><PlusIcon />New invoice</Button>
        </div>
        {form && <form className="panel online-editor stack" onSubmit={event => void submit(event)}>
          <div className="online-heading"><h2>New {titles[form].toLowerCase()}</h2>
            <Button variant="quiet" disabled={busy} onClick={() => { setForm(undefined); setPostError("") }}>Cancel</Button></div>
          {form === "invoice" && invoiceSettings}
          <Field label="Customer"><select required value={customerId} disabled={busy} onChange={event => setCustomer(event.target.value)}>
            <option value="">Choose customer</option>{snapshot.customers.map(entry => <option key={entry.id} value={entry.id}>{entry.name}</option>)}
          </select></Field>
          {lines.map((line, index) => {
            const item = catalogue.get(line.itemId)
            const change = (patch: Partial<LineEdit>) => setLines(previous => previous.map(entry => entry.key === line.key ? { ...entry, ...patch } : entry))
            return <div className="online-line" key={line.key}>
              <Field label={`Product ${index + 1}`} hint={item ? `${money(item.pricePaise)} · ${quantity(item.stockMilli)} in stock` : undefined}>
                <select required disabled={busy} value={line.itemId} onChange={event => change({ itemId: event.target.value })}>
                  <option value="">Choose product</option>{snapshot.items.map(entry =>
                    <option key={entry.id} value={entry.id} disabled={lines.some(other => other.key !== line.key && other.itemId === entry.id)}>{entry.name}</option>)}
                </select>
              </Field>
              <Field label={`Quantity ${index + 1}`}><input inputMode="decimal" required disabled={busy} value={line.quantity} onChange={event => change({ quantity: event.target.value })} /></Field>
              {lines.length > 1 && <Button variant="quiet" disabled={busy} aria-label={`Remove line ${index + 1}`}
                onClick={() => setLines(previous => previous.filter(entry => entry.key !== line.key))}><XIcon /></Button>}
            </div>
          })}
          <div className="online-heading"><Button disabled={busy || lines.length >= snapshot.items.length} onClick={() => setLines(previous => [...previous, blankLine()])}>Add line</Button>
            {preview && <span>GST {money(preview.supplierTaxPaise)} · <strong>{money(preview.amountDuePaise)}</strong></span>}
          </div>
          <Button variant="primary" type="submit" disabled={busy}>{busy ? "Saving…" : form === "quotation" ? "Save quotation" : ownerWorkspace ? "Post invoice" : "Post demo invoice"}</Button>
        </form>}
        {opened && <section className="panel online-document stack">
          <div className="online-heading"><div><h2>{titles[opened.kind]} {opened.reference}</h2><p>{opened.customer.name} · {dayLabel(opened.date)}</p></div>
            <Button variant="quiet" onClick={() => setActiveDocument(undefined)}>Close</Button></div>
          <div className="table-scroll"><table className="ledger-table"><thead><tr><th>Product</th><th>Quantity</th><th>Unit price</th><th>Net</th></tr></thead><tbody>
            {opened.lines?.map((line, index) => <tr key={`${line.itemId}-${index}`}><td>{line.name}</td><td>{quantity(line.quantityMilli)}</td><td>{money(line.unitPricePaise)}</td><td>{money(line.netPaise)}</td></tr>)}
          </tbody></table></div>
          <div className="online-heading"><p><strong>{money(opened.totals.amountDuePaise)}</strong> total · {money(opened.totals.supplierTaxPaise)} GST</p>
            <div className="page-actions">
              {!ownerWorkspace && <Button onClick={() => window.print()}><PrinterIcon />Print or save PDF</Button>}
              {opened.cancelled && <span>Cancelled</span>}
              {opened.kind === "quotation" && (opened.convertedTo ? <span className="subtle">Converted to {opened.convertedTo}</span> : <>
                {ownerWorkspace && opened.status === "draft" && <Button disabled={busy} onClick={() => void advanceQuote(opened, "sent")}>Mark sent</Button>}
                {ownerWorkspace && opened.status === "sent" && <Button disabled={busy} onClick={() => void advanceQuote(opened, "accepted")}>Mark accepted</Button>}
                {(!ownerWorkspace || opened.status === "accepted") &&
                  <Button variant="primary" disabled={busy} onClick={() => void post({ kind: "invoice", quotationId: opened.id })}>Convert to invoice</Button>}
              </>)}
            </div>
          </div>
          {ownerWorkspace && opened.kind === "quotation" && !opened.convertedTo && opened.status === "accepted" && invoiceSettings}
        </section>}
        <section className="panel">
          <div className="panel-head"><div className="page-actions">
            {(["quotation", "invoice"] as const).map(kind => <Button key={kind} aria-pressed={filter === kind} variant={filter === kind ? "primary" : "quiet"}
              onClick={() => setFilter(kind)}>{kind === "quotation" ? "Quotations" : "Sales invoices"}</Button>)}
          </div></div>
          {snapshot.documents.some(entry => entry.kind === filter) ? <ul className="online-register">
            {snapshot.documents.filter(entry => entry.kind === filter).map(entry => <li key={entry.id}>
              <button disabled={busy} onClick={() => void openDocument(entry)}>
                <FileTextIcon /><span><strong>{entry.reference}</strong><small>{entry.customer.name} · {dayLabel(entry.date)}</small></span><strong>{money(entry.totals.amountDuePaise)}</strong>
              </button>
            </li>)}
          </ul> : <Empty title={filter === "quotation" ? "No quotations yet" : "No sales invoices yet"} />}
        </section>
        {ownerWorkspace && <details className="panel panel-body">
          <summary>Stock and account balances</summary>
          <dl className="detail-grid">
            {snapshot.items.map(item => <div key={item.id}><dt>{item.name}</dt><dd>{quantity(item.onHandMilli ?? item.stockMilli)} on hand · {money(item.stockValuePaise ?? 0)}</dd></div>)}
            {snapshot.accounts?.map(account => <div key={account.accountCode}><dt>{account.accountCode.replaceAll("_", " ")}</dt>
              <dd>{money(Math.abs(account.netPaise))} {account.netPaise < 0 ? "Cr" : "Dr"}</dd></div>)}
          </dl>
        </details>}
      </>}
    </main>
  </div>
}

class OnlineRequestError extends Error {
  constructor(readonly status: number, message: string) { super(message) }
}

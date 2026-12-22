import { useEffect, useRef, useState, type FormEvent } from "react"
import { Button, Empty, Field, Notice, Overlay } from "./components"
import { call, dayLabel, errorText, mainStockLocation, money, quantity, titleCase, type StockLocation } from "./data"
import type { Quotation } from "./quotations"

export type SalesOrder = {
  id: string; reference: string; quotationId: string; quotation: Quotation
  locationId: string | null; locationName: string; confirmedOn: string; expiresOn: string
  status: "confirmed" | "cancelled" | "expired" | "fulfilled"; invoiceNumber: string | null
}

export function ConfirmSalesOrder({ quote, locations, day, onClose, onConfirmed }: {
  quote: Quotation; locations?: StockLocation[]; day: string
  onClose: () => void; onConfirmed: (order: SalesOrder) => void
}) {
  const [location, setLocation] = useState("")
  const [date, setDate] = useState(quote.validUntil > day ? quote.validUntil : day)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const request = useRef({ key: "", id: "" })

  async function confirm(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    setBusy(true); setError("")
    const key = JSON.stringify([location, date])
    if (request.current.key !== key) request.current = { key, id: crypto.randomUUID() }
    try {
      onConfirmed(await call<SalesOrder>("confirm_sales_order", { input: {
        id: request.current.id, quotationId: quote.id, locationId: location || null, expiresOn: date,
      } }))
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  return <Overlay title="Confirm sales order" subtitle={quote.reference} busy={busy} preserve onClose={onClose}>
    <form className="drawer-form" onSubmit={event => void confirm(event)}>
      <div className="drawer-body stack" inert={busy}>
        <p>Reserve all items for {quote.customerName} at one warehouse. The reservation includes the expiry date.</p>
        <Field label="Warehouse"><select value={location} onChange={event => setLocation(event.target.value)}>
          {(locations ?? [mainStockLocation]).map(item => <option key={item.id ?? "main"} value={item.id ?? ""}>{item.name}</option>)}
        </select></Field>
        <Field label="Reservation expires"><input type="date" value={date} min={day} required onChange={event => setDate(event.target.value)} /></Field>
        <ul>{quote.lines.map((line, index) => <li key={index}>{line.productName} · {quantity(line.quantityMilli)} {line.uqc}</li>)}</ul>
        {error && <Notice danger>{error}</Notice>}
      </div>
      <div className="drawer-actions"><Button disabled={busy} onClick={onClose}>Close</Button>
        <Button type="submit" variant="primary" disabled={busy}>{busy ? "Reserving stock…" : "Confirm and reserve stock"}</Button></div>
    </form>
  </Overlay>
}

export function SalesOrders({ selectedId, onSelect, revision, canWrite, onInvoice, onChanged }: {
  selectedId?: string; onSelect: (id?: string) => void; revision: number; canWrite: boolean
  onInvoice: (order: SalesOrder) => void; onChanged: () => void
}) {
  const [orders, setOrders] = useState<SalesOrder[] | null>(null)
  const [filter, setFilter] = useState("")
  const [error, setError] = useState("")
  const [confirmCancel, setConfirmCancel] = useState(false)
  const [busy, setBusy] = useState(false)
  const order = orders?.find(item => item.id === selectedId)
  const visible = orders?.filter(item => !filter || item.status === filter)

  useEffect(() => {
    let active = true
    const refresh = () => {
      call<SalesOrder[]>("list_sales_orders").then(
        result => { if (active) setOrders(result) },
        reason => { if (active) setError(errorText(reason)) },
      )
    }
    refresh()
    const timer = window.setInterval(refresh, 60_000)
    return () => { active = false; window.clearInterval(timer) }
  }, [revision])

  function select(id?: string) {
    setConfirmCancel(false); setError(""); onSelect(id)
  }

  async function cancelOrder() {
    if (busy || !order) return
    setBusy(true); setError("")
    try {
      await call("cancel_sales_order", { id: order.id })
      setOrders(rows => rows?.map(row => row.id === order.id ? { ...row, status: "cancelled" } : row) ?? null)
      setConfirmCancel(false)
      onChanged()
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  return <section className="panel register-panel">
    <div className="panel-head"><Field label="Status"><select value={filter} onChange={event => setFilter(event.target.value)}>
      <option value="">All statuses</option>
      {["confirmed", "fulfilled", "cancelled", "expired"].map(status => <option key={status} value={status}>{titleCase(status)}</option>)}
    </select></Field></div>
    {error && !order && <div className="panel-body"><Notice danger>{error}</Notice></div>}
    {visible ? visible.length ? <div className="table-scroll"><table className="ledger-table">
      <thead><tr><th>Sales order</th><th>Customer</th><th>Warehouse</th><th>Expires</th><th>Status</th><th className="numeric">Total</th></tr></thead>
      <tbody>{visible.map(item => <tr key={item.id}>
        <td><button className="document-link" onClick={() => select(item.id)}>{item.reference}</button></td>
        <td>{item.quotation.customerName}</td><td>{item.locationName}</td><td>{dayLabel(item.expiresOn)}</td>
        <td>{titleCase(item.status)}</td><td className="numeric">{money(item.quotation.totalPaise)}</td>
      </tr>)}</tbody>
    </table></div> : <Empty title="No sales orders in this view">Open an accepted quotation to create a sales order.</Empty>
    : !error && <p className="panel-body" role="status">Loading sales orders…</p>}
    {order && <Overlay wide title={order.reference} subtitle={order.quotation.customerName} busy={busy} onClose={() => select()}>
      <div className="drawer-body stack">
        <dl className="detail-grid"><div><dt>Quotation</dt><dd>{order.quotation.reference}</dd></div><div><dt>Status</dt><dd>{titleCase(order.status)}</dd></div>
          <div><dt>Warehouse</dt><dd>{order.locationName}</dd></div><div><dt>Confirmed</dt><dd>{dayLabel(order.confirmedOn)}</dd></div>
          <div><dt>Expires</dt><dd>{dayLabel(order.expiresOn)}</dd></div>
          {order.invoiceNumber && <div><dt>Invoice</dt><dd>{order.invoiceNumber}</dd></div>}
        </dl>
        {error && <Notice danger>{error}</Notice>}
        <div className="table-scroll"><table className="ledger-table">
          <thead><tr><th>Item</th><th className="numeric">Ordered</th><th className="numeric">Reserved</th></tr></thead>
          <tbody>{order.quotation.lines.map((line, index) => <tr key={index}>
            <td>{line.productName}</td><td className="numeric">{quantity(line.quantityMilli)} {line.uqc}</td>
            <td className="numeric">{order.status === "confirmed" ? quantity(line.quantityMilli) : "0"} {line.uqc}</td>
          </tr>)}</tbody>
        </table></div>
        {canWrite && order.status === "confirmed" && <div className="page-actions">
          <Button variant="primary" disabled={busy} onClick={() => { select(); onInvoice(order) }}>Create sales invoice</Button>
          {confirmCancel ? <><Button variant="danger" disabled={busy} onClick={() => void cancelOrder()}>Release stock and cancel order</Button>
            <Button disabled={busy} onClick={() => setConfirmCancel(false)}>Keep order</Button></>
            : <Button onClick={() => setConfirmCancel(true)}>Cancel sales order</Button>}
        </div>}
      </div>
    </Overlay>}
  </section>
}

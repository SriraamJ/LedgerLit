import { useEffect, useRef, useState, type FormEvent } from "react"
import { Button, Empty, Field, Notice } from "./components"
import { call, dayLabel, decimalUnits, errorText, mainStockLocation, quantity, type Workspace } from "./data"
import { ReportExport, type ExportReport, type ReportContext } from "./report-export"

type StockStatus = "out_of_stock" | "fully_reserved" | "low_stock" | "in_stock"
type ReorderRow = {
  productId: string; productName: string; uqc: string | null; locationId: string | null; locationName: string
  onHandMilli: number; reservedMilli: number; availableMilli: number; minimumMilli: number | null
  netSalesMilli: number; supplierId: string | null; supplierName: string | null; supplierSuggested: boolean
  leadDays: number | null; stockStatus: StockStatus; reorderPointMilli: number | null; suggestedMilli: number
  orderOn: string | null; expectedOn: string | null
}
type ReorderPlan = { asOf: string; historyFrom: string; historyDays: number; coverageDays: number; rows: ReorderRow[] }
type PolicyTarget = { productId: string; warehouse: string }
type SelectedReorder = { row: ReorderRow; supplierId: string }
const rowKey = (row: ReorderRow) => `${row.productId}/${row.locationId ?? ""}`

const stockLabels: Record<StockStatus, string> = {
  out_of_stock: "Out of stock", fully_reserved: "Fully reserved", low_stock: "Low stock", in_stock: "In stock",
}
const renderQuantity = (milli: number | null) => milli === null ? "—" : quantity(milli)

export function ReorderPlanner({ workspace, productId, canWrite, context, onDrafts, onDraftBusy }: {
  workspace: Workspace; productId?: string; canWrite: boolean; context: ReportContext
  onDrafts: (createdIds?: string[]) => void
  onDraftBusy: (busy: boolean) => void
}) {
  const [warehouse, setWarehouse] = useState("all")
  const [filter, setFilter] = useState("all")
  const [search, setSearch] = useState("")
  const [result, setResult] = useState<{ warehouse: string; plan: ReorderPlan }>()
  const [editor, setEditor] = useState<PolicyTarget>()
  const [refresh, setRefresh] = useState(0)
  const [error, setError] = useState("")
  const [selected, setSelected] = useState<Record<string, SelectedReorder>>({})
  const [draftError, setDraftError] = useState("")
  const [drafting, setDrafting] = useState(false)
  const attempt = useRef<{ key: string; id: string } | undefined>(undefined)
  const locations = workspace.locations ?? [mainStockLocation]
  const plan = result?.warehouse === warehouse ? result.plan : undefined
  const selectedProduct = workspace.products.find(product => product.id === productId)

  useEffect(() => {
    let active = true
    const load = () => {
      call<ReorderPlan>("get_warehouse_reorder_plan", { productId: productId ?? null, warehouse: warehouse === "all" ? null : warehouse }).then(
        plan => { if (active) { setResult({ warehouse, plan }); setError("") } },
        reason => { if (active) setError(errorText(reason)) },
      )
    }
    load()
    const timer = window.setInterval(load, 60_000)
    return () => { active = false; window.clearInterval(timer) }
  }, [productId, warehouse, refresh])

  const rows = (plan?.rows ?? []).filter(row =>
    (!search || row.productName.toLowerCase().includes(search.trim().toLowerCase()))
    && (filter === "all" || (filter === "alerts" && row.stockStatus !== "in_stock")
      || (filter === "today" && row.orderOn === plan?.asOf) || (filter === "scheduled" && row.orderOn != null && row.orderOn > plan!.asOf)),
  )
  const alertCount = plan?.rows.filter(row => row.stockStatus !== "in_stock").length ?? 0
  const dueCount = plan?.rows.filter(row => row.orderOn === plan.asOf).length ?? 0
  const suppliers = workspace.parties.filter(party => party.kind === "supplier")
  const selections = Object.values(selected)
  const groups = new Set(selections.filter(entry => entry.supplierId).map(entry => `${entry.supplierId}/${entry.row.locationId ?? ""}`))
  const missingSupplier = selections.some(entry => !entry.supplierId)

  function toggleRow(row: ReorderRow) {
    const key = rowKey(row)
    setDraftError("")
    setSelected(current => {
      const next = { ...current }
      if (next[key]) delete next[key]
      else next[key] = { row, supplierId: row.supplierId ?? "" }
      return next
    })
  }

  async function createDrafts(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (drafting || !selections.length || missingSupplier) return
    const inputRows = selections.map(({ row, supplierId }) => ({
      productId: row.productId, locationId: row.locationId, supplierId, suggestedMilli: row.suggestedMilli,
    }))
    const key = JSON.stringify(inputRows)
    if (attempt.current?.key !== key) attempt.current = { key, id: crypto.randomUUID() }
    setDrafting(true); setDraftError("")
    onDraftBusy(true)
    try {
      const ids = await call<string[]>("create_purchase_order_drafts", { input: { requestId: attempt.current.id, selections: inputRows } })
      onDrafts(ids)
    } catch (reason) { setDraftError(errorText(reason)) }
    finally { setDrafting(false); onDraftBusy(false) }
  }

  function report(): ExportReport {
    if (!plan) throw new Error("Wait for the warehouse balances to load.")
    return {
      ...context, id: "warehouse-reorder", title: "Warehouse reorder report", filePeriod: plan.asOf,
      details: {
        "As of": dayLabel(plan.asOf), Warehouse: locations.find(location => (location.id ?? "") === warehouse)?.name ?? "All warehouses",
        "Demand history": `${dayLabel(plan.historyFrom)} – ${dayLabel(plan.asOf)}`,
        "Target coverage": `Supplier lead time plus ${plan.coverageDays} calendar days`,
        ...(selectedProduct ? { Product: selectedProduct.name } : {}),
        ...(search.trim() ? { Search: search.trim() } : {}),
        ...(filter !== "all" ? { Filter: { alerts: "Stock alerts", today: "Order today", scheduled: "Scheduled" }[filter] ?? filter } : {}),
      },
      columns: [
        ["product", "Item"], ["warehouse", "Warehouse"], ["unit", "UQC"], ["stockStatus", "Stock status"],
        ["onHand", "On hand", "milli"], ["reserved", "Reserved", "milli"], ["available", "Available", "milli"],
        ["minimum", "Warehouse minimum", "milli"], ["netSales", `Net sales (${plan.historyDays} days)`, "milli"],
        ["supplier", "Supplier"], ["supplierBasis", "Supplier source"], ["leadDays", "Lead time (days)"],
        ["point", "Reorder point", "milli"], ["quantity", "Suggested quantity", "milli"], ["orderOn", "Order on"], ["expectedOn", "Expected receipt"],
      ],
      rows: rows.map(row => [row.productName, row.locationName, row.uqc, stockLabels[row.stockStatus],
        row.onHandMilli, row.reservedMilli, row.availableMilli, row.minimumMilli, row.netSalesMilli,
        row.supplierName, row.supplierName ? row.supplierSuggested ? "Latest purchase" : "Preferred" : null,
        row.leadDays, row.reorderPointMilli, row.suggestedMilli || null, row.orderOn, row.expectedOn]),
    }
  }

  return <div className="drawer-body stack">
    <div className="fields-two">
      <Field label="Warehouse"><select value={warehouse} onChange={event => setWarehouse(event.target.value)}>
        <option value="all">All warehouses</option>
        {locations.map(location => <option key={location.id ?? "main"} value={location.id ?? ""}>{location.name}</option>)}
      </select></Field>
      {!productId && <Field label="Find item"><input value={search} onChange={event => setSearch(event.target.value)} /></Field>}
      <Field label="Show"><select value={filter} onChange={event => setFilter(event.target.value)}>
        <option value="all">All stock</option><option value="alerts">Stock alerts ({alertCount})</option>
        <option value="today">Order today ({dueCount})</option><option value="scheduled">Upcoming reorders</option>
      </select></Field>
    </div>
    <div className="page-actions">
      {canWrite && <Button variant="primary" disabled={!workspace.products.length} onClick={() => setEditor({
        productId: productId ?? workspace.products[0].id, warehouse: warehouse === "all" ? "" : warehouse,
      })}>Set warehouse policy</Button>}
      <ReportExport load={report} disabled={!plan} />
      <Button disabled={drafting} onClick={() => onDrafts()}>Draft purchase orders</Button>
    </div>
    {editor && <WarehousePolicyEditor key={`${editor.productId}/${editor.warehouse}`} initial={editor}
      workspace={workspace} onClose={() => setEditor(undefined)} onSaved={() => {
        setEditor(undefined); setResult(undefined); setRefresh(value => value + 1)
      }} />}
    {error && <Notice danger>{error}</Notice>}
    {canWrite && !!selections.length && <form className="panel panel-body stack" aria-label="Review reorder selection" onSubmit={event => void createDrafts(event)}>
      <h3>Review purchase order drafts</h3>
      <p className="subtle">Selected items are grouped by supplier and warehouse. {missingSupplier
        ? "Choose a supplier for each item." : `${groups.size} ${groups.size === 1 ? "draft" : "drafts"} ready to create.`}</p>
      <div className="table-scroll"><table className="ledger-table">
        <thead><tr><th scope="col">Item</th><th scope="col">Warehouse</th><th scope="col" className="numeric">Quantity</th><th scope="col">Supplier</th><th scope="col">Actions</th></tr></thead>
        <tbody>{selections.map(({ row, supplierId }) => <tr key={rowKey(row)}>
          <td>{row.productName}</td><td>{row.locationName}</td><td className="numeric">{quantity(row.suggestedMilli)} {row.uqc}</td>
          <td><select aria-label={`Supplier for ${row.productName} at ${row.locationName}`} value={supplierId} required disabled={drafting}
            onChange={event => {
              const value = event.target.value
              setDraftError("")
              setSelected(current => ({ ...current, [rowKey(row)]: { row, supplierId: value } }))
            }}>
            <option value="">Choose a supplier</option>
            {suppliers.map(supplier => <option key={supplier.id} value={supplier.id}>{supplier.name}</option>)}
          </select></td>
          <td><Button disabled={drafting} onClick={() => toggleRow(row)} aria-label={`Remove ${row.productName} at ${row.locationName}`}>Remove</Button></td>
        </tr>)}</tbody>
      </table></div>
      {draftError && <Notice danger>{draftError}</Notice>}
      <div className="page-actions">
        <Button disabled={drafting} onClick={() => { setSelected({}); setDraftError("") }}>Clear selection</Button>
        {draftError && <Button disabled={drafting} onClick={() => {
          setSelected({}); setDraftError(""); setResult(undefined); setRefresh(value => value + 1)
        }}>Refresh suggestions</Button>}
        <Button type="submit" variant="primary" disabled={drafting || missingSupplier || selections.length > 500}>
          {drafting ? "Creating…" : "Create draft purchase orders"}
        </Button>
      </div>
    </form>}
    {plan && <p className="subtle">
      Suggestions use {plan.historyDays} calendar days of net sales at each warehouse and leave {plan.coverageDays} extra days of stock after the expected delivery.
      Add a supplier lead time to see projected dates. A minimum below which stock has already fallen can suggest a top-up without a lead time.
    </p>}
    {plan ? rows.length ? <div className="table-scroll"><table className="ledger-table">
      <thead><tr>{canWrite && <th scope="col">Select</th>}<th>Item / warehouse</th><th>Stock</th><th className="numeric">Net sales</th><th>Supplier / lead time</th>
        <th>Suggested purchase</th>{canWrite && <th>Policy</th>}</tr></thead>
      <tbody>{rows.map(row => <tr key={rowKey(row)}>
        {canWrite && <td>{row.suggestedMilli > 0 && <input type="checkbox" checked={!!selected[rowKey(row)]} disabled={drafting}
          aria-label={`Select ${row.productName} at ${row.locationName}`} onChange={() => toggleRow(row)} />}</td>}
        <td><strong>{row.productName}</strong><div className="subtle">{row.locationName}{row.uqc ? ` · ${row.uqc}` : ""}</div></td>
        <td><strong className={row.stockStatus !== "in_stock" ? "low-stock-label" : undefined}>{stockLabels[row.stockStatus]}</strong>
          <div className="subtle">On hand {quantity(row.onHandMilli)} · Reserved {quantity(row.reservedMilli)} · Available {quantity(row.availableMilli)}</div>
          <div className="subtle">Minimum {renderQuantity(row.minimumMilli)} · Reorder point {renderQuantity(row.reorderPointMilli)}</div></td>
        <td className="numeric">{quantity(row.netSalesMilli)}</td>
        <td>{row.supplierName ?? "—"}{row.supplierSuggested && <div className="subtle">Latest purchase</div>}
          <div className="subtle">{row.leadDays === null ? "Lead time unset" : `${row.leadDays} days`}</div></td>
        <td>{row.suggestedMilli > 0 && row.orderOn ? <>
          <strong>{quantity(row.suggestedMilli)} {row.uqc}</strong><div>{row.orderOn === plan.asOf ? "Order today" : `Order ${dayLabel(row.orderOn)}`}</div>
          {row.expectedOn && <div className="subtle">Expected {dayLabel(row.expectedOn)}</div>}
        </> : "—"}</td>
        {canWrite && <td><Button onClick={() => setEditor({ productId: row.productId, warehouse: row.locationId ?? "" })}
          aria-label={`Edit warehouse policy for ${row.productName} at ${row.locationName}`}>Edit</Button></td>}
      </tr>)}</tbody>
    </table></div> : <Empty title="No stock matches these filters" /> : !error && <p role="status">Loading warehouse stock…</p>}
  </div>
}

function WarehousePolicyEditor({ initial, workspace, onClose, onSaved }: {
  initial: PolicyTarget; workspace: Workspace; onClose: () => void; onSaved: () => void
}) {
  const [productId, setProduct] = useState(initial.productId)
  const [warehouse, setWarehouse] = useState(initial.warehouse)
  const [minimum, setMinimum] = useState("")
  const [supplierId, setSupplier] = useState("")
  const [lead, setLead] = useState("")
  const [loading, setLoading] = useState(true)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const [loaded, setLoaded] = useState("")
  const scope = `${productId}/${warehouse}`
  const suppliers = workspace.parties.filter(party => party.kind === "supplier")

  useEffect(() => {
    let active = true
    setLoading(true); setError("")
    call<ReorderPlan>("get_warehouse_reorder_plan", { productId, warehouse }).then(
      data => {
        if (!active) return
        const row = data.rows[0]
        setMinimum(row?.minimumMilli != null ? String(row.minimumMilli / 1000) : "")
        setSupplier(!row?.supplierSuggested ? row?.supplierId ?? "" : "")
        setLead(row?.leadDays == null ? "" : String(row.leadDays))
        setLoaded(scope); setLoading(false)
      },
      reason => { if (active) { setError(errorText(reason)); setLoading(false) } },
    )
    return () => { active = false }
  }, [productId, warehouse, scope])

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy || loading || loaded !== scope) return
    setBusy(true); setError("")
    try {
      await call("set_warehouse_reorder_policy", { input: {
        productId, locationId: warehouse || null, minimumMilli: minimum ? decimalUnits(minimum, 3, "minimum stock") : null,
        supplierId: supplierId || null, leadDays: lead ? decimalUnits(lead, 0, "supplier lead time") : null,
      } })
      onSaved()
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  return <form className="panel panel-body stack" aria-label="Warehouse reorder policy" onSubmit={event => void save(event)}>
    <h3>Warehouse policy</h3>
    <div className="fields-two">
      <Field label="Policy item"><select value={productId} onChange={event => setProduct(event.target.value)} disabled={busy}>
        {workspace.products.map(product => <option key={product.id} value={product.id}>{product.name}</option>)}
      </select></Field>
      <Field label="Policy warehouse"><select value={warehouse} onChange={event => setWarehouse(event.target.value)} disabled={busy}>
        {(workspace.locations ?? [mainStockLocation]).map(location =>
          <option key={location.id ?? "main"} value={location.id ?? ""}>{location.name}</option>)}
      </select></Field>
      <Field label="Warehouse minimum" hint="Leave blank to clear this warehouse minimum."><input type="number" step="0.001" min="0"
        value={minimum} onChange={event => setMinimum(event.target.value)} disabled={loading || busy} /></Field>
      <Field label="Preferred supplier"><select value={supplierId} onChange={event => { setSupplier(event.target.value); setLead("") }} disabled={loading || busy}>
        <option value="">Choose a supplier</option>{suppliers.map(supplier => <option key={supplier.id} value={supplier.id}>{supplier.name}</option>)}
      </select></Field>
      <Field label="Supplier lead time (calendar days)"><input type="number" min="0" max="365" step="1" value={lead} disabled={loading || busy || !supplierId}
        onChange={event => setLead(event.target.value)} /></Field>
    </div>
    {error && <Notice danger>{error}</Notice>}
    <div className="page-actions"><Button onClick={onClose} disabled={busy}>Close policy</Button>
      <Button type="submit" variant="primary" disabled={busy || loading || loaded !== scope}>{busy ? "Saving…" : "Save warehouse policy"}</Button></div>
  </form>
}

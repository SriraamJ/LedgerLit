import { useEffect, useRef, useState, type FormEvent, type RefObject } from "react"
import { Button, Empty, Field, Notice } from "./components"
import { call, dayLabel, decimalUnits, errorText, money, quantity, type StockLocation } from "./data"
import { fixedReportValue } from "./report-export"

type Summary = {
  id: string; number: string; locationName: string; createdOn: string; postedOn: string | null
  itemCount: number; countedItems: number
}
type CountLine = {
  productId: string; productName: string; uqc: string | null; expectedMilli: number; expectedValuePaise: number
  countedMilli: number | null; unitCostPaise: number | null
}
type ReviewLine = { productId: string; adjustment: { countBeforeMilli: number; countedMilli: number; valueChangePaise: number } }
type Session = Summary & {
  revision: number; lines: CountLine[]
  review: { date: string; adjustments: ReviewLine[]; valueChangePaise: number } | null
}
type Edit = { count: string; cost: string }
type CountFilter = "all" | "uncounted" | "shortages" | "excesses"
const filters = { all: "All items", uncounted: "Uncounted", shortages: "Shortages", excesses: "Excesses" }
const signedQuantity = (milli: number) => `${milli > 0 ? "+" : ""}${quantity(milli)}`
const costInput = (cost: number | null) => cost == null ? "" : fixedReportValue(cost, "paise")
const quantityInput = (count: number | null) => count == null ? "" : fixedReportValue(count, "milli")
const fieldValue = (line: CountLine): Edit => ({ count: quantityInput(line.countedMilli), cost: costInput(line.unitCostPaise) })

export function WarehouseCounts({ locations, canWrite, onBusy, onPosted, closeGuard }: {
  locations: StockLocation[]; canWrite: boolean; onBusy: (busy: boolean) => void; onPosted: () => void
  closeGuard: RefObject<(() => Promise<boolean>) | null>
}) {
  const [location, setLocation] = useState("")
  const [list, setList] = useState<Summary[]>()
  const [session, setSession] = useState<Session>()
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState("")
  const [notice, setNotice] = useState("")
  const [revision, setRevision] = useState(0)
  const startRequest = useRef<{ location: string; id: string } | null>(null)

  useEffect(() => {
    if (session) return
    let active = true
    call<Summary[]>("list_warehouse_stock_counts").then(
      data => { if (active) setList(data) },
      reason => { if (active) setError(errorText(reason)) },
    )
    return () => { active = false }
  }, [session, revision])

  async function open(id?: string) {
    if (loading) return
    setLoading(true); setError(""); setNotice("")
    onBusy(true)
    try {
      if (id) {
        setSession(await call<Session>("get_warehouse_stock_count", { id }))
      } else {
        if (startRequest.current?.location !== location) startRequest.current = { location, id: crypto.randomUUID() }
        setSession(await call<Session>("start_warehouse_stock_count", { id: startRequest.current.id, locationId: location || null }))
        startRequest.current = null
      }
    } catch (reason) { setError(errorText(reason)) }
    finally { setLoading(false); onBusy(false) }
  }

  function toList() {
    setSession(undefined); setList(undefined); setError(""); setRevision(value => value + 1)
  }

  return <div className="drawer-body stack">
    {notice && <Notice>{notice}</Notice>}
    {error && <Notice danger>{error}</Notice>}
    {session ? <CountEditor key={session.id} session={session} canWrite={canWrite} closeGuard={closeGuard} onBusy={onBusy}
      onBack={toList}
      onUpdate={(next, message) => { setSession(next); setNotice(message ?? "") }}
      onPosted={next => { setSession(next); setNotice("Warehouse count posted."); onPosted() }}
      onDiscard={() => { toList(); setNotice("Draft count discarded.") }} /> : <>
      {canWrite && <form className="inline-form" onSubmit={(event: FormEvent) => { event.preventDefault(); void open() }}>
        <Field label="Count warehouse"><select value={location} onChange={event => setLocation(event.target.value)} disabled={loading}>
          {locations.map(item => <option key={item.id ?? "main"} value={item.id ?? ""}>{item.name}</option>)}
        </select></Field>
        <Button type="submit" variant="primary" disabled={loading}>Start stock count</Button>
      </form>}
      {list ? list.length ? <div className="table-scroll"><table className="ledger-table">
        <thead><tr><th scope="col">Count</th><th scope="col">Warehouse</th><th scope="col">Started</th><th scope="col">Progress</th><th scope="col">Status</th></tr></thead>
        <tbody>{list.map(row => <tr key={row.id}>
          <td><button className="document-link" onClick={() => void open(row.id)} disabled={loading}>{row.number}</button></td>
          <td>{row.locationName}</td><td>{dayLabel(row.createdOn)}</td>
          <td>{row.countedItems} of {row.itemCount} counted</td><td>{row.postedOn ? `Posted ${dayLabel(row.postedOn)}` : "Draft"}</td>
        </tr>)}</tbody>
      </table></div> : <Empty title="No warehouse stock counts" /> : !error && <p role="status">Loading count sessions…</p>}
    </>}
  </div>
}

function CountEditor({ session, canWrite, onBusy, closeGuard, onBack, onUpdate, onPosted, onDiscard }: {
  session: Session; canWrite: boolean; onBusy: (busy: boolean) => void
  closeGuard: RefObject<(() => Promise<boolean>) | null>
  onBack: () => void; onUpdate: (session: Session, notice?: string) => void; onPosted: (session: Session) => void; onDiscard: () => void
}) {
  const current = useRef(session)
  current.current = session
  const [edits, setEdits] = useState<Record<string, Edit>>({})
  const [search, setSearch] = useState("")
  const [filter, setFilter] = useState<CountFilter>("all")
  const [editing, setEditing] = useState(!session.review)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const [discard, setDiscard] = useState(false)
  const draft = !session.postedOn && canWrite
  const review = editing && !session.postedOn ? null : session.review
  const dirty = Object.keys(edits).length > 0
  const find = search.trim().toLowerCase()

  function change(line: CountLine, field: keyof Edit, value: string) {
    setError("")
    setEdits(previous => {
      const saved = fieldValue(line)
      const next = { ...(previous[line.productId] ?? saved), [field]: value }
      if (field === "count" && !next.cost) {
        try {
          if (decimalUnits(value, 3, "quantity") > line.expectedMilli && line.expectedMilli > 0) {
            const units = BigInt(line.expectedMilli)
            const cost = Number((BigInt(line.expectedValuePaise) * 1000n + units / 2n) / units)
            if (Number.isSafeInteger(cost)) next.cost = fixedReportValue(cost, "paise")
          }
        } catch { /* Leave validation to Save or Review. */ }
      }
      const updated = { ...previous }
      if (next.count === saved.count && next.cost === saved.cost) delete updated[line.productId]
      else updated[line.productId] = next
      return updated
    })
  }

  async function save(): Promise<Session> {
    if (!dirty) return current.current
    const lines = Object.entries(edits).map(([productId, edit]) => ({
      productId,
      countedMilli: edit.count.trim() ? decimalUnits(edit.count, 3, "counted quantity") : null,
      unitCostPaise: edit.cost.trim() ? decimalUnits(edit.cost, 2, "unit cost") : null,
    }))
    const next = await call<Session>("save_warehouse_stock_count", {
      input: { id: current.current.id, revision: current.current.revision, lines },
    })
    current.current = next
    setEdits({})
    onUpdate(next, "Count progress saved.")
    return next
  }

  async function saveForExit() {
    if (busy) return false
    if (!dirty) return true
    setBusy(true); onBusy(true); setError("")
    try { await save(); return true }
    catch (reason) { setError(errorText(reason)); return false }
    finally { setBusy(false); onBusy(false) }
  }

  useEffect(() => {
    closeGuard.current = saveForExit
    return () => { closeGuard.current = null }
  })

  async function run(action: "save" | "refresh" | "review" | "post" | "discard") {
    if (!draft || busy) return
    setBusy(true); onBusy(true); setError("")
    try {
      const base = action === "discard" ? session : await save()
      if (action === "save") return
      const args = { id: base.id, revision: base.revision }
      if (action === "discard") {
        await call("discard_warehouse_stock_count", args)
        onDiscard()
      } else {
        const next = await call<Session>(`${action}_warehouse_stock_count`, args)
        if (action === "post") {
          onPosted(next)
        } else {
          setEditing(action === "refresh")
          onUpdate(next, action === "refresh" ? "Stock refreshed. Recount items with blank quantities." : undefined)
        }
      }
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false); onBusy(false) }
  }

  function entered(line: CountLine): number | null {
    const text = (edits[line.productId] ?? fieldValue(line)).count.trim()
    if (!text) return null
    try { return decimalUnits(text, 3, "counted quantity") }
    catch { return null }
  }
  const enteredRows = session.lines.map(line => ({ line, counted: entered(line) }))
  const countedItems = enteredRows.filter(row => row.counted !== null).length
  const countRows = enteredRows.filter(({ line }) => line.productName.toLowerCase().includes(find)
    && (filter === "all" || (filter === "uncounted" ? line.countedMilli === null
      : line.countedMilli !== null && (filter === "shortages" ? line.countedMilli < line.expectedMilli : line.countedMilli > line.expectedMilli))))
  const reviewRows = review?.adjustments ?? []
  const names = new Map(session.lines.map(line => [line.productId, line]))
  const shortages = reviewRows.filter(row => row.adjustment.countedMilli < row.adjustment.countBeforeMilli).length

  return <div className="stack">
    <div className="page-actions">
      <Button disabled={busy} onClick={() => void saveForExit().then(ok => { if (ok) onBack() })}>All count sessions</Button>
      {draft && review && <Button disabled={busy} onClick={() => { setEditing(true); setError("") }}>Edit counts</Button>}
    </div>
    <dl className="detail-grid">
      <div><dt>Count</dt><dd>{session.number}</dd></div><div><dt>Warehouse</dt><dd>{session.locationName}</dd></div>
      <div><dt>Items counted</dt><dd>{countedItems} of {session.itemCount}</dd></div>
      <div><dt>Status</dt><dd>{session.postedOn ? `Posted ${dayLabel(session.postedOn)}` : dirty ? "Unsaved counts" : review ? "Reviewed" : "Draft"}</dd></div>
    </dl>
    {error && <Notice danger>{error}</Notice>}
    {review ? <>
      <dl className="detail-grid">
        <div><dt>Shortages</dt><dd>{shortages}</dd></div><div><dt>Excesses</dt><dd>{reviewRows.length - shortages}</dd></div>
        <div><dt>Net inventory value change</dt><dd>{money(review.valueChangePaise)}</dd></div>
      </dl>
      {reviewRows.length ? <div className="table-scroll"><table className="ledger-table">
        <thead><tr><th scope="col">Item</th><th scope="col" className="numeric">In books</th><th scope="col" className="numeric">Counted</th>
          <th scope="col" className="numeric">Quantity change</th><th scope="col" className="numeric">Value change</th></tr></thead>
        <tbody>{reviewRows.map(({ productId, adjustment }) => <tr key={productId}>
          <td><strong>{names.get(productId)?.productName}</strong></td>
          <td className="numeric">{quantity(adjustment.countBeforeMilli)}</td><td className="numeric">{quantity(adjustment.countedMilli)}</td>
          <td className="numeric">{signedQuantity(adjustment.countedMilli - adjustment.countBeforeMilli)}</td>
          <td className="numeric">{money(adjustment.valueChangePaise)}</td>
        </tr>)}</tbody>
      </table></div> : <Notice>Every counted quantity matches the books.</Notice>}
      {draft && <div className="page-actions">
        <Button disabled={busy} onClick={() => void run("review")}>Review again</Button>
        <Button variant="primary" disabled={busy} onClick={() => void run("post")}>{reviewRows.length ? "Post all reviewed adjustments" : "Complete count"}</Button>
      </div>}
    </> : <>
      <div className="fields-two">
        <Field label="Find item"><input value={search} onChange={event => setSearch(event.target.value)} /></Field>
        <Field label="Show"><select value={filter} onChange={event => setFilter(event.target.value as CountFilter)}>
          {Object.entries(filters).map(([value, name]) => <option value={value} key={value}>{name}</option>)}
        </select></Field>
      </div>
      <p className="subtle">Enter zero for an item you counted with no stock. Leave an item blank while it is still uncounted.</p>
      {countRows.length ? <div className="table-scroll"><table className="ledger-table">
        <thead><tr><th scope="col">Item</th><th scope="col" className="numeric">In books</th><th scope="col">Counted quantity</th>
          <th scope="col" className="numeric">Variance</th><th scope="col">Unit cost for excess (₹)</th></tr></thead>
        <tbody>{countRows.map(({ line, counted }) => {
          const edit = edits[line.productId] ?? fieldValue(line)
          return <tr key={line.productId}>
            <td><strong>{line.productName}</strong>{line.uqc && <div className="subtle">{line.uqc}</div>}</td>
            <td className="numeric">{quantity(line.expectedMilli)}</td>
            <td><input aria-label={`Counted quantity for ${line.productName}`} type="number" step="0.001" min="0"
              disabled={!draft || busy} value={edit.count} onChange={event => change(line, "count", event.target.value)} /></td>
            <td className="numeric">{counted == null ? "—" : signedQuantity(counted - line.expectedMilli)}</td>
            <td>{counted !== null && counted > line.expectedMilli ? <input aria-label={`Unit cost for ${line.productName}`} type="number" step="0.01" min="0"
              disabled={!draft || busy} value={edit.cost} onChange={event => change(line, "cost", event.target.value)} /> : "—"}</td>
          </tr>
        })}</tbody>
      </table></div> : <Empty title="No items match these filters" />}
      {draft && <div className="page-actions">
        <Button disabled={busy || !dirty} onClick={() => void run("save")}>Save progress</Button>
        <Button variant="primary" disabled={busy || !session.itemCount || countedItems !== session.itemCount} onClick={() => void run("review")}>Review variances</Button>
      </div>}
    </>}
    {draft && <div className="page-actions">
      <Button disabled={busy} onClick={() => void run("refresh")}>Refresh changed items</Button>
      {discard ? <>
        <Button variant="danger" disabled={busy} onClick={() => void run("discard")}>Confirm discard</Button>
        <Button disabled={busy} onClick={() => setDiscard(false)}>Keep count</Button>
      </> : <Button disabled={busy} onClick={() => setDiscard(true)}>Discard draft</Button>}
    </div>}
  </div>
}

import { useState, type FormEvent } from "react"
import { Button, Empty, Field, LedgerTable, Notice } from "./components"
import { call, errorText, type RegisterRow } from "./data"

type Kind = "sale" | "purchase"
type Criteria = { query: string; kind: Kind | null; from: string | null; through: string | null }

export function DocumentSearch({ initialKind, onOpen }: { initialKind?: Kind; onOpen: (row: RegisterRow) => void }) {
  const [results, setResults] = useState<{ criteria: Criteria; rows: RegisterRow[]; more: boolean } | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")

  async function search(criteria: Criteria, offset: number) {
    if (busy) return
    setBusy(true)
    setError("")
    if (offset === 0) setResults(null)
    try {
      const rows = await call<RegisterRow[]>("search_documents", { ...criteria, offset })
      setResults(previous => ({
        criteria, rows: [...(offset ? previous?.rows ?? [] : []), ...rows.slice(0, 50)], more: rows.length > 50,
      }))
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const form = new FormData(event.currentTarget)
    const query = String(form.get("query") ?? "").trim()
    const from = String(form.get("from") ?? "") || null
    const through = String(form.get("through") ?? "") || null
    const kind = (form.get("kind") || null) as Kind | null
    if (!query && !from && !through) {
      setError("Enter a document or party name, or choose a date range.")
      return
    }
    void search({ query, kind, from, through }, 0)
  }

  return <div className="drawer-body">
    <form className="stack" onSubmit={submit}>
      <Field label="Document number or party name"><input name="query" maxLength={200} disabled={busy} autoFocus /></Field>
      <div className="fields-three">
        <Field label="Document type"><select name="kind" defaultValue={initialKind ?? ""} disabled={busy}>
          <option value="">Sales and purchases</option><option value="sale">Sales invoices</option><option value="purchase">Purchase bills</option>
        </select></Field>
        <Field label="From date"><input name="from" type="date" disabled={busy} /></Field>
        <Field label="Through date"><input name="through" type="date" disabled={busy} /></Field>
      </div>
      <div><Button variant="primary" type="submit" disabled={busy}>{busy ? "Searching…" : "Search documents"}</Button></div>
    </form>
    {error && <Notice danger>{error}</Notice>}
    {results && (results.rows.length ? <>
      <LedgerTable rows={results.rows} open={onOpen} />
      {results.more && <div><Button disabled={busy} onClick={() => void search(results.criteria, results.rows.length)}>Load more</Button></div>}
    </> : <Empty title="No documents found">Try a different number, party name, or date range.</Empty>)}
  </div>
}

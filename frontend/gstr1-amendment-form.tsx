import { useState } from "react"
import { Button, Field, Notice, Overlay } from "./components"
import { errorText, monthLabel } from "./data"
import { amendmentDraft, exportAmendments, readFiledReturn, reviewAmendment, type Amendment } from "./gstr1-amendments"

export function Gstr1AmendmentForm({ gstin, month, periodStart, current, onClose }: {
  gstin: string; month: string; periodStart: string; current: string | null; onClose: () => void
}) {
  const [filed, setFiled] = useState<ReturnType<typeof readFiledReturn> | null>(null)
  const [key, setKey] = useState("")
  const [revision, setRevision] = useState("")
  const [hsn, setHsn] = useState("[]")
  const [queue, setQueue] = useState<Amendment[]>([])
  const [error, setError] = useState("")
  const [reading, setReading] = useState(false)
  const [confirmed, setConfirmed] = useState(false)
  const record = filed?.records.find(candidate => candidate.key === key)

  function choose(key: string) {
    const record = filed?.records.find(candidate => candidate.key === key)
    setKey(key)
    setRevision(record ? amendmentDraft(record) : "")
    setHsn("[]")
    setError("")
  }

  async function load(file: File) {
    choose("")
    setFiled(null)
    setConfirmed(false)
    setReading(true)
    try {
      if (file.size > 5_000_000) throw new Error("Choose a filed JSON file of up to 5 MB.")
      const source = readFiledReturn((await file.text()).replace(/^\uFEFF/, ""), gstin, periodStart)
      if (!source.records.length) throw new Error("This return has no supported invoice, credit note or B2C group to amend.")
      setFiled(source)
    } catch (reason) { setError(errorText(reason)) }
    finally { setReading(false) }
  }

  function add() {
    if (!filed || !record || !confirmed) return
    try {
      const amendment = reviewAmendment(record, filed.fp, revision, hsn)
      if (queue.some(entry => entry.originalPeriod === filed.fp && entry.source.key === key)) {
        throw new Error("This record is already in the correction list. Remove it before adding a replacement.")
      }
      setQueue([...queue, amendment])
      choose("")
    } catch (reason) { setError(errorText(reason)) }
  }

  function download(review: boolean) {
    try {
      const json = review ? JSON.stringify({ gstin, correctionMonth: month, amendments: queue }, null, 2)
        : exportAmendments(current, queue, gstin, month)
      if (new Blob([json]).size > 5_000_000) throw new Error("The generated file exceeds 5 MB. Review a smaller set of amendments.")
      const url = URL.createObjectURL(new Blob([json], { type: "application/json" }))
      const link = document.createElement("a")
      link.href = url
      link.download = `ledgerlit-gstr1-amendments-${month}${review ? "-review" : "-preview"}.json`
      document.body.append(link)
      link.click()
      link.remove()
      window.setTimeout(() => URL.revokeObjectURL(url), 1000)
      setError("")
    } catch (reason) { setError(errorText(reason)) }
  }

  return <Overlay title="GSTR-1 amendments" subtitle={monthLabel(month)} wide busy={reading} onClose={onClose}>
    <div className="drawer-body stack">
      <Field label="Previously filed GSTR-1 JSON"><input type="file" accept=".json,application/json" disabled={reading}
        onChange={event => { if (event.target.files?.[0]) void load(event.target.files[0]) }} /></Field>
      {filed && <>
        <label className="check-field"><input type="checkbox" checked={confirmed} onChange={event => setConfirmed(event.target.checked)} />
          I checked these figures against the return as filed.</label>
        <Field label="Record to amend"><select value={key} onChange={event => choose(event.target.value)}><option value="">Select a record</option>
          {filed.records.map(entry => <option value={entry.key} key={entry.key}>{entry.label}</option>)}</select></Field>
      </>}
      {record && <>
        <details><summary>View original record</summary><pre>{amendmentDraft(record)}</pre></details>
        <Field label="Replacement details" hint="Edit the document number, date, value or rate rows. Amounts are in rupees.">
          <textarea rows={9} spellCheck={false} value={revision} onChange={event => setRevision(event.target.value)} />
        </Field>
        <Field label="Table 12 adjustments" hint="For amount changes, enter signed differences by HSN, unit and rate. Use hsn_sc, uqc, rt, qty, txval and the applicable tax fields.">
          <textarea rows={4} spellCheck={false} value={hsn} onChange={event => setHsn(event.target.value)} />
        </Field>
        <div className="page-actions"><Button onClick={add} disabled={!confirmed}>Add amendment</Button></div>
      </>}
      {queue.length > 0 && <section className="stack"><h3>Amendments for this export</h3>
        {queue.map(entry => <div className="inline-form" key={entry.originalPeriod + entry.source.key}>
          <span>{entry.source.label} · {entry.originalPeriod.slice(0, 2)}/{entry.originalPeriod.slice(2)}</span>
          <Button onClick={() => setQueue(queue.filter(candidate => candidate !== entry))}>Remove</Button>
        </div>)}
      </section>}
      {error && <Notice danger>{error}</Notice>}
    </div>
    <div className="drawer-actions">
      <Button disabled={!queue.length} onClick={() => download(true)}>Save review record</Button>
      <Button variant="primary" disabled={!queue.length} onClick={() => download(false)}>Download amendment preview</Button>
    </div>
  </Overlay>
}

import { useState, type FormEvent } from "react"
import { DownloadSimpleIcon, FileCodeIcon } from "@phosphor-icons/react"
import { Button, Field, Notice } from "./components"
import { call, errorText, type RegisterRow } from "./data"
import { einvoiceSchemaIssues } from "./einvoice-schema"

type Snapshot = Record<string, unknown>
type Review = { issues: string[]; notes: string[]; json: string | null }
const text = (value: unknown) => typeof value === "string" ? value : ""

function PartyAddress({ side, data, gstin, disabled }: { side: "seller" | "buyer"; data: string; gstin: string; disabled: boolean }) {
  const label = side === "seller" ? "Seller" : "Buyer"
  const [first, ...second] = data.split(/\r?\n/).map((part) => part.trim()).filter(Boolean)
  return <section className="einvoice-party" aria-label={`${label} address`}>
    <h4>{label}</h4>
    <p className="subtle">{gstin}</p>
    <Field label={`${label} address line 1`}><input name={`${side}Address1`} defaultValue={first} maxLength={100} required disabled={disabled} /></Field>
    <Field label={`${label} address line 2`}><input name={`${side}Address2`} defaultValue={second.join(", ")} maxLength={100} disabled={disabled} /></Field>
    <div className="fields-two">
      <Field label={`${label} city or town`}><input name={`${side}City`} maxLength={50} required disabled={disabled} /></Field>
      <Field label={`${label} PIN code`}><input name={`${side}Pin`} inputMode="numeric" pattern="[1-9][0-9]{5}" maxLength={6} required disabled={disabled} /></Field>
    </div>
  </section>
}

export function EInvoiceExport({ row, snapshot, canClassify }: { row: RegisterRow; snapshot: Snapshot; canClassify: boolean }) {
  const [open, setOpen] = useState(false)
  const [busy, setBusy] = useState(false)
  const [review, setReview] = useState<Review | null>(null)
  const [error, setError] = useState("")
  const [classifying, setClassifying] = useState(false)
  const [classificationMessage, setClassificationMessage] = useState("")
  const customer = snapshot.customer as Snapshot | undefined
  const lines = Array.isArray(snapshot.lines) ? snapshot.lines as Snapshot[] : []
  if (row.kind !== "sale" || snapshot.documentType !== "tax_invoice" || snapshot.taxpayerType !== "regular" || !text(customer?.gstin)) return null

  async function run(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    const form = new FormData(event.currentTarget)
    const field = (name: string) => String(form.get(name) ?? "").trim()
    const address = (side: "seller" | "buyer") => ({
      address1: field(`${side}Address1`), address2: field(`${side}Address2`),
      city: field(`${side}City`), pin: field(`${side}Pin`),
    })
    setBusy(true)
    setReview(null)
    setError("")
    try {
      const prepared = await call<Review>("review_einvoice", {
        input: { invoiceId: row.id, seller: address("seller"), buyer: address("buyer"), buyerLegalName: field("buyerLegalName") },
      })
      const schemaIssues = prepared.json ? einvoiceSchemaIssues(prepared.json) : []
      setReview(schemaIssues.length ? { ...prepared, issues: [...prepared.issues, ...schemaIssues], json: null } : prepared)
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  async function classify(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy || classifying) return
    const form = new FormData(event.currentTarget)
    const formElement = event.currentTarget
    const field = (name: string) => String(form.get(name) ?? "").trim()
    const position = Number(field("position"))
    setClassifying(true)
    setReview(null)
    setError("")
    setClassificationMessage("")
    try {
      await call("record_invoice_line_filing_codes", {
        invoiceId: row.id, position, hsn: field("hsn"), uqc: field("uqc"), reason: field("reason"),
      })
      setClassificationMessage(`Filing codes recorded for line ${position}.`)
      formElement.reset()
    } catch (reason) { setError(errorText(reason)) }
    finally { setClassifying(false) }
  }

  function download() {
    if (!review?.json) return
    const url = URL.createObjectURL(new Blob([review.json], { type: "application/json" }))
    const link = document.createElement("a")
    link.href = url
    link.download = `einvoice-draft-${row.reference.replaceAll("/", "-")}.json`
    document.body.append(link)
    link.click()
    link.remove()
    window.setTimeout(() => URL.revokeObjectURL(url), 1000)
  }

  return <section className="stack" aria-label="E-invoice export">
    <div className="simple-row"><h3>E-invoice JSON</h3>
      <Button disabled={busy || classifying} aria-expanded={open} onClick={() => setOpen(!open)}><FileCodeIcon />{open ? "Hide export" : "Prepare JSON"}</Button>
    </div>
    {open && <>
      {canClassify && lines.length > 0 && <details>
        <summary>Record missing or corrected filing codes</summary>
        <form className="stack einvoice-classification" onSubmit={(event) => void classify(event)}>
          <Field label="Invoice line"><select name="position" disabled={busy || classifying}>
            {lines.map((line, index) => <option key={index} value={index + 1}>{index + 1} · {text(line.productName)}</option>)}
          </select></Field>
          <div className="fields-two">
            <Field label="Goods HSN"><input name="hsn" inputMode="numeric" pattern="[0-9]{4}([0-9]{2}){0,2}" maxLength={8} required disabled={busy || classifying} /></Field>
            <Field label="UQC"><input name="uqc" maxLength={3} required disabled={busy || classifying} /></Field>
          </div>
          <Field label="Reason for classification"><input name="reason" maxLength={200} required disabled={busy || classifying} /></Field>
          <div className="page-actions"><Button type="submit" disabled={busy || classifying}>Record filing codes</Button></div>
          {classificationMessage && <p className="subtle" role="status">{classificationMessage}</p>}
        </form>
      </details>}
      <form className="stack" onSubmit={(event) => void run(event)} onChange={() => { setReview(null); setError("") }}>
        <p className="subtle">Prepare an INV-01 draft for IRIS IRP. Use the legal name and addresses that apply to this invoice.</p>
        <Field label="Buyer legal name"><input name="buyerLegalName" defaultValue={text(customer?.name)} maxLength={100} required disabled={busy} /></Field>
        <div className="fields-two einvoice-addresses">
          <PartyAddress side="seller" data={text(snapshot.supplierAddress)} gstin={text(snapshot.supplierGstin)} disabled={busy} />
          <PartyAddress side="buyer" data={text(customer?.billingAddress)} gstin={text(customer?.gstin)} disabled={busy} />
        </div>
        {error && <Notice danger>{error}</Notice>}
        {!!review?.issues.length && <Notice danger><ul>{review.issues.map((issue, index) => <li key={index}>{issue}</li>)}</ul></Notice>}
        {review?.json && <p className="subtle" role="status">Local checks passed. IRIS bulk-upload verification is pending.</p>}
        {!!review?.notes.length && <Notice><ul>{review.notes.map((note) => <li key={note}>{note}</li>)}</ul></Notice>}
        <div className="page-actions">
          <Button type="submit" disabled={busy || classifying}>{busy ? "Checking…" : "Review JSON"}</Button>
          {review?.json && <Button variant="primary" onClick={download}><DownloadSimpleIcon />Download JSON draft</Button>}
        </div>
      </form>
    </>}
  </section>
}

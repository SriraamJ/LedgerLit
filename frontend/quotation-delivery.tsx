import { useEffect, useState, type FormEvent } from "react"
import { invoke } from "@tauri-apps/api/core"
import { createPortal, flushSync } from "react-dom"
import { Button, Field, Notice } from "./components"
import { call, errorText, type Workspace } from "./data"
import { PrintableDocument } from "./document-print"
import { TemplateSelect, type DocumentTemplate } from "./document-templates"
import { quotationPrintData } from "./invoice-print-data"
import type { Quotation } from "./quotations"

export function QuotationDelivery({ quote, workspace, canShare }: { quote: Quotation; workspace: Workspace; canShare: boolean }) {
  const [template, setTemplate] = useState<DocumentTemplate>(workspace.invoiceDesign?.quotationTemplate ?? "classic")
  const [busy, setBusy] = useState(false)
  const [printing, setPrinting] = useState(false)
  const [emailOpen, setEmailOpen] = useState(false)
  const [email, setEmail] = useState("")
  const [path, setPath] = useState("")
  const [error, setError] = useState("")
  const [channel, setChannel] = useState<"email" | "whatsapp">()
  useEffect(() => {
    const clear = () => setPrinting(false)
    window.addEventListener("afterprint", clear)
    return () => window.removeEventListener("afterprint", clear)
  }, [])

  async function deliver(share?: "email" | "whatsapp") {
    if (busy) return
    setBusy(true); setError(""); setPath(""); setChannel(undefined)
    try {
      const { makeInvoicePdf } = await import("./auditor-invoice-pdf")
      const pdf = await makeInvoicePdf(quotationPrintData(quote, workspace, template))
      const saved = await invoke<string>("save_quotation_pdf", pdf, { headers: {
        "x-ledgerlit-quotation-id": quote.id, "x-ledgerlit-quotation-revision": String(quote.revision),
      } })
      setPath(saved)
      if (share) {
        await call("open_quotation_share", { id: quote.id, channel: share, email: share === "email" ? email.trim() : null })
        setChannel(share)
      }
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  function print() {
    try {
      flushSync(() => setPrinting(true))
      window.print()
    } catch (reason) { setPrinting(false); setError(errorText(reason)) }
  }

  return <section className="stack" aria-label="Quotation PDF and sharing">
    <div className="page-actions">
      <TemplateSelect label="Quotation template" value={template} onChange={value => {
        setTemplate(value); setPath(""); setChannel(undefined)
      }} disabled={busy} />
      <Button onClick={() => void deliver()} disabled={busy}>Download PDF</Button>
      <Button onClick={print} disabled={busy}>Print quotation</Button>
      {canShare && <>
        <Button onClick={() => setEmailOpen(value => !value)} disabled={busy}>Email quotation</Button>
        <Button onClick={() => void deliver("whatsapp")} disabled={busy}>Share on WhatsApp</Button>
      </>}
    </div>
    {emailOpen && <form className="inline-form" onSubmit={(event: FormEvent) => { event.preventDefault(); void deliver("email") }}>
      <Field label="Recipient email"><input type="email" required maxLength={254} value={email} onChange={event => setEmail(event.target.value)} disabled={busy} /></Field>
      <Button type="submit" disabled={busy}>Save PDF and open email draft</Button>
    </form>}
    {busy && <p role="status">Preparing quotation PDF…</p>}
    {error && <Notice danger>{error}</Notice>}
    {path && <Notice><div><strong>PDF saved</strong><p style={{ overflowWrap: "anywhere" }}>{path}</p>
      {channel && <p>Attach this file in {channel === "email" ? "the email draft" : "WhatsApp"}, review the message, then send it.</p>}</div></Notice>}
    {printing && createPortal(<PrintableDocument invoice={quotationPrintData(quote, workspace, template)} />, document.body)}
  </section>
}

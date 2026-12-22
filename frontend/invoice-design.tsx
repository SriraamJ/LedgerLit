import { useState, type FormEvent } from "react"
import { Button, Field, Notice } from "./components"
import { call, errorText, type InvoiceDesign } from "./data"
import { TemplateSelect, type DocumentTemplate } from "./document-templates"

const blank: InvoiceDesign = { displayName: "", logo: null, bankName: "", accountName: "", accountNumber: "", ifsc: "" }

async function invoiceLogo(file: File) {
  if (!["image/png", "image/jpeg"].includes(file.type) || file.size > 2 * 1024 * 1024) {
    throw new Error("Choose a PNG or JPEG up to 2 MB.")
  }
  const image = await createImageBitmap(file)
  try {
    const scale = Math.min(1, 320 / Math.max(image.width, image.height))
    const canvas = document.createElement("canvas")
    canvas.width = Math.max(1, Math.round(image.width * scale))
    canvas.height = Math.max(1, Math.round(image.height * scale))
    const context = canvas.getContext("2d")
    if (!context) throw new Error("The logo could not be prepared.")
    context.drawImage(image, 0, 0, canvas.width, canvas.height)
    return canvas.toDataURL("image/png")
  } finally { image.close() }
}

export function InvoiceDesignSettings({ design, onSaved }: { design?: InvoiceDesign; onSaved: () => void }) {
  const [logo, setLogo] = useState(design?.logo ?? null)
  const [invoiceTemplate, setInvoiceTemplate] = useState<DocumentTemplate>(design?.invoiceTemplate ?? "classic")
  const [quotationTemplate, setQuotationTemplate] = useState<DocumentTemplate>(design?.quotationTemplate ?? "classic")
  const [busy, setBusy] = useState(false)
  const [message, setMessage] = useState("")
  const [error, setError] = useState("")
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    const data = new FormData(event.currentTarget)
    const field = (name: keyof InvoiceDesign) => String(data.get(name) ?? "").trim()
    setBusy(true); setError(""); setMessage("")
    try {
      await call("save_invoice_design", { input: {
        displayName: field("displayName"), logo, bankName: field("bankName"), accountName: field("accountName"),
        accountNumber: field("accountNumber"), ifsc: field("ifsc"), invoiceTemplate, quotationTemplate,
      } })
      setMessage("Document design saved")
      onSaved()
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }
  return <section className="panel">
    <div className="panel-head"><h2>Document design</h2></div>
    <form className="panel-body stack" onSubmit={event => void submit(event)}>
      <div className="fields-two">
        <TemplateSelect label="Default invoice template" value={invoiceTemplate} onChange={setInvoiceTemplate} disabled={busy} preview />
        <TemplateSelect label="Default quotation template" value={quotationTemplate} onChange={setQuotationTemplate} disabled={busy} preview />
      </div>
      <Field label="Display name" hint="Optional. The invoice also shows the company’s legal name.">
        <input name="displayName" maxLength={140} defaultValue={design?.displayName} disabled={busy} />
      </Field>
      <div className="inline-form">
        <Field label="Company logo" hint="PNG or JPEG up to 2 MB"><input type="file" accept="image/png,image/jpeg" disabled={busy}
          onChange={async event => {
            const file = event.target.files?.[0]
            event.target.value = ""
            if (!file) return
            setBusy(true); setError(""); setMessage("")
            try { setLogo(await invoiceLogo(file)) }
            catch (reason) { setError(errorText(reason)) }
            finally { setBusy(false) }
          }} /></Field>
        {logo && <><img src={logo} alt="Company logo preview" width={80} /><Button disabled={busy} onClick={() => setLogo(null)}>Remove logo</Button></>}
      </div>
      <h3>Bank details on invoices</h3>
      <p className="subtle">Enter all four fields to print payment instructions on your sales invoices.</p>
      <div className="fields-two">
        {([["bankName","Bank name",100],["accountName","Account holder",140],["accountNumber","Account number",34],["ifsc","IFSC",11]] as const)
          .map(([key,label,max]) => <Field key={key} label={label}>
            <input name={key} maxLength={max} inputMode={key === "accountNumber" ? "numeric" : undefined}
              defaultValue={(design ?? blank)[key]} disabled={busy} />
          </Field>)}
      </div>
      {error && <Notice danger>{error}</Notice>}{message && <Notice>{message}</Notice>}
      <div className="page-actions"><Button type="submit" variant="primary" disabled={busy}>Save document design</Button></div>
    </form>
  </section>
}

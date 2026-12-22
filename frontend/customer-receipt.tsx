import { useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { Button, Notice } from "./components"
import { call, errorText } from "./data"

export type CustomerReceipt = {
  id: string; companyName: string; gstin: string | null; customerName: string
  paymentDate: string; reference: string | null; cashPaise: number; bankPaise: number; totalPaise: number
  allocations: { reference: string; documentDate: string; amountPaise: number; openingBalance: boolean }[]
}

export function CustomerReceiptExport({ paymentId }: { paymentId: string }) {
  const [busy, setBusy] = useState(false)
  const [saved, setSaved] = useState("")
  const [error, setError] = useState("")

  async function save() {
    if (busy) return
    setBusy(true)
    setSaved("")
    setError("")
    try {
      const receipt = await call<CustomerReceipt>("get_customer_payment_receipt", { id: paymentId })
      const { makeCustomerReceiptPdf } = await import("./auditor-invoice-pdf")
      const bytes = await makeCustomerReceiptPdf(receipt)
      setSaved(await invoke<string>("save_customer_payment_receipt", bytes, {
        headers: { "x-ledgerlit-payment-id": paymentId },
      }))
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  return <section className="stack" aria-label="Customer receipt PDF">
    <div><Button onClick={() => void save()} disabled={busy}>{busy ? "Saving receipt…" : "Save receipt PDF"}</Button></div>
    {error && <Notice danger>{error}</Notice>}
    {saved && <Notice><div><strong>Receipt PDF saved</strong><p style={{ overflowWrap: "anywhere" }}>{saved}</p></div></Notice>}
  </section>
}

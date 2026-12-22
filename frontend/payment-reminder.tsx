import { useEffect, useState } from "react"
import { Button, Field, Notice } from "./components"
import { call, dayLabel, errorText, money, type Outstanding, type Party } from "./data"

export function reminderPhone(phone: string | null | undefined) {
  const match = /^(?:\+91)?([0-9]{10})$/.exec((phone ?? "").replaceAll(" ", ""))
  return match ? `91${match[1]}` : null
}

export function paymentReminderMessage(customer: string, company: string, day: string, rows: Outstanding[]) {
  const valid = rows.filter(row => row.outstandingPaise > 0)
  const total = valid.reduce((sum, row) => sum + row.outstandingPaise, 0)
  if (!Number.isSafeInteger(total)) throw new Error("The outstanding total is too large to include in a reminder.")
  const lineText = (value: string) => value.replace(/\s+/g, " ").trim()
  const heading = `Hi ${lineText(customer)}, a payment reminder from ${lineText(company)}. Outstanding as of ${dayLabel(day)}:`
  const footer = `Total outstanding: ${money(total)}. Please let us know if you have already paid. Thank you.`
  const lines: string[] = []
  function render(entries: string[]) {
    const more = valid.length - entries.length
    return [heading, ...entries, ...(more ? [`And ${more} more outstanding ${more === 1 ? "entry" : "entries"}.`] : []), "", footer].join("\n")
  }
  for (const row of valid) {
    const line = `• ${row.openingBalance ? "Opening balance" : lineText(row.documentReference)} (${dayLabel(row.documentDate)}): ${money(row.outstandingPaise)}`
    if (render([...lines, line]).length > 1800) break
    lines.push(line)
  }
  return render(lines)
}

export function PaymentReminder({ party, companyName, day }: { party: Party; companyName: string; day: string }) {
  const phone = reminderPhone(party.phone)
  const [message, setMessage] = useState("")
  const [balance, setBalance] = useState<number | null>(null)
  const [loading, setLoading] = useState(Boolean(phone))
  const [opening, setOpening] = useState(false)
  const [opened, setOpened] = useState(false)
  const [error, setError] = useState("")

  useEffect(() => {
    if (!phone) return
    let active = true
    call<Outstanding[]>("list_outstanding_documents", {
      direction: "customer_receipt", asOf: day, partyId: party.id, limit: 200, offset: 0, allRows: true,
    }).then(rows => {
      if (!active) return
      const outstanding = rows.filter(row => row.outstandingPaise > 0)
      setMessage(outstanding.length ? paymentReminderMessage(party.name, companyName, day, outstanding) : "")
      setBalance(outstanding.reduce((sum, row) => sum + row.outstandingPaise, 0))
    }).catch(reason => { if (active) setError(errorText(reason)) })
      .finally(() => { if (active) setLoading(false) })
    return () => { active = false }
  }, [phone, party.id, party.name, companyName, day])

  async function openChat() {
    if (!phone || !message.trim() || opening) return
    setOpening(true)
    setOpened(false)
    setError("")
    try {
      await call("open_customer_payment_reminder", { customerId: party.id, expectedPhone: phone, message })
      setOpened(true)
    } catch (reason) { setError(errorText(reason)) }
    finally { setOpening(false) }
  }

  return <div className="drawer-body">
    {!phone && <Notice>Add a valid phone number in Parties to open a WhatsApp reminder for this customer.</Notice>}
    {error && <Notice danger>{error}</Notice>}
    {loading && <p role="status">Loading outstanding invoices…</p>}
    {balance === 0 && <Notice>This customer has no outstanding invoices or opening balance.</Notice>}
    {balance !== null && balance > 0 && <>
      <dl className="detail-grid"><div><dt>Recipient</dt><dd>+{phone}</dd></div><div><dt>Outstanding today</dt><dd>{money(balance)}</dd></div></dl>
      <Field label="Review reminder"><textarea rows={9} value={message} maxLength={1800} disabled={opening}
        onChange={event => { setMessage(event.target.value); setOpened(false) }} /></Field>
      <div className="page-actions"><Button variant="primary" disabled={!message.trim() || opening} onClick={() => void openChat()}>
        {opening ? "Opening…" : "Open WhatsApp chat"}
      </Button></div>
      {opened && <Notice>Review the prefilled reminder in WhatsApp, then click Send.</Notice>}
    </>}
  </div>
}

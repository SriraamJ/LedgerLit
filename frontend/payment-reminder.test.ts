import { expect, test } from "vitest"
import { paymentReminderMessage, reminderPhone } from "./payment-reminder"
import { money, type Outstanding } from "./data"

function bill(reference: string, balance: number, openingBalance = false): Outstanding {
  return { documentId: reference, partyId: "customer", partyName: "Customer", documentDate: "2026-04-01",
    documentReference: reference, totalPaise: 10000, paidPaise: 10000 - balance,
    creditedPaise: 0, outstandingPaise: balance, openingBalance }
}

test("reminders use unpaid balances and omit fully paid invoices", () => {
  const message = paymentReminderMessage("Customer", "Example Co", "2026-04-03", [
    bill("INV-1", 2500), bill("FULLY-PAID", 0), bill("opening", 1000, true),
  ])
  expect(message).toContain(`INV-1 (01 Apr 2026): ${money(2500)}`)
  expect(message).toContain("Opening balance")
  expect(message).toContain(`Total outstanding: ${money(3500)}`)
  expect(message).not.toContain("FULLY-PAID")
})

test("long reminders disclose omitted entries and retain the full balance", () => {
  const rows = Array.from({ length: 60 }, (_, index) => bill(`Invoice-${index}-${"x".repeat(55)}`, 10000))
  const message = paymentReminderMessage("Customer", "Example Co", "2026-04-03", rows)
  const displayed = message.split("\n").filter(line => line.startsWith("• ")).length
  expect(message.length).toBeLessThanOrEqual(1800)
  expect(message).toContain(`And ${rows.length - displayed} more outstanding entries.`)
  expect(message).toContain(`Total outstanding: ${money(600000)}`)
  expect(reminderPhone("+91 9876543210")).toBe("919876543210")
  expect(reminderPhone("123")).toBeNull()
})

import { expect, test } from "vitest"
import { readBankCsv } from "./bank-reconciliation"

const csv = (body: string) => new File(["\uFEFFDate,Description,Amount,Reference\r\n" + body], "statement.csv")

test("reads statement dates, quoted descriptions, leading zeros and signed paise", async () => {
  const rows = await readBankCsv(csv('2026-12-03,"Deposit, customer",1025.15,00000124\r\n04/12/2026,Fee,-2.50,\r\n'))
  expect(rows).toEqual([
    { date: "2026-12-03", description: "Deposit, customer", amountPaise: 102515, reference: "00000124" },
    { date: "2026-12-04", description: "Fee", amountPaise: -250, reference: "" },
  ])
})

test("rejects amounts that cannot be represented in paise", async () => {
  await expect(readBankCsv(csv("2026-12-03,Deposit,12.345,REF\r\n"))).rejects.toThrow("Row 2")
})

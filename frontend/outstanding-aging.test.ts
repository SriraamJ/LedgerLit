import { expect, test } from "vitest"
import type { Outstanding } from "./data"
import { outstandingAging } from "./outstanding-aging"

test("groups every outstanding balance by non-overlapping age bands and party ID", () => {
  const asOf = "2026-12-16"
  const rows: Outstanding[] = [0, 30, 31, 60, 61, 90, 91, 150].map((age, index) => ({
    documentId: String(index), documentReference: String(index), partyId: index < 7 ? "a" : "b", partyName: "Example",
    documentDate: new Date(Date.parse(asOf) - age * 86_400_000).toISOString().slice(0, 10),
    totalPaise: 1000, paidPaise: 800, creditedPaise: 100, outstandingPaise: 100,
  }))
  const report = outstandingAging(rows, asOf)
  expect(report.documents.map(({ ageDays }) => ageDays)).toEqual([0, 30, 31, 60, 61, 90, 91, 150])
  expect(report.totals).toEqual({ days0To30: 200, days31To60: 200, days61To90: 200, days91Plus: 200, totalPaise: 800 })
  expect(report.parties.map(({ id, balances }) => [id, balances.totalPaise])).toEqual([["a", 700], ["b", 100]])
  expect(outstandingAging([], asOf).totals.totalPaise).toBe(0)
})

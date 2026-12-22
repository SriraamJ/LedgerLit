import type { Outstanding } from "./data"

export const agingBuckets = [
  { key: "days0To30", label: "0–30 days", through: 30 },
  { key: "days31To60", label: "31–60 days", through: 60 },
  { key: "days61To90", label: "61–90 days", through: 90 },
  { key: "days91Plus", label: "91+ days", through: Infinity },
] as const

type Bucket = typeof agingBuckets[number]
type Balances = Record<Bucket["key"], number> & { totalPaise: number }
const emptyBalances = (): Balances => ({ days0To30: 0, days31To60: 0, days61To90: 0, days91Plus: 0, totalPaise: 0 })

export function outstandingAging(rows: Outstanding[], asOf: string) {
  const asOfTime = Date.parse(asOf)
  const totals = emptyBalances()
  const parties = new Map<string, { id: string; name: string; balances: Balances }>()
  const documents = rows.map((row) => {
    const ageDays = (asOfTime - Date.parse(row.documentDate)) / 86_400_000
    const bucket = agingBuckets.find(({ through }) => ageDays <= through)
    if (!bucket || ageDays < 0) throw new Error("An outstanding document has an invalid date for this report.")
    let party = parties.get(row.partyId)
    if (!party) {
      party = { id: row.partyId, name: row.partyName, balances: emptyBalances() }
      parties.set(row.partyId, party)
    }
    for (const balance of [totals, party.balances]) {
      balance[bucket.key] += row.outstandingPaise
      balance.totalPaise += row.outstandingPaise
      if (!Number.isSafeInteger(balance.totalPaise)) throw new Error("The outstanding balance exceeds the supported range.")
    }
    return { row, ageDays, bucket }
  })
  return { documents, totals, parties: [...parties.values()].sort((a, b) => a.name.localeCompare(b.name) || a.id.localeCompare(b.id)) }
}

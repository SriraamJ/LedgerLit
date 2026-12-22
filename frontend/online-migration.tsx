import { useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { Button, Notice } from "./components"
import { errorText, money, titleCase } from "./data"

type MigrationReview = {
  companyName: string
  backupCreatedAt: string
  verifiedTables: number
  invoiceCount: number
  invoiceTotalPaise: number
  latestInvoiceNumber: string | null
  quotationCount: number
  productsWithStock: number
  stockValuePaise: number
  journalLineCount: number
  accountBalances: { accountCode: string; debitPaise: number; creditPaise: number }[]
}

export function OnlineMigration() {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const [review, setReview] = useState<MigrationReview>()

  async function checkBooks() {
    setBusy(true)
    setError("")
    setReview(undefined)
    try {
      setReview(await invoke<MigrationReview>("review_online_migration"))
    } catch (reason) {
      setError(errorText(reason))
    } finally {
      setBusy(false)
    }
  }

  return <section className="panel">
    <div className="panel-head"><div><h2>Online migration check</h2><p>LedgerLit prepares and verifies a copy of your current books on this computer.</p></div>
      <Button disabled={busy} onClick={() => void checkBooks()}>Check my books</Button>
    </div>
    <div className="panel-body stack">
      {busy && <p className="subtle" role="status">Restoring and comparing the copy…</p>}
      {error && <Notice danger>{error}</Notice>}
      {review && <>
        <Notice>The restored copy matches the backup across {review.verifiedTables} tables.</Notice>
        <dl className="detail-grid">
          <div><dt>Company</dt><dd>{review.companyName}</dd></div>
          <div><dt>Backup created</dt><dd>{new Date(review.backupCreatedAt).toLocaleString()}</dd></div>
          <div><dt>Invoices recorded</dt><dd>{review.invoiceCount}</dd></div>
          <div><dt>Recorded invoice total</dt><dd>{money(review.invoiceTotalPaise)}</dd></div>
          <div><dt>Latest invoice number</dt><dd>{review.latestInvoiceNumber ?? "—"}</dd></div>
          <div><dt>Quotations</dt><dd>{review.quotationCount}</dd></div>
          <div><dt>Products with stock</dt><dd>{review.productsWithStock}</dd></div>
          <div><dt>Remaining FIFO stock value</dt><dd>{money(review.stockValuePaise)}</dd></div>
          <div><dt>Journal lines</dt><dd>{review.journalLineCount}</dd></div>
        </dl>
        <details>
          <summary>Account totals from the backup</summary>
          <div className="table-scroll"><table className="ledger-table">
            <thead><tr><th scope="col">Account</th><th scope="col">Debits</th><th scope="col">Credits</th></tr></thead>
            <tbody>{review.accountBalances.map(balance => <tr key={balance.accountCode}>
              <th scope="row">{titleCase(balance.accountCode)}</th><td>{money(balance.debitPaise)}</td><td>{money(balance.creditPaise)}</td>
            </tr>)}</tbody>
          </table></div>
        </details>
      </>}
    </div>
  </section>
}

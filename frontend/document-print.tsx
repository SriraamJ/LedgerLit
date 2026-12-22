import type { RegisterRow, Workspace } from "./data"
import { invoicePrintData, type Snapshot } from "./invoice-print-data"
import type { DocumentTemplate } from "./document-templates"
import "./document-print.css"

export function PrintDocument({ row, snapshot, workspace, original, template }: {
  row: RegisterRow; snapshot: Snapshot; workspace: Workspace; original?: Snapshot; template?: DocumentTemplate
}) {
  const invoice = invoicePrintData(row, snapshot, workspace, original)
  return <PrintableDocument invoice={{ ...invoice, template: template ?? invoice.template }} />
}

export function PrintableDocument({ invoice }: { invoice: ReturnType<typeof invoicePrintData> }) {
  return <article className={`print-document print-template-${invoice.template}`} aria-label={invoice.title}>
    <header className="print-heading">
      <div>{invoice.logo && <img className="print-logo" src={invoice.logo} alt="" />}
        <h1>{invoice.displayName || invoice.supplierName}</h1>
        {invoice.displayName && <p>{invoice.supplierName}</p>}{invoice.supplierAddress && <p className="print-address">{invoice.supplierAddress}</p>}
        {invoice.gstin && <p>GSTIN {invoice.gstin}</p>}</div>
      <div><h2>{invoice.title}</h2><strong>{invoice.quotation ? "Quotation" : invoice.credit ? "Credit note" : "Invoice"} no. {invoice.reference}</strong><p>Issued {invoice.date}</p>
        {invoice.dueDate && <p>{invoice.quotation ? "Valid until" : "Payment due"} {invoice.dueDate}</p>}{invoice.status && <p><strong>{invoice.status}</strong></p>}</div>
    </header>
    <section className="print-parties">
      <div><h3>{invoice.quotation ? "Prepared for" : invoice.credit ? "Credit to" : "Bill to"}</h3><strong>{invoice.customerName}</strong>
        {invoice.customerAddress && <p className="print-address">{invoice.customerAddress}</p>}
        {invoice.customerGstin && <p>GSTIN {invoice.customerGstin}</p>}
        {invoice.customerPhone && <p>{invoice.customerPhone}</p>}
      </div>
      <div>
        {invoice.placeOfSupply && <><h3>Place of supply</h3><p>{invoice.placeOfSupply}</p></>}
        {invoice.credit && invoice.originalReference && <><h3>Original invoice</h3>
          <p>{invoice.originalReference}{invoice.originalDate ? ` · ${invoice.originalDate}` : ""}</p></>}
      </div>
    </section>
    {invoice.credit && invoice.reason && <div className="print-reason"><h3>Reason for credit</h3><p>{invoice.reason}</p></div>}
    {invoice.cancellationDate && <div className="print-reason"><h3>Cancelled effective {invoice.cancellationDate}</h3>
      <p>{invoice.cancellationReason}</p></div>}
    <table className="print-lines">
      <thead><tr>{invoice.labels.map((label, index) => <th key={label} className={index > 1 ? "print-number" : undefined}>{label.replace("INR", "₹")}</th>)}</tr></thead>
      <tbody>{invoice.items.map((item, index) => <tr key={index}>
        <td>{item.name}{item.discount && <small>Discount ₹{item.discount}</small>}</td>
        <td>{item.hsnSac || "—"}</td><td className="print-number">{item.quantity || "—"}</td>
        {!invoice.credit && <td className="print-number">{item.price}</td>}
        <td className="print-number">{item.net}</td><td className="print-number">{item.taxable}</td><td className="print-number">{item.gst}{item.rate && <small>{item.rate}</small>}</td>
      </tr>)}</tbody>
    </table>
    <section className="print-totals">
      <div><h3>Amount in words</h3><p>{invoice.amountInWords}</p>
        {invoice.bank && <div className="print-bank"><h3>Bank details</h3><p>{invoice.bank.bankName} · {invoice.bank.accountName}</p>
          <p>Account {invoice.bank.accountNumber} · IFSC {invoice.bank.ifsc}</p></div>}</div>
      <dl>{invoice.totals.map(([key, value], index) => <div key={key}>
        <dt>{key}</dt><dd>{index === invoice.totals.length - 1 ? "₹" : ""}{value}</dd>
      </div>)}</dl>
    </section>
    {invoice.terms && <section className="print-terms"><h3>Terms and conditions</h3><p className="print-address">{invoice.terms}</p></section>}
  </article>
}

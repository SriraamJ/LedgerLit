import { useState, type FormEvent } from "react"
import { Button, Field, Notice } from "./components"
import { call, decimalUnits, errorText } from "./data"
import { gstStates } from "./gst-states"

const headers = {
  products: ["Item name", "Sale price", "GST rate", "HSN", "UQC", "Barcode", "Opening quantity", "Opening unit cost"],
  customers: ["Customer name", "Phone number", "State code", "GSTIN", "Billing address"],
}

export function MasterImport({ kind, day, onDone }: {
  kind: keyof typeof headers; day: string; onDone: (message: string) => void
}) {
  const [file, setFile] = useState<File>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const columns = headers[kind]

  async function template() {
    try {
      const xlsx = await import("xlsx")
      const book = xlsx.utils.book_new()
      const sheet = xlsx.utils.aoa_to_sheet([columns])
      sheet["!cols"] = columns.map(header => ({ wch: Math.max(header.length + 2, 20) }))
      xlsx.utils.book_append_sheet(book, sheet, kind === "products" ? "Products" : "Customers")
      xlsx.writeFile(book, `ledgerlit-${kind}-template.xlsx`)
    } catch (reason) { setError(errorText(reason)) }
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!file || busy) return
    setBusy(true)
    setError("")
    try {
      if (file.size > 2_000_000) throw new Error("Choose an Excel file under 2 MB.")
      const xlsx = await import("xlsx")
      const book = xlsx.read(await file.arrayBuffer(), { sheetRows: 1002 })
      const sheet = book.Sheets[book.SheetNames[0]]
      if (!sheet) throw new Error("The workbook is empty.")
      const rows = xlsx.utils.sheet_to_json<string[]>(sheet, { header: 1, defval: "", raw: false, blankrows: true })
      const text = (value: string | undefined) => String(value ?? "").trim()
      if (rows[0]?.length !== columns.length || columns.some((name, index) => text(rows[0][index]) !== name)) {
        throw new Error("Use the template and keep the column names in their original order.")
      }
      if (rows.length > 1001) throw new Error("Use at most 1,000 data rows per import.")
      if (rows.length === 1002 && sheet["!fullref"]) throw new Error("Use at most 1,000 data rows per import.")
      const data = rows.slice(1)
      while (data.length && !data.at(-1)?.some(cell => text(cell))) data.pop()
      const input = data.map((cells, index) => {
        try {
          const values = columns.map((_, column) => text(cells[column]))
          if (!values[0]) throw new Error("Enter a name.")
          if (kind === "customers") {
            const [name, phone, state, gstin, billingAddress] = values
            const stateCode = state.padStart(2, "0")
            if (!gstStates[stateCode]) throw new Error("Enter a valid GST state code.")
            return { name, phone, stateCode, gstin: gstin || null, billingAddress }
          }
          const [name, price, rate, hsn, uqc, barcode, opening, cost] = values
          return { hsn: hsn || null, uqc: uqc || null, input: {
            name, barcode: barcode || null, salePricePaise: decimalUnits(price, 2, "sale price"),
            gstBps: decimalUnits(rate, 2, "GST rate"), openingDate: day,
            openingMilli: decimalUnits(opening || "0", 3, "opening quantity"),
            openingUnitCostPaise: decimalUnits(cost || "0", 2, "opening unit cost"),
          } }
        } catch (reason) { throw new Error(`Excel row ${index + 2}: ${errorText(reason)}`) }
      })
      if (!input.length) throw new Error("Enter at least one row.")
      const count = await call<number>(`import_${kind}`, { rows: input })
      onDone(`Imported ${count} ${kind}.`)
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  return <form className="drawer-form" onSubmit={event => void submit(event)}>
    <div className="drawer-body">
      {error && <Notice danger>{error}</Notice>}
      <Button disabled={busy} onClick={() => void template()}>Download Excel template</Button>
      <p className="subtle">Keep the column headers. Format codes, phone numbers, and barcodes as text to preserve leading zeroes.</p>
      {kind === "products" && <p className="subtle">Enter GST as a number such as 18. Opening stock is dated {day}. Leave both HSN and UQC blank if the item is unclassified.</p>}
      <Field label="Completed Excel file"><input type="file" accept=".xlsx" required disabled={busy}
        onChange={event => { setFile(event.target.files?.[0]); setError("") }} /></Field>
    </div>
    <div className="drawer-actions"><Button type="submit" variant="primary" disabled={!file || busy}>{busy ? "Importing…" : "Import rows"}</Button></div>
  </form>
}

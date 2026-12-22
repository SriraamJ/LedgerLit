# LedgerLit

LedgerLit is an offline Windows billing and inventory application. Its React workspace opens with sample data. Switch to a local company for sales and purchase entry, stock items and parties, payments, accounting reports, audit history, and the GSTR-1 checklist. GSTR-1 upload generation is pending the verified GSTN reference files.

```powershell
npm ci
npm run typecheck
npm test
cargo test --manifest-path src-tauri/Cargo.toml --no-default-features
```

The JavaScript migration tests use Node's built-in SQLite driver on Node 22.13 or later. To open LedgerLit from the workspace root, use the Rust MSVC toolchain, Visual Studio C++ Build Tools, and WebView2.

Run `scripts/build-signed-windows.ps1` from the workspace root on the Windows release account to create the current-user NSIS installer and updater signature in `src-tauri/target/release/bundle/nsis`. It loads the private signing key and Windows-protected password from the account’s local `LedgerLitReleaseSigning` folder. Keep a recoverable, protected copy of the key and password. Set the version in `src-tauri/Cargo.toml` before building. The installer, **Settings → About LedgerLit** and the auditor pack all use that version.

The app checks `https://updates.shihaabtech.in/latest.json` when a user selects **Check for updates**. Upload each version’s installer first and verify the HTTPS download. Then publish the manifest with the version, release notes, installer URL and the contents of the generated `.sig` file for `windows-x86_64`. Keep past installers at their original URLs. See [pilot release notes](RELEASE-NOTES.md).

## Recover a Windows update backup

The Windows installer saves a verified copy of the complete database in `%LOCALAPPDATA%\in.ledgerlit.desktop\update-backups` before updating an existing installation. Each `.sqlite3` file includes all local companies and is intended for offline recovery by the Windows user who runs LedgerLit. **Settings → Backup and restore** continues to use the company backup format.

1. Close LedgerLit. Open `%LOCALAPPDATA%\in.ledgerlit.desktop` in File Explorer.
2. Move the current `ledgerlit.sqlite3` and any accompanying `ledgerlit.sqlite3-wal`, `ledgerlit.sqlite3-shm`, or `ledgerlit.sqlite3-journal` files to a separate safe folder so you can recover changes made after the backup.
3. Copy the desired update backup into `%LOCALAPPDATA%\in.ledgerlit.desktop` and rename the copy to `ledgerlit.sqlite3`. Keep the original in `update-backups`.
4. Open LedgerLit and sign in with the credentials from the time of the backup. Check a known bill or balance before resuming work.

```powershell
npm ci
npm run desktop
```

The **Sample data** menu opens the switcher for local sign-in and first-company setup. Sample invoices, bills, and receipts are kept in memory for the current preview session. In a browser, `npm run dev` serves the sample workspace at `http://127.0.0.1:1420/`. Local company setup and desktop commands run in the Windows app.

The shell stores `ledgerlit.sqlite3` in the app's local data directory. The first company can be set up without signing in. An existing owner can create another company or grant auditor access to the active company. Auditors can read the active company's filing periods and audit events. The unlock command requires a reason and saves it with the period change. Marking a period filed requires a recorded validated export, which the GSTR-1 exporter will provide.

## Backup and restore

Open **Settings → Backup and restore** as the company owner to download a local backup. To restore, choose the backup, review the company and creation date, and confirm replacement. LedgerLit checks the SHA-256 checksum, database structure, integrity, and company identity. It saves the existing books in the app's `recovery` folder before replacing them and signs out after restore. A fresh installation can restore from the sample workspace's Settings before creating any companies. Sign in with an account from the restored books.

This workflow supports a single-company installation and files up to 64 MiB. Multi-company backups require an authorization workflow that covers every company's records. Backup files contain the database, including account password hashes. The owner can enable daily or weekly copies under **Settings → Backup and restore → Scheduled backups**. LedgerLit checks the schedule once a minute while the app is open and writes a verified copy to the displayed local folder when due. Scheduled copies accumulate until the owner removes them.

## Sales posting

The desktop commands `create_customer`, `create_product`, and `create_invoice_series` return IDs for `post_sale`. Create the product with its opening date, stock in thousandths of a unit, and unit cost in paise. Create the series using a date in the intended open financial year. A sale supplies the customer and series IDs, a document date, place of supply, local tax type, and lines with product IDs, quantities, and discounts. The backend loads prices and rates from the product records.

Generate a request UUID once for each sale. Reuse that UUID and the original input when retrying after an interruption. A successful retry returns the existing invoice. A failed posting rolls back the invoice, stock, journal, audit event, and number allocation. Use `get_sales_invoice` with the returned invoice ID to read the stored snapshot.

Domestic credit sales use FIFO stock. In **New invoice**, choose B2B or B2C, select a saved customer or enter a new customer on the bill, and enter the customer phone. Search saved customers by name or GSTIN. The GSTIN prefix fills the customer state for direct B2B entry. Confirm the named place of supply. LedgerLit uses it and the supplier state to select the tax split. Search invoice items by name or HSN and use Tab to move through the form in order.

### Cancel an invoice

As the company owner, open a posted invoice in **Sales → Cancel invoice**. Enter an effective date on or after the invoice date in its open filing month. The reason is optional. Choose **Review cancellation** to see the invoice amount reversed and the stock value restored. **Confirm cancellation** posts the reversing journal and restores the original FIFO cost at the issuing stock location. The audit log records the reason, actor, device, and time. The Sales register and PDFs mark the invoice as cancelled and keep its original number. Choose **Edit as replacement** on the cancelled invoice to prefill a new invoice.

Direct cancellation requires an invoice without a posted credit note or an allocated receipt. Use the existing credit-note workflow for adjustments to invoices in filed or locked periods. When later stock activity prevents a backdated reversal, choose a later effective date in the same open month or use a credit note. A cancellation in an open month invalidates any recorded, unfiled GSTR-1 export for that month. The monthly JSON preview counts cancellations in Table 13. IRP cancellation for an issued IRN is handled separately on the registration portal. [GST Portal Table 13 guidance](https://tutorial.gst.gov.in/userguide/returns/Creation_of_Outward_Supplies_Return_in_GSTR-1.htm) · [IRIS IRP cancellation guide](https://einvoice6.gst.gov.in/content/kb/cancelling-e-invoice/)

Open an item in **Inventory** to view the stock ledger or use **Edit item** to update its name, price, GST rate, barcode, HSN and UQC. For quantity changes, choose **Record stock count**, enter the actual quantity, and review the value impact before posting. A blank reason uses the default. Shortages consume existing stock at FIFO cost. Added stock uses the entered unit cost. LedgerLit posts both sides of the accounting adjustment and records the reason in the audit log. Counts can only be dated on or after the latest stock movement and in an open period.

Enter an optional barcode when creating or editing a stock item. Each active barcode belongs to one item per company. In **Sales → New invoice**, focus **Scan or enter barcode** and scan with a keyboard-style scanner that sends Enter. To type a code, press Enter or select **Add by barcode**. A repeat scan adds one unit to the existing line. The sample company has a test barcode, `000000000001`.

### Stock locations and transfers

Existing inventory and new opening stock appear in **Main**. Use **Inventory → Add location** to create another location for the company. Open a stock item to see quantities and stock value by location. Choose **Transfer stock**, select the source and destination, and enter the transfer date, quantity, and reason. Transfers carry the source FIFO cost into the destination, preserve the company's total stock value, and appear in the stock ledger and audit log. Use a date in an open period, on or after the latest movement at either location for that item.

Once you add a location, sales invoices, purchase bills, and stock counts let you select the location. A goods return from a credit note restores stock to the original invoice's location.

## Purchase posting

Use `create_supplier` to save the supplier and `post_purchase` to record the purchase. The purchase requires a request UUID, supplier ID, supplier reference, bill date, place of supply, local tax type, reverse-charge flag, and product lines. Lines enter quantity in thousandths, price and discount in paise, rate in basis points, and ITC status as `eligible`, `ineligible`, or `blocked`. Use `get_purchase_bill` to read the saved snapshot.

The purchase creates one stock lot per line. This version uses the bill date for receipt and accounting and assumes the goods arrive on that date. If a later-dated sale for the product already exists, backdated postings that would require revaluing that sale are rejected. Purchases credit the supplier payable and record potentially eligible GST in pending accounts. Reverse-charge GST is booked as a separate liability, with eligible amounts pending payment. Blocked and ineligible GST on these inventory purchases becomes part of the stock cost. Reverse-charge settlement, credit claims, and separate goods-received dates remain pending.

## Payments and outstanding balances

Use **Mixed · Cash and bank** in **Record payment** to enter both amounts for one outstanding document. LedgerLit posts both parts together, records them in their respective books and links them in the audit log.

### Cancel a purchase bill

Open an eligible bill in **Purchases**, choose **Cancel purchase bill**, review the reversal and confirm it. Direct cancellation covers unpaid, ordinary purchases in their original open month when the original stock remains available and no credit or ITC action has been recorded. The bill stays visible with its cancellation status. Choose **Edit as replacement** to prefill the corrected purchase bill.

### Purchase returns

Open an ordinary purchase bill and select **Record purchase return** to record the credit note issued by the supplier. Enter the return date, reference, reason and quantities. Compare the preview against the supplier's note before posting. The return reduces the original purchase lot, applies the credit up to the unpaid amount on the original bill, and adjusts affected GST pending ITC review. LedgerLit records any excess in supplier credits receivable. Open the purchase bill again and select **Settle credit** to record a cash or bank refund, or apply part or all of the credit to another outstanding bill from the same supplier. The supplier statement and audit log show both types of settlement. Refunds appear in the cash or bank book, and applications reduce the target bill in the Outstanding report. The return requires available stock in the original receiving lot and sufficient unreviewed ITC. [CBIC guidance on returns and supplier credit notes](https://cbic-gst.gov.in/hindi/sectoral-faq.html)

### Reverse-charge GST

Open **GST workspace → Reverse-charge GST** to review tax charged, settled and outstanding by purchase bill. Record a GST cash deposit using the bank or cash account and the challan payment reference. Enter the amount available for reverse-charge principal under each GST head. After the liability is offset in the GST Portal, choose **Record reverse-charge settlement**, enter the cash ledger debit date and reference, and allocate the paid tax across the relevant bills. Partial settlements and one settlement across multiple bills are supported. [GST Portal GSTR-3B payment guide](https://tutorial.gst.gov.in/userguide/returns/Create_and_Submit_GSTR3B.htm)

The deposit appears in the cash or bank book. The settlement reduces the reverse-charge liability and the corresponding GST cash ledger balance. LedgerLit moves the paid share of potentially eligible credit to input tax pending review. Use the report's date to review past balances or export them. Deposit and settlement references are recorded in the audit log.

### Input tax credit register

Open **GST workspace → ITC register** to see potentially eligible credit pending review, eligible but unclaimed credit, recorded claims, amounts awaiting reverse-charge payment, and tax marked blocked or ineligible on the purchase bill. Select a bill and **Confirm eligible amount** to record the portion you assessed and its supporting note. Then use **Record filed claim** to record the amounts included in GSTR-3B, the filing period, and the acknowledgement reference. The register keeps a per-bill history and supports partial reviews and claims by tax head. Compare supporting records, including GSTR-2B where applicable, when assessing eligibility. [GST Portal GSTR-3B ITC guide](https://tutorial.gst.gov.in/userguide/returns/Create_and_Submit_GSTR3B.htm)

LedgerLit caps claims at the reviewed balance for each tax head. A recorded claim transfers the amount from pending input tax to the claimed input tax account. Reverse-charge credit enters review as the tax is settled. The register reports recorded claim history and supports an as-of date and report exports.

Open **GST workspace → GSTR-3B report** to review outward supplies, interstate sales to unregistered customers by place of supply, reverse-charge liabilities and settlements, and recorded ITC claims. Choose a month in the GST workspace. The report uses the filing frequency set for that period and expands the date range for quarterly filers. Select a count in **Sources** to see the records behind that amount. The Excel export includes the summary, source records and any review issues.

Reverse-charge settlements use their posting dates. ITC claims use the filing period entered in the ITC register, with the quarter-end month used for quarterly filing. The separate ITC review shows open balances as of the report date for bills dated through the selected period. Reconcile this working report with the GST Portal and include adjustments made outside LedgerLit. [GST Portal GSTR-3B guide](https://tutorial.gst.gov.in/userguide/returns/Create_and_Submit_GSTR3B.htm)

Use **Filed GSTR-3B record** to retain the acknowledgement, date, reported outward and reverse-charge liability, net ITC and amounts paid from the cash and credit ledgers. The report compares outward and reverse-charge tax to LedgerLit. The filing record is a reconciliation reference and does not create accounting entries.

The owner uses `post_payment` with a request UUID, `customer_receipt` or `supplier_payment`, a party ID, payment date, cash or bank mode, optional reference, and allocations in integer paise. Each payment must be fully allocated to one or more posted documents for that party. Partial settlement of a document is supported. Use the original request UUID and input for retries, and `get_payment` to read the saved payment.

Owners and auditors can use `list_outstanding_documents` and `list_outstanding_parties` with a reporting date. The date filter applies to documents, payments, and applied advances. This version uses one cash account and one bank account per company. The desktop payment form records a payment against one posted document.

Open **Payments → Customer advances** to record cash or bank received before invoicing. Use **Apply to an invoice** to apply part or all of an advance to an outstanding invoice for the same customer. The customer statement shows both entries and the unused advance as of the statement end date. The cash or bank book shows the original receipt. LedgerLit treats the receipt as an on-account balance and handles it separately from GST filing.

Open a customer or supplier from **Parties** to run a statement for an inclusive date range and download a CSV that opens in Excel. The opening balance includes earlier postings, and the running balance follows the party journal, including customer refund balances. The **Outstanding report** groups unpaid customer invoices or supplier bills into 0–30, 31–60, 61–90, and 91+ days from the document date to the selected date. The Excel export includes each document’s bucket, totals across all results, and an **Aging by party** worksheet.

## Sales credit notes

Use `create_credit_note_series` to set up a separate credit note series. Use `post_sales_credit_note` with a request UUID, original invoice ID, credit note series, note date, reason, tax treatment, and the original line positions. A `goods_return` takes a quantity in thousandths and receives the returned goods as new lots at their original assigned FIFO cost. A `price_correction` takes a net credit in paise and posts an accounting adjustment only.

Open a posted sales invoice as the company owner and select **Create credit note**. Choose a series for the credit note date or add one, select the invoice lines, and review the exact GST and customer balance effects before posting. The review runs the posting checks in a rolled-back transaction. Posting checks that the reviewed result still matches the books.

The original invoice stays intact, including when its period is locked. The note posts in its own open period. Credits reduce invoice balances through the note date. Credit beyond the unpaid invoice balance creates a customer refund payable. Posted credit notes are visible in the sales register.

Open a credit note with a refund balance in **Sales** and choose **Record refund**. The owner can record a full or partial cash or bank refund, with a reason and an optional payment reference. The date must be on or after the credit note date and in an open period. Each refund reduces the balance owed on that note and appears in the customer statement, the selected cash or bank book, and the audit log.

Open a posted invoice or credit note and select **Print / Save PDF** for the A4 layout. The bill shows its number, issue date, place of supply, HSN and separate net and taxable amounts. **Settings → Invoice design** lets the owner set a company display name, logo and bank details. The current design applies when printing or exporting, including copies of older invoices. For an invoice with a customer phone, **Download PDF & open WhatsApp** prepares the file and opens the chat. Attach the PDF and send it in WhatsApp. IRP-issued QR codes and thermal layouts remain pending.

Select `commercial` for a credit that leaves GST unchanged. Select `gst` only for a reviewed adjustment and provide its eligibility reference and the relevant annual-return filing date if known. The app checks the note date against the statutory financial year and cutoff, and uses the original line tax amounts. Confirm any earlier applicable limit and recipient conditions before filing. [CGST Act, section 34](https://www.indiacode.nic.in/bitstream/123456789/15689/5/A2017-12.pdf) · [Earlier CGST Act text](https://cbic-gst.gov.in/pdf/CGST-Act-Updated-31082021.pdf) · [Commencement notification](https://cbic-gst.gov.in/pdf/central-tax/NN-18-2022-eng.pdf)

Where the returned goods lack batch identification, the workflow assigns returns to the original FIFO issues in order. Older invoices with repeated product lines may lack enough issue detail to verify the stock cost. Their price-only corrections remain available, and their stock returns need verified source allocations.

## Accounting reports

Owners and auditors can run these read-only desktop commands for the signed-in company, including for locked historical periods.

- `trial_balance` takes inclusive start and end dates. It shows opening balances, period debits and credits, closing balances, and whether the columns balance.
- `money_book` takes `cash` or `bank`, inclusive dates, a limit, and an offset. Totals cover the full period, and running balances include entries on earlier pages.
- `profit_and_loss` takes inclusive dates and shows revenue, FIFO cost of goods sold, gross profit, expenses, and net profit for that period.
- `balance_sheet` takes an as-of date and shows assets, liabilities, equity, accumulated earnings, and the difference between both sides.

The balance sheet includes cumulative journal earnings in equity. Pending GST balances remain labeled separately, and cash or bank debit and credit balances are shown with their signs.

### Financial year close

Open **Accounting → Year-end close**, select the financial year, and choose **Review year-end**. LedgerLit shows the balances before closing, the proposed entry, and the next year's opening balances. The owner can confirm after the last day of the year has ended. The close records a reason, posts the revenue and expense balances to retained earnings, and locks postings dated in that year. Closed years remain available in reports and in the year-end review. [OpenStax guidance on closing entries](https://openstax.org/books/principles-financial-accounting/pages/5-1-describe-and-prepare-closing-entries-for-a-business)

LedgerLit opens the next financial year and carries permanent account balances through the existing ledger and subledgers. Open customer and supplier documents, payments and FIFO stock remain available in the new year. Create the new year's invoice series under **Settings → Invoice series** before posting sales. Historical profit and loss and GST preflight use the underlying activity, with the closing journal shown in the trial balance.

### Party opening balances

To bring forward an amount owed by a customer or payable to a supplier, open their statement in **Parties → Record opening balance**. Enter the conversion date, outstanding amount and previous books reference. Use the normal receipt or supplier payment screen to settle it. Opening balances appear in outstanding and accounting reports and are excluded from GST transaction reports.

### Export reports

Select **Excel**, **JSON**, or **PDF** next to a report. **PDF** opens the print dialog, where you can choose **Save as PDF**. Exports are available for the sales, purchase and payment registers, Accounting reports, inventory summary, item stock ledgers, party statements, outstanding balances, and the GST workspace's books reconciliation and HSN/SAC summary preview. Owners and auditors can export the signed-in company's reports.

Exports use the selected dates and filters and include matching rows beyond the on-screen page. Excel files contain a report sheet and a summary sheet with company details and report totals where applicable. JSON uses integer paise, quantity thousandths, and basis points. The GSTR-1 upload preview has its own download button.

### Monthly auditor ZIP

Sign in as the company owner or auditor. Choose the reporting month in **GST workspace**, then select **Auditor pack → Download ZIP**. LedgerLit reads the selected company and month from one database snapshot. The ZIP contains Excel registers and accounting reports, the supplier credit note register, the books reconciliation and HSN/SAC summary, GSTR-1 preflight issues, one A4 PDF per sales invoice and credit note, and the audit events recorded during the month in India time. It includes the GSTR-3B working report where applicable and any recorded GSTR-1 or GSTR-3B acknowledgements for the filing period. For quarterly filers, those return reports identify the whole quarter while the registers, PDFs and audit log cover the selected month.

To include the GSTR-2B reconciliation, choose the reporting month’s Excel, JSON or Portal ZIP in the Auditor pack form before downloading. If the file lacks the recipient GSTIN or reporting period, confirm those details in the form. LedgerLit includes the reconciliation workbook and keeps the original statement out of the ZIP.

When preflight can produce a GSTR-1 preview, the ZIP includes it as `gst/gstr1-preview.json` for review. The manifest records whether that file was available. `manifest.json` also lists the GSTIN, reporting dates, generation time, app version, and SHA-256 checksum and byte count of each file in the pack. Checksum coverage excludes the manifest itself. Generating a pack is a read-only operation.

See [Architecture](ARCHITECTURE.md) for the desktop application boundaries, historical reporting decisions, and calculator assumptions for CA review.

## Portal exports

### Monthly and quarterly GSTR-1

In **GST workspace**, an owner selects **Monthly** or **Quarterly (QRMP)** to match the business's GST Portal profile. Saving the setting applies it from the start of the selected quarter through the next recorded change. Each company has its own setting and starts with monthly filing. Quarterly preflight includes all three months and uses the quarter-ending month in the JSON filing-period field. The monthly Auditor Pack still uses the selected month's books. For quarterly businesses, get the return preview from the GST workspace. [GST Portal filing frequency guide](https://tutorial.gst.gov.in/userguide/returns/manual_change_profile.htm) · [Returns Offline Tool guide](https://tutorial.gst.gov.in/downloads/invoiceuploadofflineutility.pdf#page=8)

After running quarterly preflight, select **Reconcile filed IFF** and import the filed Portal JSON or ZIP for each of the first two months. Mark a month as **No IFF filed** after confirming its status in the Portal. The reconciliation compares ordinary B2B invoices and registered credit notes by document, recipient, date, place of supply, value and GST amounts per rate. It lists duplicates, mismatches, and documents found on only one side. IFF amendments and unsupported note types appear for manual review. Export the report to keep a copy. Use the results to review the full-quarter JSON before upload. [GST Portal IFF FAQs](https://tutorial.gst.gov.in/userguide/returns/FAQs_IFF.htm)

Once GSTR-1 is filed in the portal, the owner can save the acknowledgement and filing date in **Filed GSTR-1 record**. This locks the month or all three months of the quarter against postings. **Reopen period** requires a reason and keeps the original filing record. The owner can lock the period again.

### Amend a previously reported sale

Select the correction month in **GST workspace**, run preflight, and choose **Prepare amendments**. Import the original monthly GSTR-1 JSON for this GSTIN and verify that it reflects the filed figures. Choose the invoice, GST credit note, or small B2C group to correct. For amount changes, enter the signed Table 12 adjustments by HSN, unit and rate. The app checks that the taxable value and each tax component match the difference by rate. A credit note’s signed effect is reversed in Table 12.

The amendment preview adds Tables 9A, 9C and 10 to the selected month’s export. **Save review record** downloads the original and revised figures and adjustments independently of the preview. Keep that file for your records. This workflow supports ordinary domestic transactions and requires a filed JSON as the starting point. Verify the correction in the GST Portal before filing. [GST Portal GSTR-1 guide](https://tutorial.gst.gov.in/userguide/returns/Creation_of_Outward_Supplies_Return_in_GSTR-1.htm) · [GSTN Table 12 advisory](https://tutorial.gst.gov.in/downloads/news/updated_advisory_hsn_table12_25042025.pdf)

For regular taxpayers, select **GST treatment** on each line in **New invoice**. Nil-rated, exempt and non-GST lines post with zero GST and flow into GSTR-1 Table 8. The preview totals them by place of supply and buyer registration and includes them at 0% in Table 12. LedgerLit issues a bill of supply for a sale made up entirely of these lines. For a registered buyer, enter taxable and non-taxable lines on separate documents. Historical 0% lines without a recorded treatment are flagged during preflight. [GST Portal GSTR-1 guide](https://tutorial.gst.gov.in/userguide/returns/Creation_of_Outward_Supplies_Return_in_GSTR-1.htm) · [CBIC invoice and bill of supply rules](https://cbic-gst.gov.in/pdf/amended-01012022-CGST-Rules-2017-Part-A.pdf#page=58)

A monthly `gstr1_preflight` command is available to owners and auditors. Pass the first day of the selected month and, where applicable, the preceding financial year's aggregate turnover in integer paise. The result includes document and line issues, a signed books-to-journal comparison, and an HSN/SAC preview for verified goods lines. The preview groups quantities in thousandths by code, unit, and GST rate. B2B and B2C previews are separate from May 2025. Commercial credit notes remain in the books reconciliation. [GSTN Table 12 advisory](https://tutorial.gst.gov.in/downloads/news/updated_advisory_hsn_table12_25042025.pdf)

Set a goods product's codes with `set_product_filing_codes` before invoicing. For an existing invoice in an open period, use `record_invoice_line_filing_codes` with the line position and a reason. This records an audited classification without editing the posted snapshot. Missing business GSTINs and invalid entered GSTINs are flagged. Customer GSTIN requirements use the posted registration information, and consumer invoices can have no GSTIN.

The checklist currently covers the monthly domestic sales and credit-note data supported by LedgerLit. Earlier Table 12 rule profiles before May 2021, effective-period HSN/UQC tables, zero-rate supply classifications, and the filing adapter need further verification. The turnover checks are internal data checks. The portal's validation and filing eligibility still depend on the applicable period and GSTN utility.

The September 2026 preview uses `doc_issue.doc_det` for Table 13. Both the GST Portal download opened with Returns Offline Tool v3.2.4 and the auditor-confirmed Vyapar upload use that path. The supplied **GSTR1 – Save GSTR1 data** request schema defines `doc_issue.doc_det_new`. A file generated by the current Offline Tool for upload, or a successful Portal processing result for a LedgerLit export, would provide a direct check of the upload format. [September 2026 references](src-tauri/reference/gst/README.md#gstr-1-compatibility-example) · [Returns Offline Tool guide](https://tutorial.gst.gov.in/downloads/invoiceuploadofflineutility.pdf#page=88)

Select a month in the desktop GST workspace, enter aggregate turnover for the preceding financial year, and run preflight. The JSON preview uses the selected month and includes supported B2B and B2C transactions, GST credit notes, and Tables 12 and 13. It uses a combined Table 12 from May 2021 through April 2025 and separate B2B and B2C summaries from May 2025. July 2017 through April 2021 remain available for historical reconciliation. The preview leaves the filing period and export status untouched. Check newly supported periods against the GST Portal before filing. [GST Portal GSTR-1 guide](https://tutorial.gst.gov.in/userguide/returns/Creation_of_Outward_Supplies_Return_in_GSTR-1.htm) · [GSTN Table 12 and 13 advisory](https://tutorial.gst.gov.in/downloads/news/updated_advisory_hsn_table12_25042025.pdf)

Large interstate sales to unregistered buyers go to Table 5 (`b2cl`), grouped by place of supply and itemised by GST rate. The invoice value must exceed ₹2.5 lakh through July 2024 or ₹1 lakh from August 2024. The preview classifies credits using the original invoice date and value. GST credit notes appear in their note month. Credits to registered buyers go to `cdnr`, large interstate consumer credits go to `cdnur`, and small consumer credits reduce `b2cs`. Table 12 uses the same taxable amounts and GST, with credit notes deducted at the original rate and HSN/UQC. Table 13 lists GST credit note ranges. Commercial credit notes remain in the books reconciliation. HSN descriptions are empty pending a verified mapping. [GST Portal GSTR-1 guide](https://tutorial.gst.gov.in/userguide/returns/Creation_of_Outward_Supplies_Return_in_GSTR-1.htm)

To compare two exports for the same GSTIN and filing period, run this locally with Node.js 22 or newer.

```powershell
npm run compare:gstr1-preview -- "path/to/accepted-vyapar.json" "path/to/ledgerlit-gstr1-preview-2026-09.json"
```

The comparison reports differences by invoice or credit note and GST rate, B2C place of supply and rate, HSN/UQC and buyer group, and Table 13 document ranges. It parses the original decimal numbers for exact paise and thousandth-unit comparisons. When the Portal download omits a tax component, the comparison reads it as zero. Filing metadata and checksums are excluded. Payload versions and HSN descriptions appear in the report notes. Portal upload acceptance requires its own check.

Check a downloaded pair locally before mapping any portal fields.

```powershell
npm ci
npm run verify:gstr1-reference -- "path/to/official-schema.json" "path/to/offline-tool-sample.json"
```

The verifier uses the schema's declared dialect, validates the sample offline, and reports JSON pointers for errors and SHA-256 fingerprints for both files. For schemas without a dialect declaration, supply the documented draft as a third argument, such as `draft-07`. A successful check confirms structural compatibility. Confirm the GSTN origin and period separately. The verifier accepts UTF-8 JSON files up to 5 MiB each and does not generate a return file.

The supplied HSN/SAC workbook and NIC goods UQC codes provide local membership checks. The GSTR-1-specific UQC and historical code coverage remain to be checked. [Reference data](src-tauri/reference/gst/README.md)

### GSTR-2B purchase reconciliation

Select the statement month, open **GST workspace → Reconcile GSTR-2B**, and select an Excel workbook (`.xlsx`), JSON file, or Portal ZIP with one JSON file. For an Excel workbook without readable period or recipient metadata, confirm the active GSTIN and month before matching. The importer accepts files up to 20 MB.

The matcher uses the supplier GSTIN, invoice number and invoice date to identify original B2B invoices. Invoice number comparison ignores case and whitespace and keeps punctuation. The default tolerance is ₹0.00 and can be changed for the taxable value, each GST component and total GST. An older bill can match an invoice in the selected statement. The **Only in books** category covers registered supplier bills dated in the selected month. Duplicate invoice identities and conflicting reverse-charge flags go to **Needs review**.

The reconciliation report includes amounts and differences on both sides, the statement's reported ITC status, and category totals. Download it as Excel or choose JSON in the report controls. Runs are read-only. Original supplier credit notes match LedgerLit purchase credits by GSTIN, note number, document type and date. Invoice and note amendments show their corresponding original books entry under **Needs review** when one is found. Supplier debit notes are visible on the portal side. Imports, reversal sheets and rejected sheets remain separate. The original invoice parsers were checked against an October 2026 Portal download pair. Use synthetic fixtures to verify the note and amendment layouts until populated Portal samples are available. [GST Portal GSTR-2B manual](https://tutorial.gst.gov.in/userguide/returns/Manual_gstr2b.htm) · [Vayana GSTR-2B response examples](https://docs.enriched-api.vayana.com/routes/basic/gstn/apis/returns/Gstr-Download-Lite-Api/gstr-2b/)

### E-invoice JSON draft

Open a posted domestic B2B goods invoice in **Sales**, then choose **Prepare JSON**. Review the buyer legal name, address lines, cities and PIN codes. Owners can record missing or corrected line filing codes with a reason. **Review JSON** checks the posted invoice number, GSTINs, HSN/UQC, tax split, and totals before **Download JSON draft** becomes available.

The draft is a single-record array using the published INV-01 v1.1 fields and IRIS's public Generate IRN example. The signed-in **Generate → Bulk Operations** page provides the IRIS upload sample. Verification against that sample and an IRIS processing result remains pending. The IRP issues the IRN and signed QR code after processing. [Notified fields](https://einvoice6.gst.gov.in/content/notified-e-invoice-schema/) · [IRIS Generate IRN example](https://developer.irisirp.com/irp.yaml) · [Bulk Operations guide](https://einvoice6.gst.gov.in/content/kb/bulk-generation-cancellation/)

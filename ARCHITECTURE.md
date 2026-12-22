# LedgerLit architecture

LedgerLit is a Windows-first, offline Tauri 2 application with a React and TypeScript interface. Each company has its own taxpayer history, financial years, series, permissions, and filing periods. Records stay on the device. UUIDs, UTC timestamps, device identifiers, row versions, and soft-delete markers give records stable identities for a later sync service.

## Application boundaries

| Boundary | Responsibility |
| --- | --- |
| React and Zod | Enter and validate company details, masters, trade documents and imports. Show tax previews, reports, and export issues. |
| Standalone TypeScript tax package | Calculate and validate invoice arithmetic from the selected place of supply, tax treatment and integer rates. |
| Tauri commands and SQLite | Authorize company operations and commit documents, stock movements, journal entries, and audit events. |
| Reporting and reconciliation | Read posted document snapshots, stock movements, and journal lines. Match imported GSTR-2B records to purchase documents and show discrepancies. |
| Filing and export | Select a verified schema and rules by filing period. Map posted records, reconcile totals, validate payloads, and write manually uploaded files or auditor packs. |

Use Rust-side `rusqlite` commands to keep SQL and write permissions behind the desktop command boundary. A posting transaction can check the session role and period, allocate the next invoice number, and commit stock, accounting and audit changes together. A failed transaction rolls back the number allocation. The webview receives command results instead of a general SQL interface.

The desktop shell opens one local SQLite connection with foreign keys enabled and applies schema migrations in an immediate transaction. It keeps one signed-in company account in memory. Commands check the current account against SQLite and scope reads to its company. Owner passwords and auditor credentials are stored as salted Argon2id hashes. Sign-in attempts are throttled in memory. This role model governs access through the app. Operating-system file permissions govern access to the SQLite file.

## Posting and reporting

React collects a draft and displays the tax package's preview. The posting command must independently validate the input and computed amounts before saving. Persist the chosen place of supply, applicable rates, calculated amounts, taxpayer status and source IDs with the posted document. Filing exports and reports read those snapshots so changes to a product, party, or rate do not rewrite prior results.

The domestic sales command takes an immediate SQLite transaction before checking the financial year, filing lock, and remaining stock. It calculates tax in Rust from stored product rates using the same half-up rounding as the TypeScript preview, and records receivables, sales, output tax, inventory, and cost of goods sold. The first stock setup posts inventory against opening equity. Sales issue available lots by receipt date and then receipt sequence. Each issue allocates a proportional share of the lot's remaining book value, rounded half up, and takes the full residual value when the lot is exhausted. The series advances only when the entire posting commits. The request UUID identifies retries across sessions, and the saved request prevents reuse with changed inputs.

Purchases add stock lots and post the supplier payable and tax accounting in one transaction with the bill and audit entry. Recoverable GST is recorded as pending credit and excluded from inventory cost. The purchase records a separate reverse-charge liability and keeps potentially eligible reverse-charge GST pending payment. Non-recoverable tax on inventory is included in lot value. The first FIFO migration carries forward legacy stock quantities and book values without changing prior journal entries.

Payment posting checks company, party, document date, outstanding value, and the payment period before writing. The payment, allocations, balanced cash or bank journal, and audit event commit together. The outstanding queries derive the balance from the original document and its allocations through a chosen reporting date. This preserves earlier balances after later installments and avoids maintaining a second balance field.

Sales credit notes use their own series and append dated adjustments against posted invoices. Each note is atomic with its journal, stock movements, and audit event. Goods returns restore inventory and reverse cost of goods sold at the original FIFO issue cost. Price corrections affect the receivable and revenue. A reviewed GST adjustment apportions the original line's tax components across eligible credits without reapplying current rates. A credit against a paid invoice may create a customer refund liability. The receivables report and payment validation account for the note's receivable portion.

The trial balance, profit and loss statement, and balance sheet use the same company-scoped journal aggregation and account classification. The trial balance shows gross movement and net opening and closing debit or credit balances. Profit and loss includes only the selected period's revenue and expenses. The balance sheet groups cumulative earnings under equity until period closing exists. Cash and bank books calculate opening and running balances over the complete journal before applying pagination. Reports use integer paise and allow historical read access independently of filing locks.

Select GSTR-1 eligibility using the company's taxpayer status during the reporting period. Apply the relevant historical rules from July 2017 onward. Keep time-barred and locked periods visible for authorized audit and reconciliation. Enforce historical write permissions in the command layer and record authorized unlocks or current-period adjustments. Table 12 splits B2B and B2C HSN/SAC summaries from May 2025.

The export boundary must reject a filing payload that fails its official JSON Schema. E-invoice JSON targets manual IRP upload. The IRP assigns the IRN and signed QR code. GSTR-2B intake accepts bounded, validated JSON and Excel files and preserves the source period and document identity.

The GSTR-1 preflight reads the selected monthly sales, sales credit notes, and outward journal accounts in a single SQLite snapshot. It compares signed net and GST components by document, identifies out-of-period journal dates and unmatched postings, and keeps commercial credits visible in the books reconciliation. Product classifications are copied at posting, and legacy lines can carry separate append-only classifications in unlocked periods. The HSN/SAC preview uses issued data and those audited classifications. Upload generation remains disabled until the official schema and applicable filing references have been verified.

Reference verification is a separate development command. It validates a local Offline Tool sample against a supplied JSON Schema with Ajv, reports testable field paths, and fingerprints the original files for the filing profile. The command has no network-dependent schema resolution and does not register a filing profile. Period and tool-version provenance require verification against the official downloads.

## Calculator decisions for review

- Amounts are integer paise, quantities are thousandths, and percentage rates are basis points. The calculator uses integer arithmetic with larger intermediate values and rejects amounts outside JavaScript's safe integer range.
- Round the extended line price and each tax component half up to the nearest paise, then sum rounded lines. CGST and SGST or UTGST are rounded separately. Statutory settlement rounding under section 170 is a separate process. Confirm invoice rounding with the CA before release.
- The caller supplies the legally determined place of supply and whether local tax is SGST or UTGST. The calculator does not determine the legal place of supply from addresses or maintain a historical jurisdiction master.
- Rates, cess eligibility, reverse-charge applicability, SEZ eligibility, and permission to pay IGST on zero-rated supplies must come from the caller's effective-period rules. The TypeScript engine handles percentage cess and outward invoice arithmetic. The purchase workflow accepts the operator's reverse-charge and ITC classifications for domestic inventory goods. Review the purchase rounding, reverse-charge payment and credit recognition, quantity-based cess, and note sign conventions before release.
- Tax calculated for recipient reverse charge is visible separately from the supplier's invoice amount due. Supplier amount due equals the net line value plus supplier-charged tax.

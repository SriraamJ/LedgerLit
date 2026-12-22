# LedgerLit 0.2.5

- **Parties** brings together customer purchase history, outstanding invoices, payment terms, credit limits, customer pricing, and follow-ups. Owners can approve exceptions to credit limits with an audit reason.
- **Business analytics** adds sales, purchase, and customer reports, with period comparisons, charts, and Excel exports. Set up branches, employees, and product categories in Settings.
- **Quotations** adds revisions, follow-up reminders, PDF and sharing options, and sales orders with warehouse stock reservations.
- **Inventory** adds warehouse reorder planning, supplier batch numbers, optional expiry dates, expiry-aware picking, warehouse and batch counts, stock valuation, and product-margin reports.

# LedgerLit 0.2.4

- Before replacing LedgerLit, Windows setup saves and verifies a local copy of all existing books. Setup stops if it cannot verify the copy. Open `%LOCALAPPDATA%\in.ledgerlit.desktop\update-backups` in File Explorer to find these copies. See [update backup recovery](README.md#recover-a-windows-update-backup).
- Use **Reverse payment** on a posted receipt or supplier payment. LedgerLit keeps the original, records an opposite cash or bank entry, and reopens the allocated balances as of the reversal date. A mixed payment reverses both parts together.
- **Payment history** on a bill shows applied payments, credits, advances, and reversals with links to their records.
- **Backup status** on Overview shows the latest successful scheduled backup and flags backups that are due or failed.
- Use **Search all dates** in Sales and Purchases to find bills by document number, party, or date range without changing the reporting month.
- Set an optional due date on a sale or purchase and use **Overdue only** in the Outstanding report. The regular aging buckets still use the document date.
- Use **Record payment** on an unpaid bill to preselect the customer or supplier and fill in the current balance. Other bills for that party can be included in the same payment.
- Allocate one customer receipt or supplier payment across several invoices or bills. The payment form shows each document’s remaining balance before posting and supports cash, bank, and mixed payments.
- Save a customer payment receipt PDF from the payment details. The PDF lists the payment method, total received, and the documents covered.
- Download an Excel reorder worksheet from Inventory with stock on hand, the configured minimum, and the shortfall for each low-stock item.
- Set a minimum quantity on stock items. **Inventory → Low stock** shows items at or below their minimum, and the stock export includes the minimum and status.
- Use **Remind** in Parties or the customer Outstanding report to review a WhatsApp payment reminder with open invoices and the total balance. Send it from WhatsApp after review.
- Use **Save draft** on a sales invoice or purchase bill and **Drafts** in the register to continue later. Stock, accounts, and GST reports update when you post the bill.
- New company owners receive a one-time recovery code during setup. Existing owners can generate or replace a code under **Settings → Owner account recovery** using their current password.
- **Forgot owner password?** on the sign-in screen accepts the saved code and a new password. After reset, LedgerLit shows a replacement code and the owner signs in again. The recovery action is recorded in the audit log.

# LedgerLit 0.2.3

- Add another product below any line in a sale or purchase. In Inventory, **Save and add another** keeps the new item form open.
- Start a correction from **Edit** in the Sales or Purchases register. LedgerLit keeps the original in the register and opens a prefilled replacement after you confirm the reversal.
- **Save invoice PDF** saves the file to **Downloads → LedgerLit invoices** and shows its location. **Open WhatsApp chat** opens the customer’s chat for attaching and sending the saved PDF.

# LedgerLit 0.2.2 update test

This release is staged for testing the signed in-app upgrade from LedgerLit 0.2.1. LedgerLit opens maximized and requires company sign-in before displaying the workspace.

- Form fields show validation messages as users leave invalid fields. Clicking outside an invoice or purchase form keeps the draft open.
- Sales invoices accept cash, bank, and split payments. Posted sales and purchases use audited cancellation and replacement for corrections.
- Purchase entry accepts typed supplier names. Parties displays phone numbers and supports editing customer and supplier details.
- Inventory displays stock, units and the latest purchase price, and includes add and subtract stock actions.
- **Inventory → Import products** and **Parties → Import customers** include downloadable Excel templates. Imports save the entire batch together after validation.

1. Make a backup on a Windows machine running 0.2.1 and record the company and a known invoice number.
2. After 0.2.2 is published to the live update feed, open **Settings → About LedgerLit → Check for updates**. Confirm that 0.2.2 is offered. Choose **Later**, then check again and choose **Install update**.
3. Reopen LedgerLit if needed. Confirm that **About LedgerLit** shows 0.2.2, the company and invoice are available, and a fresh update check reports that the app is up to date.

# LedgerLit 0.2.1 pilot

This release adds **Settings → About LedgerLit → Check for updates**. When LedgerLit finds a later release, you can review its notes and choose **Install update** or **Later**.

This Windows pilot includes B2B and B2C invoices, stock item editing and HSN search, mixed cash and bank payments, branded invoice PDFs, and supplier credits and refunds. The monthly auditor ZIP includes GST working reports, saved filing acknowledgements, and an optional GSTR-2B reconciliation.

## Install or update

1. If you already use LedgerLit, download a backup from **Settings → Backup and restore** and close the app.
2. Run the LedgerLit setup file using the same Windows account you normally use for your books.
3. Open LedgerLit from the Start menu and check **Settings → About LedgerLit** for version **0.2.1**. Switch to your company and check a recent invoice, the stock balance and the outstanding report.

This pilot installs for the current Windows user. It may need an internet connection during setup if WebView2 must be installed. LedgerLit stores the books on the computer and supports offline use after installation.

Install 0.2.1 manually if you are upgrading from 0.2.0. After that, use **Check for updates** to check for later versions. Live GST Portal and IRIS upload checks are tracked separately.

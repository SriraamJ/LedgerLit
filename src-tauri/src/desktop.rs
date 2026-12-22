use crate::desktop_updates::{self, PendingUpdate};
use std::sync::{Mutex, MutexGuard};

use crate::storage::auditor_pack::AuditorPackData;
use crate::storage::backup::BackupSchedule;
use crate::storage::bank_reconciliation::{BankReconciliation, StatementInput};
use crate::storage::document_terms::BillKind;
use crate::storage::gstr2b::ReconciliationPurchase;
use chrono::NaiveDate;
use tauri::{
    ipc::{InvokeBody, Request, Response},
    AppHandle, Manager, State,
};
use uuid::Uuid;

use crate::storage::reports::{BalanceSheet, MoneyAccount, MoneyBook, ProfitAndLoss, TrialBalance};
use crate::storage::reports::{PartyKind, PartyStatement};
use crate::storage::sales::advances::{ApplyAdvance, AvailableAdvance, ReceiveAdvance};
use crate::storage::sales::cancellation::{CancelInvoiceInput, InvoiceCancellation};
use crate::storage::sales::corrections::{CorrectionInput, CorrectionResult};
use crate::storage::sales::quotations::{Quotation, QuoteHistory, QuoteInput, QuoteStatus};
use crate::storage::sales::orders::{SalesOrder, SalesOrderInput};
use crate::storage::sales::credit_notes::{CreditNoteInput, PostedCreditNote};
use crate::storage::sales::einvoice::{EInvoiceInput, EInvoiceReview};
use crate::storage::sales::filing::{
    FilingFrequency, FilingRecordInput, GstFilingStatus, Gstr3bReport, PreflightInput,
    PreflightReport, ReturnForm,
};
use crate::storage::sales::invoice_design::InvoiceDesign;
use crate::storage::sales::itc::{ItcBill, ItcEvent, ItcInput};
use crate::storage::sales::locations::{StockLevel, StockTransfer, TransferInput};
use crate::storage::sales::master_data::{PartyDetails, ProductImport};
use crate::storage::sales::opening_balances::OpeningBalanceInput;
use crate::storage::sales::payments::{
    BillPaymentHistoryRow, CustomerPaymentReceipt, MixedPaymentInput, OutstandingDocument,
    OutstandingParty, PaymentDirection, PaymentInput, PaymentReversal, PostedPayment,
    ReversePaymentInput,
};
use crate::storage::sales::purchase_cancellation::{CancelPurchaseInput, PurchaseCancellation};
use crate::storage::sales::product_margins::{
    MarginInput, MarginReceiptCostInput, MarginReceiptFilter, MarginReceiptPage, MarginReport,
};
use crate::storage::sales::purchase_credits::{
    PurchaseCredit, PurchaseCreditInput, SupplierSettlementInput,
};
use crate::storage::sales::purchase_orders::{
    CreatePurchaseOrderDrafts, EditPurchaseOrderDraft, PurchaseOrderDraft, PurchaseOrderDraftSummary,
};
use crate::storage::sales::purchases::{PostedPurchase, PurchaseInput, SupplierInput};
use crate::storage::sales::refunds::RefundInput;
use crate::storage::sales::reorder::{ReorderPlan, ReorderPolicyInput};
use crate::storage::sales::reverse_charge::{CashDeposit, ReverseChargeStatus, Settlement};
use crate::storage::sales::stock::{StockAdjustment, StockCountInput, StockLedgerRow};
use crate::storage::sales::stock_activity::StockActivityReport;
use crate::storage::sales::stock_expiry::ExpiringStock;
use crate::storage::sales::stock_picking::{StockPickInput, SuggestedPicking};
use crate::storage::sales::batch_adjustments::{BatchAdjustmentInput, BatchAdjustmentReview, WarehouseBatches};
use crate::storage::sales::business_labels::{BusinessLabel, LabelKind, ProductCategory};
use crate::storage::sales::customer_billing::{CustomerBilling, CustomerPolicy, CustomerPurchaseLine};
use crate::storage::sales::customer_follow_ups::{CustomerFollowUp, FollowUpHistory, FollowUpInput};
use crate::storage::reports::business_analytics::{AnalyticsInput, BusinessAnalytics};
use crate::storage::sales::stock_valuation::{StockValuation, ValuationInput};
use crate::storage::sales::warehouse_counts::{WarehouseCount, WarehouseCountEdit, WarehouseCountSummary};
use crate::storage::sales::year_end::{FinancialYear, YearEndReview};
use crate::storage::sales::{
    CustomerInput, PostedSale, ProductDetailsInput, ProductInput, SaleInput,
};
use crate::storage::transaction_drafts::{DraftData, DraftKind, DraftSummary, SavedDraft};
use crate::storage::workspace::{RegisterRow, Workspace, WorkspacePeriod};
use crate::storage::{
    Account, AuditEvent, CompanySetup, CompanySummary, Error, FilingPeriod, Store,
};

type Database<'a> = State<'a, Mutex<Store>>;
type CommandResult<T> = Result<T, String>;

#[tauri::command]
fn get_ledgerlit_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[tauri::command(async)]
fn save_invoice_design(state: Database<'_>, input: InvoiceDesign) -> CommandResult<()> {
    database(&state)?
        .save_invoice_design(input)
        .map_err(command_error)
}

#[tauri::command(async)]
fn save_invoice_pdf(
    app: AppHandle,
    state: Database<'_>,
    request: Request<'_>,
) -> CommandResult<String> {
    let id = request
        .headers()
        .get("x-ledgerlit-invoice-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| Uuid::parse_str(value).ok())
        .ok_or("Select an invoice before saving the PDF.")?;
    let invoice = database(&state)?.sales_invoice(id).map_err(command_error)?;
    let number: String = invoice["invoiceNumber"]
        .as_str()
        .unwrap_or("invoice")
        .chars()
        .take(80)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    save_document_pdf(
        &app,
        &request,
        "LedgerLit invoices",
        &format!("invoice-{number}"),
    )
}

#[tauri::command(async)]
fn save_quotation_pdf(app: AppHandle, state: Database<'_>, request: Request<'_>) -> CommandResult<String> {
    let id = request.headers().get("x-ledgerlit-quotation-id")
        .and_then(|value| value.to_str().ok()).and_then(|value| Uuid::parse_str(value).ok())
        .ok_or("Select a quotation before saving the PDF.")?;
    let quote = database(&state)?.quotation(id).map_err(command_error)?;
    let revision = request.headers().get("x-ledgerlit-quotation-revision")
        .and_then(|value| value.to_str().ok()).and_then(|value| value.parse::<i64>().ok());
    if revision != Some(quote.revision) {
        return Err("The quotation changed. Reopen it before downloading.".into());
    }
    let reference = quote.reference.replace('/', "-");
    save_document_pdf(&app,&request,"LedgerLit quotations",&format!("quotation-{reference}-r{}",quote.revision))
}

#[tauri::command(async)]
fn open_quotation_share(state: Database<'_>, id: Uuid, channel: String, email: Option<String>) -> CommandResult<()> {
    let store = database(&state)?;
    store.owner().map_err(command_error)?;
    let quote = store.quotation(id).map_err(command_error)?;
    let message = format!("Hello, please find quotation {} attached. Please reply if you have any questions.",quote.reference);
    let (url, client) = match channel.as_str() {
        "whatsapp" => {
            let phone = store.quotation_share_phone(id).map_err(command_error)?
                .and_then(|phone| normalize_indian_whatsapp_number(&phone))
                .ok_or("Add a valid phone number to the customer in Parties.")?;
            (whatsapp_reminder_url(&phone,&message)?.to_string(),"WhatsApp")
        }
        "email" => {
            let address = email.as_deref().unwrap_or("").trim();
            let (local, domain) = address.split_once('@').ok_or("Enter an email address.")?;
            if address.len() > 254 || local.is_empty() || !domain.contains('.') || domain.starts_with('.') || domain.ends_with('.')
                || !local.bytes().all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
                || !domain.bytes().all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b)) {
                return Err("Enter a valid email address.".into());
            }
            let mut url = tauri::Url::parse(&format!("mailto:{address}")).map_err(|_| "Could not prepare an email draft.")?;
            url.query_pairs_mut().append_pair("subject",&format!("Quotation {}",quote.reference)).append_pair("body",&message);
            let query = url.query().unwrap_or_default().replace('+',"%20");
            url.set_query(Some(&query));
            (url.to_string(),"the email app")
        }
        _ => return Err("Choose email or WhatsApp.".into()),
    };
    drop(store);
    open_document_link(&url,client)
}

fn save_document_pdf(
    app: &AppHandle,
    request: &Request<'_>,
    subfolder: &str,
    filename: &str,
) -> CommandResult<String> {
    use std::io::Write;
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("The PDF was not received.".into());
    };
    if !bytes.starts_with(b"%PDF-") || bytes.len() > 25 * 1024 * 1024 {
        return Err("The PDF is invalid or exceeds 25 MB.".into());
    }
    let folder = app
        .path()
        .download_dir()
        .map_err(|_| "Could not find your Downloads folder.")?
        .join(subfolder);
    std::fs::create_dir_all(&folder)
        .map_err(|_| "Could not create the LedgerLit folder in Downloads.")?;
    let path = folder.join(format!("{filename}-{}.pdf", Uuid::new_v4().simple()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|_| "Could not create the PDF in Downloads.")?;
    if file.write_all(bytes).and_then(|_| file.sync_all()).is_err() {
        drop(file);
        let _ = std::fs::remove_file(&path);
        return Err("Could not save the complete PDF.".into());
    }
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command(async)]
fn open_invoice_whatsapp(state: Database<'_>, id: Uuid) -> CommandResult<()> {
    let store = database(&state)?;
    store.owner().map_err(command_error)?;
    let invoice = store.sales_invoice(id).map_err(command_error)?;
    let phone = invoice["customer"]["phone"]
        .as_str()
        .and_then(|phone| phone.strip_prefix('+'))
        .filter(|phone| {
            phone.len() == 12
                && phone.starts_with("91")
                && phone.bytes().all(|b| b.is_ascii_digit())
        })
        .ok_or("This invoice has no valid customer phone number.")?;
    open_whatsapp_url(&format!("https://wa.me/{phone}"))
}

#[tauri::command(async)]
fn open_customer_payment_reminder(
    state: Database<'_>,
    customer_id: Uuid,
    expected_phone: String,
    message: String,
) -> CommandResult<()> {
    let phone = database(&state)?
        .customer_reminder_phone(customer_id)
        .map_err(command_error)?
        .and_then(|phone| normalize_indian_whatsapp_number(&phone))
        .ok_or("Add a valid phone number to the customer in Parties.")?;
    if phone != expected_phone {
        return Err(
            "The phone number changed. Reopen the reminder to review the recipient.".into(),
        );
    }
    let url = whatsapp_reminder_url(&phone, &message)?;
    open_whatsapp_url(url.as_str())
}

fn normalize_indian_whatsapp_number(phone: &str) -> Option<String> {
    let compact = phone.replace(' ', "");
    let digits = compact.strip_prefix("+91").unwrap_or(&compact);
    (digits.len() == 10 && digits.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| format!("91{digits}"))
}

fn whatsapp_reminder_url(phone: &str, message: &str) -> CommandResult<tauri::Url> {
    if message.trim().is_empty() || message.chars().count() > 1800 {
        return Err("Enter a reminder of up to 1,800 characters.".into());
    }
    let mut url = tauri::Url::parse(&format!("https://wa.me/{phone}"))
        .map_err(|_| "Could not prepare the WhatsApp link.")?;
    url.query_pairs_mut().append_pair("text", message.trim());
    Ok(url)
}

fn open_whatsapp_url(url: &str) -> CommandResult<()> {
    open_document_link(url,"WhatsApp")
}

fn open_document_link(url: &str, client: &str) -> CommandResult<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("rundll32.exe")
            .creation_flags(0x0800_0000)
            .arg("url.dll,FileProtocolHandler")
            .arg(url)
            .spawn()
            .map_err(|_| format!("Could not open {client}."))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = url;
        Err(format!("Opening {client} is available in the Windows app."))
    }
}
struct BackupWorker(Mutex<Option<String>>);

fn scheduled_backup_directory(app: &AppHandle) -> CommandResult<std::path::PathBuf> {
    app.path()
        .app_local_data_dir()
        .map(|directory| directory.join("scheduled-backups"))
        .map_err(|error| error.to_string())
}

#[tauri::command(async)]
fn get_backup_schedule(
    state: Database<'_>,
    worker: State<'_, BackupWorker>,
    app: AppHandle,
) -> CommandResult<(BackupSchedule, Option<String>)> {
    let status = database(&state)?
        .scheduled_backup_status(&scheduled_backup_directory(&app)?)
        .map_err(command_error)?;
    let failure = worker
        .0
        .lock()
        .map_err(|_| "Backup status unavailable".to_string())?
        .clone();
    Ok((status, failure))
}

#[tauri::command(async)]
fn save_backup_schedule(
    state: Database<'_>,
    app: AppHandle,
    interval_days: u32,
    enabled: bool,
) -> CommandResult<BackupSchedule> {
    database(&state)?
        .set_backup_schedule(&scheduled_backup_directory(&app)?, interval_days, enabled)
        .map_err(command_error)
}

fn start_backup_worker(app: AppHandle, directory: std::path::PathBuf) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("ledgerlit-backups".into())
        .spawn(move || {
            let india = chrono::FixedOffset::east_opt(19_800).expect("valid India offset");
            loop {
                let day = chrono::Utc::now().with_timezone(&india).date_naive();
                let state = app.state::<Mutex<Store>>();
                let failure = database(&state)
                    .and_then(|store| {
                        store
                            .run_scheduled_backup(&directory, day)
                            .map_err(command_error)
                    })
                    .err();
                if let Ok(mut status) = app.state::<BackupWorker>().0.lock() {
                    *status = failure;
                }
                std::thread::sleep(std::time::Duration::from_secs(60));
            }
        })
        .map(|_| ())
}

fn database<'a>(state: &'a Database<'_>) -> CommandResult<MutexGuard<'a, Store>> {
    state
        .lock()
        .map_err(|_| "The database is unavailable. Restart LedgerLit.".into())
}

fn command_error(error: Error) -> String {
    if matches!(error, Error::Database(_)) {
        eprintln!("{error}");
        return "The database operation failed.".into();
    }
    error.to_string()
}

#[tauri::command(async)]
fn create_local_backup(state: Database<'_>) -> CommandResult<Response> {
    database(&state)?
        .create_backup()
        .map(Response::new)
        .map_err(command_error)
}

fn backup_bytes<'a>(request: &'a Request<'_>) -> CommandResult<&'a [u8]> {
    match request.body() {
        InvokeBody::Raw(bytes) => Ok(bytes),
        _ => Err("Select a LedgerLit backup file.".into()),
    }
}

#[tauri::command(async)]
fn inspect_local_backup(
    state: Database<'_>,
    request: Request<'_>,
) -> CommandResult<crate::storage::backup::BackupInfo> {
    database(&state)?
        .inspect_backup(backup_bytes(&request)?)
        .map_err(command_error)
}

#[tauri::command(async)]
fn review_online_migration(state: Database<'_>) -> CommandResult<crate::storage::online_migration::OnlineMigrationReview> {
    database(&state)?
        .review_online_migration()
        .map_err(command_error)
}

#[tauri::command(async)]
fn restore_local_backup(
    app: AppHandle,
    state: Database<'_>,
    request: Request<'_>,
) -> CommandResult<Option<String>> {
    let checksum = request
        .headers()
        .get("x-ledgerlit-backup-sha256")
        .and_then(|value| value.to_str().ok())
        .ok_or("Review the backup before restoring.")?;
    let directory = app
        .path()
        .app_local_data_dir()
        .map_err(|error| error.to_string())?
        .join("recovery");
    database(&state)?
        .restore_backup(backup_bytes(&request)?, checksum, &directory)
        .map_err(command_error)
}

#[tauri::command]
fn list_companies(state: Database<'_>) -> CommandResult<Vec<CompanySummary>> {
    database(&state)?.companies().map_err(command_error)
}

#[tauri::command]
fn list_company_accounts(state: Database<'_>, company_id: Uuid) -> CommandResult<Vec<Account>> {
    database(&state)?
        .accounts(company_id)
        .map_err(command_error)
}

#[tauri::command(async)]
fn create_company(
    state: Database<'_>,
    input: CompanySetup,
) -> CommandResult<crate::storage::owner_recovery::OwnerSetup> {
    database(&state)?
        .create_company_with_recovery(input)
        .map_err(command_error)
}

#[tauri::command]
fn owner_recovery_configured(state: Database<'_>) -> CommandResult<bool> {
    database(&state)?
        .owner_recovery_configured()
        .map_err(command_error)
}

#[tauri::command(async)]
fn replace_owner_recovery_code(state: Database<'_>, password: String) -> CommandResult<String> {
    database(&state)?
        .replace_owner_recovery_code(&password)
        .map_err(command_error)
}

#[tauri::command(async)]
fn reset_owner_password(
    state: Database<'_>,
    company_id: Uuid,
    recovery_code: String,
    password: String,
) -> CommandResult<String> {
    database(&state)?
        .reset_owner_password(company_id, &recovery_code, &password)
        .map_err(command_error)
}

#[tauri::command(async)]
fn sign_in(
    state: Database<'_>,
    company_id: Uuid,
    user_id: Uuid,
    credential: String,
) -> CommandResult<Account> {
    database(&state)?
        .sign_in(company_id, user_id, &credential)
        .map_err(command_error)
}

#[tauri::command]
fn sign_out(state: Database<'_>) -> CommandResult<()> {
    database(&state)?.sign_out();
    Ok(())
}

#[tauri::command(async)]
fn grant_auditor(state: Database<'_>, name: String, credential: String) -> CommandResult<Account> {
    database(&state)?
        .grant_auditor(&name, &credential)
        .map_err(command_error)
}

#[tauri::command]
fn list_filing_periods(state: Database<'_>) -> CommandResult<Vec<FilingPeriod>> {
    database(&state)?.filing_periods().map_err(command_error)
}

#[tauri::command(async)]
fn get_gst_filing(
    state: Database<'_>,
    month: NaiveDate,
    form: ReturnForm,
) -> CommandResult<GstFilingStatus> {
    database(&state)?
        .gst_filing_status(month, form)
        .map_err(command_error)
}

#[tauri::command(async)]
fn record_gst_filing(
    state: Database<'_>,
    input: FilingRecordInput,
) -> CommandResult<GstFilingStatus> {
    database(&state)?
        .record_gst_filing(input)
        .map_err(command_error)
}

#[tauri::command(async)]
fn reopen_gstr1(
    state: Database<'_>,
    month: NaiveDate,
    reason: String,
) -> CommandResult<GstFilingStatus> {
    database(&state)?
        .reopen_gstr1(month, &reason)
        .map_err(command_error)
}

#[tauri::command]
fn create_filing_period(state: Database<'_>, month: NaiveDate) -> CommandResult<FilingPeriod> {
    database(&state)?
        .create_filing_period(month)
        .map_err(command_error)
}

#[tauri::command]
fn mark_period_filed(state: Database<'_>, month: NaiveDate) -> CommandResult<FilingPeriod> {
    database(&state)?
        .mark_period_filed(month)
        .map_err(command_error)
}

#[tauri::command]
fn unlock_period(
    state: Database<'_>,
    month: NaiveDate,
    reason: String,
) -> CommandResult<FilingPeriod> {
    database(&state)?
        .unlock_period(month, &reason)
        .map_err(command_error)
}

#[tauri::command]
fn list_audit_events(
    state: Database<'_>,
    limit: u32,
    offset: u32,
) -> CommandResult<Vec<AuditEvent>> {
    database(&state)?
        .audit_events(limit, offset)
        .map_err(command_error)
}

#[tauri::command(async)]
fn create_customer(state: Database<'_>, input: CustomerInput) -> CommandResult<Uuid> {
    database(&state)?
        .create_customer(input)
        .map_err(command_error)
}

#[tauri::command(async)]
fn save_party_details(
    state: Database<'_>,
    kind: String,
    id: Option<Uuid>,
    input: PartyDetails,
) -> CommandResult<Uuid> {
    database(&state)?
        .save_party_details(&kind, id, input)
        .map_err(command_error)
}

#[tauri::command(async)]
fn import_customers(state: Database<'_>, rows: Vec<PartyDetails>) -> CommandResult<usize> {
    database(&state)?
        .import_customers(rows)
        .map_err(command_error)
}

#[tauri::command(async)]
fn import_products(state: Database<'_>, rows: Vec<ProductImport>) -> CommandResult<usize> {
    database(&state)?
        .import_products(rows)
        .map_err(command_error)
}

#[tauri::command(async)]
fn create_product(
    state: Database<'_>,
    input: ProductInput,
    hsn: Option<String>,
    uqc: Option<String>,
    minimum_stock_milli: Option<i64>,
) -> CommandResult<Uuid> {
    database(&state)?
        .create_product_with_minimum(input, hsn.as_deref(), uqc.as_deref(), minimum_stock_milli)
        .map_err(command_error)
}

#[tauri::command(async)]
fn update_product_details(
    state: Database<'_>,
    product_id: Uuid,
    input: ProductDetailsInput,
) -> CommandResult<()> {
    database(&state)?
        .update_product_details(product_id, input)
        .map_err(command_error)
}

#[tauri::command(async)]
fn set_product_barcode(
    state: Database<'_>,
    product_id: Uuid,
    barcode: Option<String>,
) -> CommandResult<()> {
    database(&state)?
        .set_product_barcode(product_id, barcode)
        .map_err(command_error)
}

#[tauri::command(async)]
fn create_invoice_series(
    state: Database<'_>,
    date: NaiveDate,
    prefix: String,
) -> CommandResult<Uuid> {
    database(&state)?
        .create_invoice_series(date, &prefix)
        .map_err(command_error)
}

#[tauri::command(async)]
fn post_sale(
    state: Database<'_>,
    input: SaleInput,
    payment: Option<crate::storage::sales::SalePayment>,
    draft_revision: Option<i64>,
) -> CommandResult<PostedSale> {
    if input.customer_phone.is_none() {
        return Err("Enter the customer phone number.".into());
    }
    database(&state)?
        .post_sale_transaction(input, payment, draft_revision)
        .map_err(command_error)
}

#[tauri::command(async)]
fn get_sales_invoice(state: Database<'_>, id: Uuid) -> CommandResult<serde_json::Value> {
    database(&state)?.sales_invoice(id).map_err(command_error)
}

#[tauri::command(async)]
fn create_supplier(state: Database<'_>, input: SupplierInput) -> CommandResult<Uuid> {
    database(&state)?
        .create_supplier(input)
        .map_err(command_error)
}

#[tauri::command(async)]
fn post_purchase(
    state: Database<'_>,
    input: PurchaseInput,
    draft_revision: Option<i64>,
) -> CommandResult<PostedPurchase> {
    database(&state)?
        .post_purchase_transaction(input, draft_revision)
        .map_err(command_error)
}

#[tauri::command(async)]
fn correct_sale(
    state: Database<'_>,
    input: SaleInput,
    payment: Option<crate::storage::sales::SalePayment>,
    draft_revision: Option<i64>,
    correction: CorrectionInput,
) -> CommandResult<CorrectionResult> {
    if input.customer_phone.is_none() {
        return Err("Enter the customer phone number.".into());
    }
    database(&state)?
        .correct_sale(input, payment, draft_revision, correction)
        .map_err(command_error)
}

#[tauri::command(async)]
fn correct_purchase(
    state: Database<'_>,
    input: PurchaseInput,
    draft_revision: Option<i64>,
    correction: CorrectionInput,
) -> CommandResult<CorrectionResult> {
    database(&state)?
        .correct_purchase(input, draft_revision, correction)
        .map_err(command_error)
}

#[tauri::command(async)]
fn list_transaction_drafts(
    state: Database<'_>,
    kind: DraftKind,
) -> CommandResult<Vec<DraftSummary>> {
    database(&state)?
        .transaction_drafts(kind)
        .map_err(command_error)
}

#[tauri::command(async)]
fn list_quotations(state: Database<'_>) -> CommandResult<Vec<Quotation>> {
    database(&state)?.quotations().map_err(command_error)
}

#[tauri::command(async)]
fn list_sales_orders(state: Database<'_>) -> CommandResult<Vec<SalesOrder>> {
    database(&state)?.sales_orders().map_err(command_error)
}

#[tauri::command(async)]
fn confirm_sales_order(state: Database<'_>, input: SalesOrderInput) -> CommandResult<SalesOrder> {
    database(&state)?.confirm_sales_order(input).map_err(command_error)
}

#[tauri::command(async)]
fn cancel_sales_order(state: Database<'_>, id: Uuid) -> CommandResult<()> {
    database(&state)?.cancel_sales_order(id).map_err(command_error)
}

#[tauri::command(async)]
fn post_sales_order_invoice(state: Database<'_>, order_id: Uuid, input: SaleInput,
    payment: Option<crate::storage::sales::SalePayment>, draft_revision: Option<i64>) -> CommandResult<PostedSale> {
    if input.customer_phone.is_none() {
        return Err("Enter the customer phone number.".into());
    }
    database(&state)?.invoice_from_sales_order(order_id,input,payment,draft_revision).map_err(command_error)
}

#[tauri::command(async)]
fn count_due_quotation_follow_ups(state: Database<'_>) -> CommandResult<i64> {
    database(&state)?.due_quotation_follow_ups().map_err(command_error)
}

#[tauri::command(async)]
fn get_quotation_history(state: Database<'_>, id: Uuid) -> CommandResult<Vec<QuoteHistory>> {
    database(&state)?.quotation_history(id).map_err(command_error)
}

#[tauri::command(async)]
fn save_quotation(state: Database<'_>, id: Option<Uuid>, revision: Option<i64>, input: QuoteInput) -> CommandResult<Quotation> {
    database(&state)?.save_quotation(id, revision, input).map_err(command_error)
}

#[tauri::command(async)]
fn set_quotation_status(state: Database<'_>, id: Uuid, revision: i64, status: QuoteStatus) -> CommandResult<()> {
    database(&state)?.set_quote_status(id, revision, status).map_err(command_error)
}

#[tauri::command(async)]
fn set_quotation_follow_up(state: Database<'_>, id: Uuid, revision: i64, date: Option<NaiveDate>) -> CommandResult<()> {
    database(&state)?.set_quotation_follow_up(id,revision,date).map_err(command_error)
}

#[tauri::command(async)]
fn post_quotation_invoice(state: Database<'_>, quotation_id: Uuid, input: SaleInput,
    payment: Option<crate::storage::sales::SalePayment>, draft_revision: Option<i64>) -> CommandResult<PostedSale> {
    if input.customer_phone.is_none() {
        return Err("Enter the customer phone number.".into());
    }
    database(&state)?.invoice_from_quotation(quotation_id,input,payment,draft_revision).map_err(command_error)
}

#[tauri::command(async)]
fn get_bank_reconciliation(state: Database<'_>, month: NaiveDate) -> CommandResult<BankReconciliation> {
    database(&state)?.bank_reconciliation(month).map_err(command_error)
}

#[tauri::command(async)]
fn import_bank_statement(state: Database<'_>, month: NaiveDate, rows: Vec<StatementInput>) -> CommandResult<usize> {
    database(&state)?.import_bank_statement(month, rows).map_err(command_error)
}

#[tauri::command(async)]
fn set_bank_match(state: Database<'_>, statement_id: Uuid, journal_id: Option<Uuid>) -> CommandResult<()> {
    database(&state)?.set_bank_match(statement_id, journal_id).map_err(command_error)
}

#[tauri::command(async)]
fn get_transaction_draft(state: Database<'_>, id: Uuid) -> CommandResult<SavedDraft> {
    database(&state)?
        .transaction_draft(id)
        .map_err(command_error)
}

#[tauri::command(async)]
fn save_transaction_draft(
    state: Database<'_>,
    kind: DraftKind,
    id: Uuid,
    revision: Option<i64>,
    party_name: String,
    data: DraftData,
) -> CommandResult<i64> {
    database(&state)?
        .save_transaction_draft(kind, id, revision, &party_name, data)
        .map_err(command_error)
}

#[tauri::command(async)]
fn discard_transaction_draft(
    state: Database<'_>,
    kind: DraftKind,
    id: Uuid,
    revision: i64,
) -> CommandResult<()> {
    database(&state)?
        .discard_transaction_draft(kind, id, revision)
        .map_err(command_error)
}

#[tauri::command(async)]
fn get_purchase_bill(state: Database<'_>, id: Uuid) -> CommandResult<serde_json::Value> {
    database(&state)?.purchase_bill(id).map_err(command_error)
}

#[tauri::command(async)]
fn repeat_purchase_draft(state: Database<'_>, id: Uuid) -> CommandResult<SavedDraft> {
    database(&state)?.repeat_purchase_draft(id).map_err(command_error)
}

#[tauri::command(async)]
fn get_supplier_purchase_history(
    state: Database<'_>,
    id: Uuid,
    through: NaiveDate,
) -> CommandResult<Vec<crate::storage::sales::purchases::SupplierPurchaseLine>> {
    database(&state)?
        .supplier_purchase_history(id, through)
        .map_err(command_error)
}

#[tauri::command(async)]
fn list_purchase_credits(state: Database<'_>, bill_id: Uuid) -> CommandResult<Vec<PurchaseCredit>> {
    database(&state)?
        .purchase_credit_notes(bill_id)
        .map_err(command_error)
}
#[tauri::command(async)]
fn cancel_purchase_bill(
    state: Database<'_>,
    input: CancelPurchaseInput,
    preview: bool,
) -> CommandResult<PurchaseCancellation> {
    database(&state)?
        .cancel_purchase_bill(input, preview)
        .map_err(command_error)
}

#[tauri::command(async)]
fn settle_supplier_credit(
    state: Database<'_>,
    input: SupplierSettlementInput,
) -> CommandResult<()> {
    database(&state)?
        .settle_supplier_credit(input)
        .map_err(command_error)
}

#[tauri::command(async)]
fn record_purchase_credit(
    state: Database<'_>,
    input: PurchaseCreditInput,
    reviewed: Option<PurchaseCredit>,
) -> CommandResult<PurchaseCredit> {
    database(&state)?
        .record_purchase_credit(input, reviewed)
        .map_err(command_error)
}

#[tauri::command(async)]
fn post_payment(state: Database<'_>, input: PaymentInput) -> CommandResult<PostedPayment> {
    database(&state)?.post_payment(input).map_err(command_error)
}

#[tauri::command(async)]
fn post_mixed_payment(state: Database<'_>, input: MixedPaymentInput) -> CommandResult<()> {
    database(&state)?
        .post_mixed_payment(input)
        .map_err(command_error)
}

#[tauri::command(async)]
fn record_opening_balance(state: Database<'_>, input: OpeningBalanceInput) -> CommandResult<()> {
    database(&state)?
        .record_opening_balance(input)
        .map_err(command_error)
}

#[tauri::command(async)]
fn get_customer_payment_receipt(
    state: Database<'_>,
    id: Uuid,
) -> CommandResult<CustomerPaymentReceipt> {
    database(&state)?
        .customer_payment_receipt(id)
        .map_err(command_error)
}

#[tauri::command(async)]
fn save_customer_payment_receipt(
    app: AppHandle,
    state: Database<'_>,
    request: Request<'_>,
) -> CommandResult<String> {
    let id = request
        .headers()
        .get("x-ledgerlit-payment-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| Uuid::parse_str(value).ok())
        .ok_or("Select a customer receipt before saving the PDF.")?;
    database(&state)?
        .customer_payment_receipt(id)
        .map_err(command_error)?;
    save_document_pdf(
        &app,
        &request,
        "LedgerLit receipts",
        &format!("receipt-{id}"),
    )
}

#[tauri::command(async)]
fn reverse_payment(
    state: Database<'_>,
    input: ReversePaymentInput,
    preview: bool,
) -> CommandResult<PaymentReversal> {
    database(&state)?
        .reverse_payment(input, preview)
        .map_err(command_error)
}

#[tauri::command(async)]
fn bill_payment_history(
    state: Database<'_>,
    kind: BillKind,
    id: Uuid,
) -> CommandResult<Vec<BillPaymentHistoryRow>> {
    database(&state)?
        .bill_payment_history(kind, id)
        .map_err(command_error)
}

#[tauri::command(async)]
fn get_purchase_credit_record(state: Database<'_>, id: Uuid) -> CommandResult<serde_json::Value> {
    database(&state)?
        .purchase_credit_record(id)
        .map_err(command_error)
}

#[tauri::command(async)]
fn get_payment(state: Database<'_>, id: Uuid) -> CommandResult<serde_json::Value> {
    database(&state)?.payment(id).map_err(command_error)
}

#[tauri::command(async)]
fn search_documents(
    state: Database<'_>,
    query: String,
    from: Option<NaiveDate>,
    through: Option<NaiveDate>,
    kind: Option<BillKind>,
    offset: u32,
) -> CommandResult<Vec<crate::storage::workspace::RegisterRow>> {
    database(&state)?
        .search_documents(&query, from, through, kind, offset)
        .map_err(command_error)
}

#[tauri::command(async)]
fn set_document_due_date(
    state: Database<'_>,
    kind: BillKind,
    id: Uuid,
    due_date: Option<NaiveDate>,
) -> CommandResult<()> {
    database(&state)?
        .set_document_due_date(kind, id, due_date)
        .map_err(command_error)
}

#[tauri::command(async)]
fn get_outstanding_document(
    state: Database<'_>,
    direction: PaymentDirection,
    as_of: NaiveDate,
    document_id: Uuid,
) -> CommandResult<Option<OutstandingDocument>> {
    database(&state)?
        .outstanding_document(direction, as_of, document_id)
        .map_err(command_error)
}

#[tauri::command(async)]
fn list_outstanding_documents(
    state: Database<'_>,
    direction: PaymentDirection,
    as_of: NaiveDate,
    party_id: Option<Uuid>,
    limit: u32,
    offset: u32,
    all_rows: Option<bool>,
) -> CommandResult<Vec<OutstandingDocument>> {
    let store = database(&state)?;
    if all_rows == Some(true) {
        store.outstanding_documents_export(direction, as_of, party_id)
    } else {
        store.outstanding_documents(direction, as_of, party_id, limit, offset)
    }
    .map_err(command_error)
}

#[tauri::command(async)]
fn list_outstanding_parties(
    state: Database<'_>,
    direction: PaymentDirection,
    as_of: NaiveDate,
    limit: u32,
    offset: u32,
) -> CommandResult<Vec<OutstandingParty>> {
    database(&state)?
        .outstanding_parties(direction, as_of, limit, offset)
        .map_err(command_error)
}

#[tauri::command(async)]
fn party_statement(
    state: Database<'_>,
    party_id: Uuid,
    kind: PartyKind,
    from: NaiveDate,
    through: NaiveDate,
) -> CommandResult<PartyStatement> {
    database(&state)?
        .party_statement(party_id, kind, from, through)
        .map_err(command_error)
}

#[tauri::command(async)]
fn stock_ledger(
    state: Database<'_>,
    product_id: Uuid,
    offset: u32,
    all_rows: Option<bool>,
) -> CommandResult<Vec<StockLedgerRow>> {
    let store = database(&state)?;
    if all_rows == Some(true) {
        store.stock_ledger_export(product_id)
    } else {
        store.stock_ledger(product_id, offset)
    }
    .map_err(command_error)
}

#[tauri::command(async)]
fn stock_levels(state: Database<'_>, product_id: Uuid) -> CommandResult<Vec<StockLevel>> {
    database(&state)?
        .stock_levels(product_id)
        .map_err(command_error)
}

#[tauri::command(async)]
fn get_warehouse_reorder_plan(state: Database<'_>, product_id: Option<Uuid>, warehouse: Option<String>) -> CommandResult<ReorderPlan> {
    database(&state)?.reorder_plan(product_id,warehouse).map_err(command_error)
}

#[tauri::command(async)]
fn get_warehouse_stock_activity(state: Database<'_>, product_id: Option<Uuid>, warehouse: Option<String>,
    inactivity_days: Option<u32>) -> CommandResult<StockActivityReport> {
    database(&state)?.stock_activity_report(product_id,warehouse,inactivity_days).map_err(command_error)
}

#[tauri::command(async)]
fn get_stock_valuation(state: Database<'_>, input: ValuationInput) -> CommandResult<StockValuation> {
    database(&state)?.stock_valuation(input).map_err(command_error)
}

#[tauri::command(async)]
fn get_product_margins(state: Database<'_>, input: MarginInput) -> CommandResult<MarginReport> {
    database(&state)?.product_margins(input).map_err(command_error)
}

#[tauri::command(async)]
fn get_low_margin_alert_count(state: Database<'_>) -> CommandResult<usize> {
    database(&state)?.low_margin_alert_count().map_err(command_error)
}

#[tauri::command(async)]
fn save_minimum_product_margin(state: Database<'_>, minimum_bps: i64) -> CommandResult<()> {
    database(&state)?.set_minimum_product_margin(minimum_bps).map_err(command_error)
}

#[tauri::command(async)]
fn list_margin_receipts(state: Database<'_>, filter: MarginReceiptFilter) -> CommandResult<MarginReceiptPage> {
    database(&state)?.margin_receipts(filter).map_err(command_error)
}

#[tauri::command(async)]
fn save_purchase_receipt_cost(state: Database<'_>, input: MarginReceiptCostInput) -> CommandResult<()> {
    database(&state)?.set_purchase_receipt_cost(input).map_err(command_error)
}

#[tauri::command(async)]
fn get_dead_stock_alert_count(state: Database<'_>) -> CommandResult<i64> {
    database(&state)?.dead_stock_alert_count().map_err(command_error)
}

#[tauri::command(async)]
fn get_expiring_stock(state: Database<'_>, warehouse: Option<String>, lookahead_days: Option<u32>) -> CommandResult<ExpiringStock> {
    database(&state)?.expiring_stock(warehouse, lookahead_days).map_err(command_error)
}

#[tauri::command(async)]
fn suggest_stock_picks(state: Database<'_>, input: StockPickInput) -> CommandResult<Vec<SuggestedPicking>> {
    database(&state)?.suggest_stock_picks(input).map_err(command_error)
}

#[tauri::command(async)]
fn get_expiry_alert_count(state: Database<'_>) -> CommandResult<i64> {
    database(&state)?.expiry_alert_count().map_err(command_error)
}

#[tauri::command(async)]
fn list_warehouse_stock_counts(state: Database<'_>) -> CommandResult<Vec<WarehouseCountSummary>> {
    database(&state)?.warehouse_stock_counts().map_err(command_error)
}

#[tauri::command(async)]
fn get_warehouse_stock_count(state: Database<'_>, id: Uuid) -> CommandResult<WarehouseCount> {
    database(&state)?.warehouse_stock_count(id).map_err(command_error)
}

#[tauri::command(async)]
fn start_warehouse_stock_count(state: Database<'_>, id: Uuid, location_id: Option<Uuid>) -> CommandResult<WarehouseCount> {
    database(&state)?.start_warehouse_stock_count(id, location_id).map_err(command_error)
}

#[tauri::command(async)]
fn save_warehouse_stock_count(state: Database<'_>, input: WarehouseCountEdit) -> CommandResult<WarehouseCount> {
    database(&state)?.save_warehouse_stock_count(input).map_err(command_error)
}

#[tauri::command(async)]
fn refresh_warehouse_stock_count(state: Database<'_>, id: Uuid, revision: i64) -> CommandResult<WarehouseCount> {
    database(&state)?.refresh_warehouse_stock_count(id, revision).map_err(command_error)
}

#[tauri::command(async)]
fn review_warehouse_stock_count(state: Database<'_>, id: Uuid, revision: i64) -> CommandResult<WarehouseCount> {
    database(&state)?.review_warehouse_stock_count(id, revision).map_err(command_error)
}

#[tauri::command(async)]
fn post_warehouse_stock_count(state: Database<'_>, id: Uuid, revision: i64) -> CommandResult<WarehouseCount> {
    database(&state)?.post_warehouse_stock_count(id, revision).map_err(command_error)
}

#[tauri::command(async)]
fn discard_warehouse_stock_count(state: Database<'_>, id: Uuid, revision: i64) -> CommandResult<()> {
    database(&state)?.discard_warehouse_stock_count(id, revision).map_err(command_error)
}

#[tauri::command(async)]
fn save_stock_inactivity_days(state: Database<'_>, days: u32) -> CommandResult<()> {
    database(&state)?.set_stock_inactivity_days(days).map_err(command_error)
}

#[tauri::command(async)]
fn set_warehouse_reorder_policy(state: Database<'_>, input: ReorderPolicyInput) -> CommandResult<()> {
    database(&state)?.set_reorder_policy(input).map_err(command_error)
}

#[tauri::command(async)]
fn create_purchase_order_drafts(state: Database<'_>, input: CreatePurchaseOrderDrafts) -> CommandResult<Vec<String>> {
    database(&state)?.create_purchase_order_drafts(input).map_err(command_error)
}

#[tauri::command(async)]
fn list_purchase_order_drafts(state: Database<'_>) -> CommandResult<Vec<PurchaseOrderDraftSummary>> {
    database(&state)?.purchase_order_drafts().map_err(command_error)
}

#[tauri::command(async)]
fn get_purchase_order_draft(state: Database<'_>, id: Uuid) -> CommandResult<PurchaseOrderDraft> {
    database(&state)?.purchase_order_draft(id).map_err(command_error)
}

#[tauri::command(async)]
fn update_purchase_order_draft(state: Database<'_>, input: EditPurchaseOrderDraft) -> CommandResult<PurchaseOrderDraft> {
    database(&state)?.update_purchase_order_draft(input).map_err(command_error)
}

#[tauri::command(async)]
fn discard_purchase_order_draft(state: Database<'_>, id: Uuid, revision: i64) -> CommandResult<()> {
    database(&state)?.discard_purchase_order_draft(id, revision).map_err(command_error)
}

#[tauri::command(async)]
fn add_stock_location(state: Database<'_>, name: String) -> CommandResult<Uuid> {
    database(&state)?
        .add_stock_location(&name)
        .map_err(command_error)
}

#[tauri::command(async)]
fn post_stock_transfer(state: Database<'_>, input: TransferInput) -> CommandResult<StockTransfer> {
    database(&state)?
        .post_stock_transfer(input)
        .map_err(command_error)
}

#[tauri::command(async)]
fn record_stock_count(
    state: Database<'_>,
    input: StockCountInput,
    reviewed: Option<StockAdjustment>,
) -> CommandResult<StockAdjustment> {
    database(&state)?
        .record_stock_count(input, reviewed)
        .map_err(command_error)
}

#[tauri::command(async)]
fn list_warehouse_batches(state: Database<'_>, location_id: Option<Uuid>, include_empty: bool) -> CommandResult<WarehouseBatches> {
    database(&state)?.warehouse_batches(location_id, include_empty).map_err(command_error)
}

#[tauri::command(async)]
fn get_customer_billing(state: Database<'_>, id: Uuid) -> CommandResult<CustomerBilling> {
    database(&state)?.customer_billing(id).map_err(command_error)
}

#[tauri::command(async)]
fn save_customer_billing(state: Database<'_>, id: Uuid, input: CustomerPolicy) -> CommandResult<()> {
    database(&state)?.save_customer_billing(id,input).map_err(command_error)
}

#[tauri::command(async)]
fn get_customer_purchase_history(state: Database<'_>, id: Uuid, from: NaiveDate, through: NaiveDate) -> CommandResult<Vec<CustomerPurchaseLine>> {
    database(&state)?.customer_purchase_history(id,from,through).map_err(command_error)
}

#[tauri::command(async)]
fn list_business_labels(state: Database<'_>) -> CommandResult<Vec<BusinessLabel>> {
    database(&state)?.business_labels().map_err(command_error)
}

#[tauri::command(async)]
fn add_business_label(state: Database<'_>, kind: LabelKind, name: String) -> CommandResult<()> {
    database(&state)?.add_business_label(kind,&name).map_err(command_error)
}

#[tauri::command(async)]
fn list_product_categories(state: Database<'_>) -> CommandResult<Vec<ProductCategory>> {
    database(&state)?.product_categories().map_err(command_error)
}

#[tauri::command(async)]
fn assign_product_category(state: Database<'_>, product: Uuid, category_id: Option<Uuid>) -> CommandResult<()> {
    database(&state)?.assign_product_category(product,category_id).map_err(command_error)
}

#[tauri::command(async)]
fn list_customer_follow_ups(state: Database<'_>, customer: Option<Uuid>, due_only: bool) -> CommandResult<Vec<CustomerFollowUp>> {
    database(&state)?.customer_follow_ups(customer,due_only).map_err(command_error)
}

#[tauri::command(async)]
fn get_customer_follow_up_history(state: Database<'_>, id: Uuid) -> CommandResult<Vec<FollowUpHistory>> {
    database(&state)?.customer_follow_up_history(id).map_err(command_error)
}

#[tauri::command(async)]
fn save_customer_follow_up(state: Database<'_>, input: FollowUpInput) -> CommandResult<()> {
    database(&state)?.save_customer_follow_up(input).map_err(command_error)
}

#[tauri::command(async)]
fn get_business_analytics(state: Database<'_>, input: AnalyticsInput) -> CommandResult<BusinessAnalytics> {
    database(&state)?.business_analytics(input).map_err(command_error)
}
#[tauri::command(async)]
fn record_batch_adjustments(state: Database<'_>, input: BatchAdjustmentInput, reviewed: Option<BatchAdjustmentReview>) -> CommandResult<BatchAdjustmentReview> {
    database(&state)?.record_batch_adjustments(input, reviewed).map_err(command_error)
}

#[tauri::command(async)]
fn trial_balance(
    state: Database<'_>,
    from: NaiveDate,
    through: NaiveDate,
) -> CommandResult<TrialBalance> {
    database(&state)?
        .trial_balance(from, through)
        .map_err(command_error)
}

#[tauri::command(async)]
fn profit_and_loss(
    state: Database<'_>,
    from: NaiveDate,
    through: NaiveDate,
) -> CommandResult<ProfitAndLoss> {
    database(&state)?
        .profit_and_loss(from, through)
        .map_err(command_error)
}

#[tauri::command(async)]
fn balance_sheet(state: Database<'_>, as_of: NaiveDate) -> CommandResult<BalanceSheet> {
    database(&state)?
        .balance_sheet(as_of)
        .map_err(command_error)
}

#[tauri::command]
fn list_financial_years(state: Database<'_>) -> CommandResult<Vec<FinancialYear>> {
    database(&state)?
        .list_financial_years()
        .map_err(command_error)
}

#[tauri::command(async)]
fn review_year_end(state: Database<'_>, year_id: Uuid) -> CommandResult<YearEndReview> {
    database(&state)?
        .review_year_end(year_id)
        .map_err(command_error)
}

#[tauri::command(async)]
fn close_financial_year(
    state: Database<'_>,
    year_id: Uuid,
    token: String,
    reason: String,
) -> CommandResult<()> {
    database(&state)?
        .close_financial_year(year_id, &token, &reason)
        .map_err(command_error)
}

#[tauri::command(async)]
fn money_book(
    state: Database<'_>,
    account: MoneyAccount,
    from: NaiveDate,
    through: NaiveDate,
    limit: u32,
    offset: u32,
    all_rows: Option<bool>,
) -> CommandResult<MoneyBook> {
    let store = database(&state)?;
    if all_rows == Some(true) {
        store.money_book_export(account, from, through)
    } else {
        store.money_book(account, from, through, limit, offset)
    }
    .map_err(command_error)
}

#[tauri::command(async)]
fn create_credit_note_series(
    state: Database<'_>,
    date: NaiveDate,
    prefix: String,
) -> CommandResult<Uuid> {
    database(&state)?
        .create_credit_note_series(date, &prefix)
        .map_err(command_error)
}

#[tauri::command(async)]
fn post_sales_credit_note(
    state: Database<'_>,
    input: CreditNoteInput,
    reviewed: Option<PostedCreditNote>,
) -> CommandResult<PostedCreditNote> {
    let mut store = database(&state)?;
    match reviewed {
        Some(preview) => store.post_reviewed_credit_note(input, preview),
        None => store.post_sales_credit_note(input),
    }
    .map_err(command_error)
}

#[tauri::command(async)]
fn preview_sales_credit_note(
    state: Database<'_>,
    input: CreditNoteInput,
) -> CommandResult<PostedCreditNote> {
    database(&state)?
        .preview_sales_credit_note(input)
        .map_err(command_error)
}

#[tauri::command(async)]
fn get_sales_credit_note(state: Database<'_>, id: Uuid) -> CommandResult<serde_json::Value> {
    database(&state)?
        .sales_credit_note(id)
        .map_err(command_error)
}

#[tauri::command(async)]
fn post_customer_refund(state: Database<'_>, input: RefundInput) -> CommandResult<()> {
    database(&state)?
        .post_customer_refund(input)
        .map_err(command_error)
}

#[tauri::command(async)]
fn reverse_charge_status(
    state: Database<'_>,
    as_of: NaiveDate,
) -> CommandResult<ReverseChargeStatus> {
    database(&state)?
        .reverse_charge_status(as_of)
        .map_err(command_error)
}

#[tauri::command]
fn record_gst_cash_deposit(state: Database<'_>, input: CashDeposit) -> CommandResult<()> {
    database(&state)?
        .record_gst_cash_deposit(input)
        .map_err(command_error)
}

#[tauri::command]
fn post_rcm_settlement(state: Database<'_>, input: Settlement) -> CommandResult<()> {
    database(&state)?
        .post_rcm_settlement(input)
        .map_err(command_error)
}

#[tauri::command(async)]
fn purchase_itc_register(state: Database<'_>, as_of: NaiveDate) -> CommandResult<Vec<ItcBill>> {
    database(&state)?
        .purchase_itc_register(as_of)
        .map_err(command_error)
}

#[tauri::command(async)]
fn purchase_itc_history(
    state: Database<'_>,
    bill_id: Uuid,
    as_of: NaiveDate,
) -> CommandResult<Vec<ItcEvent>> {
    database(&state)?
        .purchase_itc_history(bill_id, as_of)
        .map_err(command_error)
}

#[tauri::command]
fn record_purchase_itc(state: Database<'_>, input: ItcInput) -> CommandResult<()> {
    database(&state)?
        .record_purchase_itc(input)
        .map_err(command_error)
}

#[tauri::command(async)]
fn receive_customer_advance(state: Database<'_>, input: ReceiveAdvance) -> CommandResult<()> {
    database(&state)?
        .receive_customer_advance(input)
        .map_err(command_error)
}

#[tauri::command(async)]
fn apply_customer_advance(state: Database<'_>, input: ApplyAdvance) -> CommandResult<()> {
    database(&state)?
        .apply_customer_advance(input)
        .map_err(command_error)
}

#[tauri::command(async)]
fn available_customer_advances(
    state: Database<'_>,
    customer_id: Uuid,
    as_of: NaiveDate,
) -> CommandResult<Vec<AvailableAdvance>> {
    database(&state)?
        .available_customer_advances(customer_id, as_of)
        .map_err(command_error)
}

#[tauri::command(async)]
fn set_product_filing_codes(
    state: Database<'_>,
    product_id: Uuid,
    hsn: String,
    uqc: String,
) -> CommandResult<()> {
    database(&state)?
        .set_product_filing_codes(product_id, &hsn, &uqc)
        .map_err(command_error)
}

#[tauri::command(async)]
fn record_invoice_line_filing_codes(
    state: Database<'_>,
    invoice_id: Uuid,
    position: u32,
    hsn: String,
    uqc: String,
    reason: String,
) -> CommandResult<()> {
    database(&state)?
        .record_invoice_line_filing_codes(invoice_id, position, &hsn, &uqc, &reason)
        .map_err(command_error)
}

#[tauri::command(async)]
fn gstr1_preflight(state: Database<'_>, input: PreflightInput) -> CommandResult<PreflightReport> {
    database(&state)?
        .gstr1_preflight(input)
        .map_err(command_error)
}

#[tauri::command(async)]
fn gstr3b_working_report(state: Database<'_>, month: NaiveDate) -> CommandResult<Gstr3bReport> {
    database(&state)?
        .gstr3b_working_report(month)
        .map_err(command_error)
}

#[tauri::command]
fn get_gstr1_filing_frequency(
    state: Database<'_>,
    month: NaiveDate,
) -> CommandResult<FilingFrequency> {
    database(&state)?
        .gstr1_filing_frequency(month)
        .map_err(command_error)
}

#[tauri::command]
fn set_gstr1_filing_frequency(
    state: Database<'_>,
    month: NaiveDate,
    frequency: FilingFrequency,
) -> CommandResult<()> {
    database(&state)?
        .set_gstr1_filing_frequency(month, frequency)
        .map_err(command_error)
}

#[tauri::command(async)]
fn get_auditor_pack(
    state: Database<'_>,
    company_id: String,
    input: PreflightInput,
    statement_from: Option<NaiveDate>,
) -> CommandResult<AuditorPackData> {
    database(&state)?
        .auditor_pack(&company_id, input, statement_from)
        .map_err(command_error)
}

#[tauri::command(async)]
fn get_gstr2b_purchases(
    state: Database<'_>,
    company_id: String,
    from: NaiveDate,
    through: NaiveDate,
) -> CommandResult<Vec<ReconciliationPurchase>> {
    database(&state)?
        .reconciliation_purchases(&company_id, from, through)
        .map_err(command_error)
}

#[tauri::command(async)]
fn review_einvoice(state: Database<'_>, input: EInvoiceInput) -> CommandResult<EInvoiceReview> {
    database(&state)?
        .einvoice_review(input)
        .map_err(command_error)
}

#[tauri::command(async)]
fn cancel_sales_invoice(
    state: Database<'_>,
    input: CancelInvoiceInput,
    preview: bool,
) -> CommandResult<InvoiceCancellation> {
    database(&state)?
        .cancel_sales_invoice(input, preview)
        .map_err(command_error)
}

#[tauri::command(async)]
fn get_workspace(state: Database<'_>) -> CommandResult<Workspace> {
    database(&state)?.workspace().map_err(command_error)
}

#[tauri::command(async)]
fn get_workspace_period(
    state: Database<'_>,
    from: NaiveDate,
    through: NaiveDate,
) -> CommandResult<WorkspacePeriod> {
    database(&state)?
        .workspace_period(from, through)
        .map_err(command_error)
}

#[tauri::command(async)]
fn get_register(
    state: Database<'_>,
    from: NaiveDate,
    through: NaiveDate,
) -> CommandResult<Vec<RegisterRow>> {
    database(&state)?
        .register(from, through)
        .map_err(command_error)
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(PendingUpdate::default())
        .setup(|app| {
            let directory = app.path().app_local_data_dir()?;
            std::fs::create_dir_all(&directory)?;
            app.manage(Mutex::new(Store::open(
                &directory.join("ledgerlit.sqlite3"),
            )?));
            app.manage(BackupWorker(Mutex::new(None)));
            start_backup_worker(app.handle().clone(), directory.join("scheduled-backups"))?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_companies,
            review_online_migration,
            get_ledgerlit_version,
            desktop_updates::check_ledgerlit_update,
            desktop_updates::install_ledgerlit_update,
            save_invoice_design,
            open_invoice_whatsapp,
            open_customer_payment_reminder,
            save_invoice_pdf,
            save_quotation_pdf,
            open_quotation_share,
            list_company_accounts,
            create_company,
            owner_recovery_configured,
            replace_owner_recovery_code,
            reset_owner_password,
            sign_in,
            sign_out,
            grant_auditor,
            list_filing_periods,
            get_gst_filing,
            record_gst_filing,
            reopen_gstr1,
            create_filing_period,
            mark_period_filed,
            unlock_period,
            list_audit_events,
            create_customer,
            create_product,
            save_party_details,
            import_customers,
            import_products,
            update_product_details,
            set_product_barcode,
            create_invoice_series,
            post_sale,
            get_sales_invoice,
            create_supplier,
            post_purchase,
            correct_sale,
            correct_purchase,
            list_quotations,
            list_sales_orders,
            confirm_sales_order,
            cancel_sales_order,
            post_sales_order_invoice,
            count_due_quotation_follow_ups,
            get_quotation_history,
            save_quotation,
            set_quotation_status,
            set_quotation_follow_up,
            post_quotation_invoice,
            get_bank_reconciliation,
            import_bank_statement,
            set_bank_match,
            list_transaction_drafts,
            get_transaction_draft,
            save_transaction_draft,
            discard_transaction_draft,
            get_purchase_bill,
            repeat_purchase_draft,
            get_supplier_purchase_history,
            list_purchase_credits,
            cancel_purchase_bill,
            settle_supplier_credit,
            record_purchase_credit,
            post_payment,
            post_mixed_payment,
            record_opening_balance,
            get_payment,
            reverse_payment,
            bill_payment_history,
            get_purchase_credit_record,
            get_customer_payment_receipt,
            save_customer_payment_receipt,
            list_outstanding_documents,
            get_outstanding_document,
            search_documents,
            set_document_due_date,
            list_outstanding_parties,
            party_statement,
            stock_ledger,
            stock_levels,
            get_warehouse_reorder_plan,
            get_warehouse_stock_activity,
            get_stock_valuation,
            get_product_margins,
            get_low_margin_alert_count,
            save_minimum_product_margin,
            list_margin_receipts,
            save_purchase_receipt_cost,
            get_dead_stock_alert_count,
            get_expiring_stock,
            suggest_stock_picks,
            get_expiry_alert_count,
            list_warehouse_stock_counts,
            get_warehouse_stock_count,
            start_warehouse_stock_count,
            save_warehouse_stock_count,
            refresh_warehouse_stock_count,
            review_warehouse_stock_count,
            post_warehouse_stock_count,
            discard_warehouse_stock_count,
            save_stock_inactivity_days,
            set_warehouse_reorder_policy,
            create_purchase_order_drafts,
            list_purchase_order_drafts,
            get_purchase_order_draft,
            update_purchase_order_draft,
            discard_purchase_order_draft,
            add_stock_location,
            post_stock_transfer,
            record_stock_count,
            list_warehouse_batches,
            get_customer_billing,
            save_customer_billing,
            get_customer_purchase_history,
            list_business_labels,
            add_business_label,
            list_product_categories,
            assign_product_category,
            list_customer_follow_ups,
            get_customer_follow_up_history,
            save_customer_follow_up,
            get_business_analytics,
            record_batch_adjustments,
            trial_balance,
            profit_and_loss,
            balance_sheet,
            list_financial_years,
            review_year_end,
            close_financial_year,
            money_book,
            create_credit_note_series,
            post_sales_credit_note,
            preview_sales_credit_note,
            get_sales_credit_note,
            post_customer_refund,
            reverse_charge_status,
            record_gst_cash_deposit,
            post_rcm_settlement,
            purchase_itc_register,
            purchase_itc_history,
            record_purchase_itc,
            receive_customer_advance,
            apply_customer_advance,
            available_customer_advances,
            set_product_filing_codes,
            record_invoice_line_filing_codes,
            gstr1_preflight,
            gstr3b_working_report,
            get_gstr1_filing_frequency,
            set_gstr1_filing_frequency,
            get_auditor_pack,
            get_gstr2b_purchases,
            review_einvoice,
            cancel_sales_invoice,
            get_workspace,
            get_workspace_period,
            get_register,
            create_local_backup,
            inspect_local_backup,
            restore_local_backup,
            get_backup_schedule,
            save_backup_schedule,
        ])
        .run(tauri::generate_context!())
        .expect("LedgerLit failed to start");
}

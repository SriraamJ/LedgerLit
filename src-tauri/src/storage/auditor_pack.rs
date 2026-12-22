use chrono::{FixedOffset, Months, SecondsFormat, TimeZone, Utc};

use super::gstr2b::ReconciliationPurchase;
use super::reports::{BalanceSheet, MoneyAccount, MoneyBook, ProfitAndLoss, TrialBalance};
use super::sales::filing::{
    GstFilingStatus, Gstr3bReport, PreflightInput, PreflightReport, ReturnForm,
};
use super::sales::purchase_credits::PurchaseCredit;
use super::workspace::RegisterRow;
use super::*;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PackCompany {
    name: String,
    legal_name: String,
    gstin: Option<String>,
    address: Option<String>,
    invoice_design: super::sales::invoice_design::InvoiceDesign,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InvoiceSnapshot {
    id: String,
    snapshot: Value,
    original: Option<Value>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditorPackData {
    company: PackCompany,
    from: NaiveDate,
    through: NaiveDate,
    generated_at: String,
    app_version: &'static str,
    register: Vec<RegisterRow>,
    invoices: Vec<InvoiceSnapshot>,
    audit_log: Vec<AuditEvent>,
    preflight: PreflightReport,
    gstr3b: Option<Gstr3bReport>,
    gstr1_filing: GstFilingStatus,
    gstr3b_filing: GstFilingStatus,
    gstr2b_purchases: Option<Vec<ReconciliationPurchase>>,
    supplier_credits: Vec<SupplierCreditRow>,
    trial_balance: TrialBalance,
    profit_and_loss: ProfitAndLoss,
    balance_sheet: BalanceSheet,
    cash: MoneyBook,
    bank: MoneyBook,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SupplierCreditRow {
    #[serde(flatten)]
    credit: PurchaseCredit,
    supplier: String,
    supplier_gstin: Option<String>,
    bill_reference: String,
    bill_date: String,
    reason: String,
}

impl Store {
    pub fn auditor_pack(
        &self,
        expected_company: &str,
        input: PreflightInput,
        statement_from: Option<NaiveDate>,
    ) -> Result<AuditorPackData> {
        period_month(input.month)?;
        let from = input.month;
        let next = from
            .checked_add_months(Months::new(1))
            .ok_or(Error::Invalid("Choose a supported report month."))?;
        let through = next
            .pred_opt()
            .expect("next month follows the report month");
        let db = self.db.unchecked_transaction()?;
        let account = self.active_account()?;
        if account.company_id != expected_company {
            return Err(Error::Invalid(
                "The active company changed. Select the month again.",
            ));
        }
        let design = super::sales::invoice_design::invoice_design(&db, &account.company_id)?;
        let company = db.query_row(
            "SELECT coalesce(trade_name,legal_name),legal_name,gstin,json_extract(address_json,'$.text') FROM companies WHERE id=?1",
            [&account.company_id],
            |row| Ok(PackCompany { name: row.get(0)?, legal_name: row.get(1)?, gstin: row.get(2)?, address: row.get(3)?, invoice_design: design }),
        )?;
        if statement_from.is_some_and(|date| date > from) {
            return Err(Error::Invalid(
                "The GSTR-2B comparison must include the complete statement month.",
            ));
        }
        let pack = AuditorPackData {
            company,
            from,
            through,
            generated_at: now(),
            app_version: env!("CARGO_PKG_VERSION"),
            register: self.register(from, through)?,
            invoices: invoice_snapshots(&db, &account.company_id, from, through)?,
            audit_log: monthly_audit(&db, &account.company_id, from, next)?,
            preflight: self.gstr1_preflight_in_snapshot(input, true)?,
            gstr3b: Self::gstr3b_report_in_snapshot(&db, &account.company_id, from)?,
            gstr1_filing: self.gst_filing_status(from, ReturnForm::Gstr1)?,
            gstr3b_filing: self.gst_filing_status(from, ReturnForm::Gstr3b)?,
            gstr2b_purchases: statement_from
                .map(|date| self.reconciliation_purchases(expected_company, date, through))
                .transpose()?,
            supplier_credits: supplier_credits(&db, &account.company_id, from, through)?,
            trial_balance: self.trial_balance(from, through)?,
            profit_and_loss: self.profit_and_loss(from, through)?,
            balance_sheet: self.balance_sheet(through)?,
            cash: self.money_book_export(MoneyAccount::Cash, from, through)?,
            bank: self.money_book_export(MoneyAccount::Bank, from, through)?,
        };
        db.commit()?;
        Ok(pack)
    }
}

fn supplier_credits(
    db: &Connection,
    company: &str,
    from: NaiveDate,
    through: NaiveDate,
) -> Result<Vec<SupplierCreditRow>> {
    let mut query = db.prepare(
        "SELECT n.snapshot_json,json_extract(b.snapshot_json,'$.supplier.name'),
                json_extract(b.snapshot_json,'$.supplier.gstin'),json_extract(b.snapshot_json,'$.supplierReference'),
                b.bill_date,n.reason
         FROM purchase_credit_notes n JOIN purchase_bills b ON b.company_id=n.company_id AND b.id=n.bill_id
         WHERE n.company_id=?1 AND n.note_date BETWEEN ?2 AND ?3
         ORDER BY n.note_date,n.rowid",
    )?;
    let mut rows = query.query(params![company, from.to_string(), through.to_string()])?;
    let mut credits = Vec::new();
    while let Some(row) = rows.next()? {
        let raw: String = row.get(0)?;
        credits.push(SupplierCreditRow {
            credit: serde_json::from_str(&raw)
                .map_err(|_| Error::Invalid("A saved supplier credit note could not be read."))?,
            supplier: row.get(1)?,
            supplier_gstin: row.get(2)?,
            bill_reference: row.get(3)?,
            bill_date: row.get(4)?,
            reason: row.get(5)?,
        });
    }
    Ok(credits)
}

fn invoice_snapshots(
    db: &Connection,
    company: &str,
    from: NaiveDate,
    through: NaiveDate,
) -> Result<Vec<InvoiceSnapshot>> {
    let mut query = db.prepare(
        "SELECT s.id,json_set(CASE WHEN c.invoice_id IS NULL THEN s.snapshot_json
            ELSE json_set(s.snapshot_json,'$.cancellation',json_object(
              'date',c.cancellation_date,'reason',c.reason,'cancelledAt',c.created_at))
          END,'$.dueDate',s.due_date),NULL FROM sales_invoices s
         LEFT JOIN sales_invoice_cancellations c ON c.company_id=s.company_id AND c.invoice_id=s.id
         WHERE s.company_id=?1 AND s.invoice_date BETWEEN ?2 AND ?3 AND s.deleted_at IS NULL
         UNION ALL
         SELECT n.id,n.snapshot_json,s.snapshot_json FROM sales_credit_notes n
         JOIN sales_invoices s ON s.company_id=n.company_id AND s.id=n.invoice_id
         WHERE n.company_id=?1 AND n.note_date BETWEEN ?2 AND ?3 AND n.deleted_at IS NULL
         ORDER BY 1",
    )?;
    let rows = query.query_map(
        params![company, from.to_string(), through.to_string()],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        },
    )?;
    let parse = |text: &str| {
        serde_json::from_str(text)
            .map_err(|_| Error::Invalid("A saved invoice or credit note could not be read."))
    };
    rows.map(|row| {
        let (id, snapshot, original) = row?;
        Ok(InvoiceSnapshot {
            id,
            snapshot: parse(&snapshot)?,
            original: original.as_deref().map(parse).transpose()?,
        })
    })
    .collect()
}

fn monthly_audit(
    db: &Connection,
    company: &str,
    from: NaiveDate,
    next: NaiveDate,
) -> Result<Vec<AuditEvent>> {
    let india = FixedOffset::east_opt(5 * 3600 + 30 * 60).expect("valid IST offset");
    let start_utc = |date: NaiveDate| {
        india
            .from_local_datetime(&date.and_hms_opt(0, 0, 0).expect("valid midnight"))
            .single()
            .expect("fixed offset has one midnight")
            .with_timezone(&Utc)
            .to_rfc3339_opts(SecondsFormat::Millis, true)
    };
    let mut query = db.prepare(
        "SELECT id,actor_user_id,action,entity_type,entity_id,old_values_json,new_values_json,reason,created_at,device_id
         FROM audit_events WHERE company_id=?1 AND created_at>=?2 AND created_at<?3 ORDER BY created_at,id",
    )?;
    let rows = query.query_map(
        params![company, start_utc(from), start_utc(next)],
        AuditEvent::read,
    )?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

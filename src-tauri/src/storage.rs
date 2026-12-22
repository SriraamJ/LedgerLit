use std::{
    collections::HashMap,
    path::Path,
    time::{Duration, Instant},
};

use chrono::{Datelike, NaiveDate};
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::validation::{gstin, hash_credential, now, period_month, required, verify_credential};

pub mod document_terms;
pub mod owner_recovery;
pub mod transaction_drafts;

const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_companies_and_audit.sql"),
    include_str!("../migrations/0002_installation.sql"),
    include_str!("../migrations/0003_sales_posting.sql"),
    include_str!("../migrations/0004_purchases_fifo.sql"),
    include_str!("../migrations/0005_payments.sql"),
    include_str!("../migrations/0006_accounting_report_index.sql"),
    include_str!("../migrations/0007_sales_credit_notes.sql"),
    include_str!("../migrations/0008_filing_classifications.sql"),
    include_str!("../migrations/0009_stock_adjustments.sql"),
    include_str!("../migrations/0010_product_barcodes.sql"),
    include_str!("../migrations/0011_stock_locations.sql"),
    include_str!("../migrations/0012_sales_invoice_cancellations.sql"),
    include_str!("../migrations/0013_customer_refunds.sql"),
    include_str!("../migrations/0014_customer_advances.sql"),
    include_str!("../migrations/0015_gstr1_filing_frequency.sql"),
    include_str!("../migrations/0016_financial_year_close.sql"),
    include_str!("../migrations/0017_reverse_charge_settlement.sql"),
    include_str!("../migrations/0018_purchase_itc_tracking.sql"),
    include_str!("../migrations/0019_purchase_credit_notes.sql"),
    include_str!("../migrations/0020_gst_filing_records.sql"),
    include_str!("../migrations/0021_opening_balances_and_backup_schedule.sql"),
    include_str!("../migrations/0022_supplier_credit_settlements.sql"),
    include_str!("../migrations/0023_invoice_design.sql"),
    include_str!("../migrations/0024_purchase_bill_cancellations.sql"),
    include_str!("../migrations/0025_party_phone.sql"),
    include_str!("../migrations/0026_owner_recovery.sql"),
    include_str!("../migrations/0027_transaction_drafts.sql"),
    include_str!("../migrations/0028_minimum_stock.sql"),
    include_str!("../migrations/0029_document_due_dates.sql"),
    include_str!("../migrations/0030_payment_reversals.sql"),
    include_str!("../migrations/0031_document_corrections.sql"),
    include_str!("../migrations/0032_bank_reconciliation.sql"),
    include_str!("../migrations/0033_quotations.sql"),
    include_str!("../migrations/0034_sales_orders.sql"),
    include_str!("../migrations/0035_warehouse_reorder_policies.sql"),
    include_str!("../migrations/0036_stock_activity_settings.sql"),
    include_str!("../migrations/0037_product_margins.sql"),
    include_str!("../migrations/0038_draft_purchase_orders.sql"),
    include_str!("../migrations/0039_supplier_stock_batches.sql"),
    include_str!("../migrations/0040_warehouse_stock_counts.sql"),
    include_str!("../migrations/0041_batch_stock_adjustments.sql"),
    include_str!("../migrations/0042_customer_commercial.sql"),
];

pub mod auditor_pack;
pub mod backup;
pub mod bank_reconciliation;
pub mod gstr2b;
pub mod online_migration;
pub mod online_owner;
pub mod reports;
pub mod sales;
pub mod workspace;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(&'static str),
    #[error("There is insufficient available stock for {0} at this warehouse.")]
    InsufficientWarehouseStock(String),
    #[error("Sign in to a company first.")]
    SignedOut,
    #[error("Import row {row}: {source}")]
    ImportRow { row: usize, source: Box<Error> },
    #[error("This action requires the company owner.")]
    OwnerRequired,
    #[error("The account or credential is incorrect.")]
    InvalidCredential,
    #[error("Too many attempts. Try signing in again in 30 seconds.")]
    SignInCooldown,
    #[error("The requested filing period was not found.")]
    NoPeriod,
    #[error("This database was created by a newer version of LedgerLit.")]
    NewerDatabase,
    #[error("Could not save the credential securely.")]
    CredentialHash,
    #[error("Database operation failed: {0}")]
    Database(#[from] rusqlite::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaxpayerType {
    Regular,
    Composition,
    Unregistered,
}

impl TaxpayerType {
    fn code(self) -> &'static str {
        match self {
            Self::Regular => "regular",
            Self::Composition => "composition",
            Self::Unregistered => "unregistered",
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompanySetup {
    pub legal_name: String,
    pub trade_name: Option<String>,
    pub gstin: Option<String>,
    pub state_code: String,
    pub address: String,
    pub taxpayer_type: TaxpayerType,
    pub effective_on: NaiveDate,
    pub financial_year_starts_on: NaiveDate,
    pub owner_name: String,
    pub owner_password: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanySummary {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub user_id: String,
    pub company_id: String,
    pub display_name: String,
    pub role: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilingPeriod {
    pub id: String,
    pub starts_on: String,
    pub exported_at: Option<String>,
    pub filed_at: Option<String>,
    pub locked_at: Option<String>,
    pub version: i64,
}

impl FilingPeriod {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            starts_on: row.get(1)?,
            exported_at: row.get(2)?,
            filed_at: row.get(3)?,
            locked_at: row.get(4)?,
            version: row.get(5)?,
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEvent {
    pub id: String,
    pub actor_user_id: String,
    pub action: String,
    pub entity_type: String,
    pub entity_id: String,
    pub old_values_json: Option<String>,
    pub new_values_json: Option<String>,
    pub reason: Option<String>,
    pub created_at: String,
    pub device_id: String,
}

impl AuditEvent {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            actor_user_id: row.get(1)?,
            action: row.get(2)?,
            entity_type: row.get(3)?,
            entity_id: row.get(4)?,
            old_values_json: row.get(5)?,
            new_values_json: row.get(6)?,
            reason: row.get(7)?,
            created_at: row.get(8)?,
            device_id: row.get(9)?,
        })
    }
}
struct AuditChange<'a> {
    action: &'a str,
    entity_type: &'a str,
    entity_id: &'a str,
    old: Option<Value>,
    new: Option<Value>,
    reason: Option<&'a str>,
}

#[derive(Default)]
struct LoginAttempts {
    failures: u8,
    paused_until: Option<Instant>,
}

impl LoginAttempts {
    fn check(&mut self) -> Result<()> {
        if let Some(until) = self.paused_until {
            if Instant::now() < until {
                return Err(Error::SignInCooldown);
            }
            *self = Self::default();
        }
        Ok(())
    }

    fn record_failure(&mut self) {
        self.failures += 1;
        if self.failures >= 5 {
            self.paused_until = Some(Instant::now() + Duration::from_secs(30));
        }
    }
}

pub struct Store {
    db: Connection,
    device_id: String,
    signed_in: Option<Account>,
    login_attempts: HashMap<String, LoginAttempts>,
}

fn migrate(db: &mut Connection) -> Result<String> {
    migrate_to(db, MIGRATIONS.len())
}

fn migrate_to(db: &mut Connection, target: usize) -> Result<String> {
    db.busy_timeout(Duration::from_secs(5))?;
    db.pragma_update(None, "foreign_keys", true)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: usize = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version > target {
        return Err(Error::NewerDatabase);
    }
    for (index, migration) in MIGRATIONS.iter().take(target).enumerate().skip(version) {
        tx.execute_batch(migration)?;
        tx.pragma_update(None, "user_version", index + 1)?;
    }
    let time = now();
    let device = Uuid::new_v4().to_string();
    tx.execute(
        "INSERT INTO installation (id, created_at, updated_at, device_id)
         VALUES (?1, ?2, ?2, ?1) ON CONFLICT(singleton) DO NOTHING",
        params![device, time],
    )?;
    let device = tx.query_row("SELECT device_id FROM installation", [], |row| row.get(0))?;
    tx.commit()?;
    Ok(device)
}

fn append_audit(
    tx: &Transaction<'_>,
    account: &Account,
    stamp: &str,
    device: &str,
    change: AuditChange<'_>,
) -> Result<()> {
    tx.execute(
        "INSERT INTO audit_events (id, company_id, actor_user_id, action, entity_type, entity_id,
          old_values_json, new_values_json, reason, created_at, updated_at, device_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10, ?11)",
        params![
            Uuid::new_v4().to_string(),
            account.company_id,
            account.user_id,
            change.action,
            change.entity_type,
            change.entity_id,
            change.old.map(|value| value.to_string()),
            change.new.map(|value| value.to_string()),
            change.reason,
            stamp,
            device
        ],
    )?;
    Ok(())
}

fn insert_account(
    tx: &Transaction<'_>,
    account: &Account,
    hash: &str,
    time: &str,
    device: &str,
) -> Result<()> {
    tx.execute(
        "INSERT INTO company_users
          (id, company_id, display_name, role, credential_hash, created_at, updated_at, device_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7)",
        params![
            account.user_id,
            account.company_id,
            account.display_name,
            account.role,
            hash,
            time,
            device
        ],
    )?;
    Ok(())
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::from_connection(Connection::open(path)?)
    }

    fn from_connection(mut db: Connection) -> Result<Self> {
        let device_id = migrate(&mut db)?;
        Ok(Self {
            db,
            device_id,
            signed_in: None,
            login_attempts: HashMap::new(),
        })
    }

    pub fn companies(&self) -> Result<Vec<CompanySummary>> {
        let mut query = self.db.prepare(
            "SELECT id, coalesce(trade_name, legal_name) FROM companies
             WHERE deleted_at IS NULL ORDER BY coalesce(trade_name, legal_name), id",
        )?;
        let rows = query.query_map([], |row| {
            Ok(CompanySummary {
                id: row.get(0)?,
                name: row.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn accounts(&self, company: Uuid) -> Result<Vec<Account>> {
        let mut query = self.db.prepare(
            "SELECT u.id, u.company_id, u.display_name, u.role
             FROM company_users u JOIN companies c ON c.id = u.company_id
             WHERE u.company_id = ? AND u.deleted_at IS NULL AND c.deleted_at IS NULL
             ORDER BY u.role DESC, u.display_name, u.id",
        )?;
        let rows = query.query_map([company.to_string()], |row| {
            Ok(Account {
                user_id: row.get(0)?,
                company_id: row.get(1)?,
                display_name: row.get(2)?,
                role: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn create_company(&mut self, input: CompanySetup) -> Result<Account> {
        self.create_company_inner(input, None)
    }

    fn create_company_inner(
        &mut self,
        input: CompanySetup,
        recovery_hash: Option<&str>,
    ) -> Result<Account> {
        let legal = required(
            &input.legal_name,
            200,
            "Enter a legal name of up to 200 bytes.",
        )?;
        let trade = input
            .trade_name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty());
        if trade.is_some_and(|name| name.len() > 200) {
            return Err(Error::Invalid("Enter a trade name of up to 200 bytes."));
        }
        let address = required(
            &input.address,
            1_000,
            "Enter an address of up to 1,000 bytes.",
        )?;
        if input.state_code.len() != 2
            || !input.state_code.bytes().all(|digit| digit.is_ascii_digit())
        {
            return Err(Error::Invalid("Enter a two-digit state code."));
        }
        let gstin = input
            .gstin
            .as_deref()
            .map(|value| gstin(value, &input.state_code))
            .transpose()?;
        if !matches!(input.taxpayer_type, TaxpayerType::Unregistered) && gstin.is_none() {
            return Err(Error::Invalid("A registered company requires a GSTIN."));
        }
        let year = input.financial_year_starts_on;
        if year.day() != 1 || !(1900..=9998).contains(&year.year()) {
            return Err(Error::Invalid(
                "The financial year must begin on the first day of a month.",
            ));
        }
        if !(2017..=9999).contains(&input.effective_on.year()) {
            return Err(Error::Invalid(
                "Enter a taxpayer effective date from 2017 onward.",
            ));
        }
        let year_end = year
            .checked_add_months(chrono::Months::new(12))
            .ok_or(Error::Invalid(
                "The financial year is outside the supported range.",
            ))?;
        let owner = Account {
            company_id: Uuid::new_v4().to_string(),
            user_id: Uuid::new_v4().to_string(),
            display_name: required(
                &input.owner_name,
                120,
                "Enter an owner name of up to 120 bytes.",
            )?
            .into(),
            role: "owner".into(),
        };
        let signed_in_owner = self
            .active_account()
            .is_ok_and(|account| account.role == "owner");
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let has_company = tx.query_row("SELECT EXISTS(SELECT 1 FROM companies)", [], |row| {
            row.get::<_, bool>(0)
        })?;
        if has_company && !signed_in_owner {
            return Err(Error::OwnerRequired);
        }
        let hash = hash_credential(&input.owner_password, false)?;
        let stamp = now();
        let address = json!({"text": address});
        tx.execute(
            "INSERT INTO companies (id, legal_name, trade_name, gstin, state_code, address_json,
              created_at, updated_at, device_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8)",
            params![
                owner.company_id,
                legal,
                trade,
                gstin,
                input.state_code,
                address.to_string(),
                stamp,
                self.device_id
            ],
        )?;
        insert_account(&tx, &owner, &hash, &stamp, &self.device_id)?;
        if let Some(recovery_hash) = recovery_hash {
            tx.execute(
                "UPDATE company_users SET owner_recovery_hash=?1 WHERE id=?2 AND role='owner'",
                params![recovery_hash, owner.user_id],
            )?;
        }
        let registration = Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO taxpayer_registrations (id, company_id, effective_on, taxpayer_type,
              created_at, updated_at, device_id) VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)",
            params![
                registration,
                owner.company_id,
                input.effective_on.to_string(),
                input.taxpayer_type.code(),
                stamp,
                self.device_id
            ],
        )?;
        let year_id = Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO financial_years (id, company_id, starts_on, ends_before, created_at, updated_at, device_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)",
            params![year_id, owner.company_id, year.to_string(), year_end.to_string(), stamp, self.device_id],
        )?;
        let created = [
            (
                "company",
                &owner.company_id,
                json!({"legalName": legal, "tradeName": trade,
                "gstin": gstin, "stateCode": input.state_code, "address": address}),
            ),
            ("company_user", &owner.user_id, json!(owner)),
            (
                "taxpayer_registration",
                &registration,
                json!({"effectiveOn": input.effective_on, "taxpayerType": input.taxpayer_type.code()}),
            ),
            (
                "financial_year",
                &year_id,
                json!({"startsOn": year, "endsBefore": year_end}),
            ),
        ];
        for (entity_type, entity_id, values) in created {
            append_audit(
                &tx,
                &owner,
                &stamp,
                &self.device_id,
                AuditChange {
                    action: "create",
                    entity_type,
                    entity_id,
                    old: None,
                    new: Some(values),
                    reason: None,
                },
            )?;
        }
        tx.commit()?;
        self.signed_in = Some(owner.clone());
        Ok(owner)
    }

    pub fn sign_in(&mut self, company: Uuid, user: Uuid, credential: &str) -> Result<Account> {
        self.signed_in = None;
        let company_id = company.to_string();
        let user_id = user.to_string();
        let account = self
            .accounts(company)?
            .into_iter()
            .find(|account| account.user_id == user_id)
            .ok_or(Error::InvalidCredential)?;
        let attempts = self.login_attempts.entry(user_id.clone()).or_default();
        attempts.check()?;
        let hash: String = self.db.query_row(
            "SELECT credential_hash FROM company_users WHERE company_id = ? AND id = ?",
            params![company_id, user_id],
            |row| row.get(0),
        )?;
        if !verify_credential(credential, &hash) {
            attempts.record_failure();
            return Err(Error::InvalidCredential);
        }
        self.login_attempts.remove(&user_id);
        self.signed_in = Some(account.clone());
        Ok(account)
    }

    pub fn sign_out(&mut self) {
        self.signed_in = None;
    }

    fn active_account(&self) -> Result<Account> {
        let session = self.signed_in.as_ref().ok_or(Error::SignedOut)?;
        self.db
            .query_row(
                "SELECT u.id, u.company_id, u.display_name, u.role
             FROM company_users u JOIN companies c ON c.id = u.company_id
             WHERE u.company_id = ? AND u.id = ? AND u.deleted_at IS NULL AND c.deleted_at IS NULL",
                params![session.company_id, session.user_id],
                |row| {
                    Ok(Account {
                        user_id: row.get(0)?,
                        company_id: row.get(1)?,
                        display_name: row.get(2)?,
                        role: row.get(3)?,
                    })
                },
            )
            .optional()?
            .ok_or(Error::SignedOut)
    }

    pub(crate) fn owner(&self) -> Result<Account> {
        let account = self.active_account()?;
        if account.role != "owner" {
            return Err(Error::OwnerRequired);
        }
        Ok(account)
    }

    pub fn grant_auditor(&mut self, name: &str, credential: &str) -> Result<Account> {
        let owner = self.owner()?;
        let auditor = Account {
            company_id: owner.company_id.clone(),
            user_id: Uuid::new_v4().to_string(),
            display_name: required(name, 120, "Enter an auditor name of up to 120 bytes.")?.into(),
            role: "auditor".into(),
        };
        let hash = hash_credential(credential, true)?;
        let stamp = now();
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        insert_account(&tx, &auditor, &hash, &stamp, &self.device_id)?;
        append_audit(
            &tx,
            &owner,
            &stamp,
            &self.device_id,
            AuditChange {
                action: "create",
                entity_type: "company_user",
                entity_id: &auditor.user_id,
                old: None,
                new: Some(json!(auditor)),
                reason: None,
            },
        )?;
        tx.commit()?;
        Ok(auditor)
    }

    pub fn filing_periods(&self) -> Result<Vec<FilingPeriod>> {
        let account = self.active_account()?;
        let mut query = self.db.prepare(
            "SELECT id, starts_on, gstr1_exported_at, gstr1_filed_at, locked_at, version
             FROM filing_periods WHERE company_id = ? ORDER BY starts_on DESC",
        )?;
        let rows = query.query_map([account.company_id], FilingPeriod::read)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn create_filing_period(&mut self, month: NaiveDate) -> Result<FilingPeriod> {
        let account = self.owner()?;
        period_month(month)?;
        let month = month.to_string();
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(period) = find_period(&tx, &account.company_id, &month)? {
            return Ok(period);
        }
        let id = Uuid::new_v4().to_string();
        let stamp = now();
        tx.execute(
            "INSERT INTO filing_periods (id, company_id, starts_on, created_at, updated_at, device_id)
             VALUES (?1, ?2, ?3, ?4, ?4, ?5)",
            params![id, account.company_id, month, stamp, self.device_id],
        )?;
        let period = find_period(&tx, &account.company_id, &month)?.ok_or(Error::NoPeriod)?;
        append_audit(
            &tx,
            &account,
            &stamp,
            &self.device_id,
            AuditChange {
                action: "create",
                entity_type: "filing_period",
                entity_id: &id,
                old: None,
                new: Some(json!(period)),
                reason: None,
            },
        )?;
        tx.commit()?;
        Ok(period)
    }

    pub fn mark_period_filed(&mut self, month: NaiveDate) -> Result<FilingPeriod> {
        self.change_period_lock(month, None)
    }

    pub fn unlock_period(&mut self, month: NaiveDate, reason: &str) -> Result<FilingPeriod> {
        let reason = required(
            reason,
            1_000,
            "Enter a reason for unlocking this filing period.",
        )?;
        self.change_period_lock(month, Some(reason))
    }

    fn change_period_lock(
        &mut self,
        month: NaiveDate,
        unlock_reason: Option<&str>,
    ) -> Result<FilingPeriod> {
        let account = self.owner()?;
        period_month(month)?;
        let month = month.to_string();
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let before = find_period(&tx, &account.company_id, &month)?.ok_or(Error::NoPeriod)?;
        let stamp = now();
        let action = if unlock_reason.is_some() {
            if before.locked_at.is_none() {
                return Err(Error::Invalid("This filing period is already unlocked."));
            }
            tx.execute(
                "UPDATE filing_periods SET locked_at = NULL, version = version + 1,
                   updated_at = ?1, device_id = ?2 WHERE id = ?3",
                params![stamp, self.device_id, before.id],
            )?;
            "unlock"
        } else {
            if before.exported_at.is_none() {
                return Err(Error::Invalid(
                    "Generate a validated GSTR-1 export before marking the period filed.",
                ));
            }
            if before.locked_at.is_some() {
                return Ok(before);
            }
            tx.execute(
                "UPDATE filing_periods SET gstr1_filed_at = coalesce(gstr1_filed_at, ?1),
                   locked_at = ?1, version = version + 1, updated_at = ?1, device_id = ?2 WHERE id = ?3",
                params![stamp, self.device_id, before.id],
            )?;
            if before.filed_at.is_some() {
                "lock"
            } else {
                "file"
            }
        };
        let after = find_period(&tx, &account.company_id, &month)?.ok_or(Error::NoPeriod)?;
        append_audit(
            &tx,
            &account,
            &stamp,
            &self.device_id,
            AuditChange {
                action,
                entity_type: "filing_period",
                entity_id: &before.id,
                old: Some(json!(before)),
                new: Some(json!(after)),
                reason: unlock_reason,
            },
        )?;
        tx.commit()?;
        Ok(after)
    }

    pub fn audit_events(&self, limit: u32, offset: u32) -> Result<Vec<AuditEvent>> {
        let account = self.active_account()?;
        if !(1..=200).contains(&limit) {
            return Err(Error::Invalid(
                "Request between 1 and 200 audit events at a time.",
            ));
        }
        let mut query = self.db.prepare(
            "SELECT id, actor_user_id, action, entity_type, entity_id, old_values_json, new_values_json,
              reason, created_at, device_id FROM audit_events WHERE company_id = ?
             ORDER BY created_at DESC, id DESC LIMIT ? OFFSET ?",
        )?;
        let rows = query.query_map(params![account.company_id, limit, offset], AuditEvent::read)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

fn find_period(db: &Connection, company_id: &str, month: &str) -> Result<Option<FilingPeriod>> {
    Ok(db
        .query_row(
            "SELECT id, starts_on, gstr1_exported_at, gstr1_filed_at, locked_at, version
         FROM filing_periods WHERE company_id = ? AND starts_on = ?",
            params![company_id, month],
            FilingPeriod::read,
        )
        .optional()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> CompanySetup {
        serde_json::from_value(json!({
            "legalName": "Example Company", "stateCode": "27", "address": "Example address",
            "gstin": "27AAPFU0939F1ZV", "taxpayerType": "regular", "effectiveOn": "2017-07-01",
            "financialYearStartsOn": "2017-04-01", "ownerName": "Business owner",
            "ownerPassword": "test-company-password"
        }))
        .unwrap()
    }

    fn new_store() -> Store {
        Store::from_connection(Connection::open_in_memory().unwrap()).unwrap()
    }

    fn july_2017() -> NaiveDate {
        NaiveDate::from_ymd_opt(2017, 7, 1).unwrap()
    }

    fn signed_in_as(store: &mut Store, account: &Account, credential: &str) {
        store
            .sign_in(
                Uuid::parse_str(&account.company_id).unwrap(),
                Uuid::parse_str(&account.user_id).unwrap(),
                credential,
            )
            .unwrap();
    }

    #[test]
    fn upgrades_existing_database_and_keeps_device_identity_on_reopen() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(MIGRATIONS[0]).unwrap();
        db.pragma_update(None, "user_version", 1).unwrap();
        let original = migrate(&mut db).unwrap();
        assert!(Uuid::parse_str(&original).is_ok());
        assert_eq!(migrate(&mut db).unwrap(), original);
        db.pragma_update(None, "user_version", MIGRATIONS.len() + 1)
            .unwrap();
        assert!(matches!(migrate(&mut db), Err(Error::NewerDatabase)));
    }

    #[test]
    fn company_creation_validates_tax_identity_and_keeps_credentials_out_of_audit() {
        let mut store = new_store();
        let mut invalid = setup();
        invalid.gstin = Some("27AAPFU0939F1Z0".into());
        assert!(matches!(
            store.create_company(invalid),
            Err(Error::Invalid(_))
        ));
        assert!(store.companies().unwrap().is_empty());

        store.create_company(setup()).unwrap();
        let hash: String = store
            .db
            .query_row("SELECT credential_hash FROM company_users", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert!(hash.starts_with("$argon2id$"));
        for event in store.audit_events(20, 0).unwrap() {
            let values = event.new_values_json.unwrap();
            assert!(!values.contains("test-company-password"));
            assert!(!values.contains("$argon2id$"));
        }
        store.sign_out();
        assert!(matches!(
            store.create_company(setup()),
            Err(Error::OwnerRequired)
        ));
    }

    #[test]
    fn auditor_can_review_its_company_but_cannot_make_changes() {
        let mut store = new_store();
        store.create_company(setup()).unwrap();
        let first_period = store.create_filing_period(july_2017()).unwrap();
        let auditor = store.grant_auditor("Company auditor", "654321").unwrap();
        let other_owner = store.create_company(setup()).unwrap();
        store.create_filing_period(july_2017()).unwrap();

        assert!(matches!(
            store.sign_in(
                Uuid::parse_str(&other_owner.company_id).unwrap(),
                Uuid::parse_str(&auditor.user_id).unwrap(),
                "654321"
            ),
            Err(Error::InvalidCredential)
        ));
        assert!(matches!(store.audit_events(20, 0), Err(Error::SignedOut)));
        signed_in_as(&mut store, &auditor, "654321");
        let periods = store.filing_periods().unwrap();
        assert_eq!(periods.len(), 1);
        assert_eq!(periods[0].id, first_period.id);
        assert!(store
            .audit_events(20, 0)
            .unwrap()
            .iter()
            .all(|event| event.actor_user_id != other_owner.user_id));
        assert!(matches!(
            store.create_filing_period(july_2017()),
            Err(Error::OwnerRequired)
        ));
        assert!(matches!(
            store.mark_period_filed(july_2017()),
            Err(Error::OwnerRequired)
        ));
        assert!(matches!(
            store.unlock_period(july_2017(), "Correction"),
            Err(Error::OwnerRequired)
        ));
        assert!(matches!(
            store.grant_auditor("Other auditor", "123456"),
            Err(Error::OwnerRequired)
        ));
        assert!(matches!(
            store.create_company(setup()),
            Err(Error::OwnerRequired)
        ));
    }

    #[test]
    fn period_lock_changes_and_audit_events_are_atomic() {
        let mut store = new_store();
        let owner = store.create_company(setup()).unwrap();
        let month = july_2017();
        let period = store.create_filing_period(month).unwrap();
        assert_eq!(period.id, store.create_filing_period(month).unwrap().id);
        assert!(store.mark_period_filed(month).is_err());
        store
            .db
            .execute(
                "UPDATE filing_periods SET gstr1_exported_at = ?1 WHERE id = ?2",
                params![now(), period.id],
            )
            .unwrap();
        let locked = store.mark_period_filed(month).unwrap();
        assert!(locked.locked_at.is_some());
        assert_eq!(
            store.mark_period_filed(month).unwrap().version,
            locked.version
        );
        assert!(store.unlock_period(month, " ").is_err());

        store
            .db
            .execute_batch(
                "CREATE TRIGGER fail_audit BEFORE INSERT ON audit_events
             WHEN NEW.action = 'unlock' BEGIN SELECT RAISE(ABORT, 'test failure'); END;",
            )
            .unwrap();
        assert!(store.unlock_period(month, "Historical correction").is_err());
        assert!(store.filing_periods().unwrap()[0].locked_at.is_some());
        store.db.execute_batch("DROP TRIGGER fail_audit;").unwrap();

        let unlocked = store
            .unlock_period(month, " Historical correction ")
            .unwrap();
        assert!(unlocked.locked_at.is_none());
        assert_eq!(unlocked.filed_at, locked.filed_at);
        let event = store
            .audit_events(20, 0)
            .unwrap()
            .into_iter()
            .find(|event| event.action == "unlock")
            .unwrap();
        assert_eq!(event.reason.as_deref(), Some("Historical correction"));
        assert_eq!(event.actor_user_id, owner.user_id);
        assert_eq!(event.entity_id, period.id);
        assert!(event
            .old_values_json
            .unwrap()
            .contains(&locked.locked_at.unwrap()));
        assert!(event.new_values_json.unwrap().contains("\"lockedAt\":null"));
    }
}

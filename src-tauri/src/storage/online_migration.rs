use std::{fs, path::Path};

use rusqlite::{types::ValueRef, OpenFlags, OptionalExtension};
use sha2::{Digest, Sha256};

use super::{backup, Connection, Error, Result, Serialize, Store};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineMigrationReview {
    company_name: String,
    backup_created_at: String,
    verified_tables: usize,
    invoice_count: i64,
    invoice_total_paise: i64,
    latest_invoice_number: Option<String>,
    quotation_count: i64,
    products_with_stock: i64,
    stock_value_paise: i64,
    journal_line_count: i64,
    account_balances: Vec<AccountBalance>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AccountBalance {
    account_code: String,
    debit_paise: i64,
    credit_paise: i64,
}

impl Store {
    pub fn review_online_migration(&self) -> Result<OnlineMigrationReview> {
        // create_backup enforces owner access and refuses multi-company installations.
        rehearse_backup(&self.create_backup()?)
    }
}

/// Verify an isolated restore of a verified backup without writing to the original books.
pub fn rehearse_backup(bytes: &[u8]) -> Result<OnlineMigrationReview> {
    let (source, info) = backup::unpack(bytes)?;
    let mut restored = Connection::open_in_memory()?;
    restored.pragma_update(None, "trusted_schema", false)?;
    backup::copy_database(&source, &mut restored)?;
    review_copy(&source, &restored, info)
}

/// Publish a verified copy to a new file within the service's private data directory.
pub fn stage_backup(bytes: &[u8], target: &Path) -> Result<OnlineMigrationReview> {
    let (source, info) = backup::unpack(bytes)?;
    let pending = target.with_file_name(format!(".migration-{}.sqlite3", super::Uuid::new_v4()));
    let failure = || Error::Invalid("Could not stage the books in a new private database file.");
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    drop(options.open(&pending).map_err(|_| failure())?);
    let result = (|| {
        let mut target_db =
            Connection::open_with_flags(&pending, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        target_db.pragma_update(None, "trusted_schema", false)?;
        backup::copy_database(&source, &mut target_db)?;
        drop(target_db);
        fs::OpenOptions::new()
            .write(true)
            .open(&pending)
            .and_then(|file| file.sync_all())
            .map_err(|_| failure())?;
        let reopened = Connection::open_with_flags(&pending, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        reopened.pragma_update(None, "trusted_schema", false)?;
        let review = review_copy(&source, &reopened, info)?;
        drop(reopened);
        fs::hard_link(&pending, target).map_err(|_| failure())?;
        Ok(review)
    })();
    let _ = fs::remove_file(pending);
    result
}

fn review_copy(
    source: &Connection,
    restored: &Connection,
    info: backup::BackupInfo,
) -> Result<OnlineMigrationReview> {
    let verified_tables = verify_restored_books(source, restored)?;

    let (invoice_count, invoice_total_paise) = restored.query_row(
        "SELECT count(*), coalesce(sum(total_paise),0) FROM sales_invoices WHERE deleted_at IS NULL",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let latest_invoice_number = restored
        .query_row(
            "SELECT invoice_number FROM sales_invoices WHERE deleted_at IS NULL
         ORDER BY invoice_date DESC,created_at DESC,id DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    let quotation_count =
        restored.query_row("SELECT count(*) FROM quotations", [], |row| row.get(0))?;
    let (products_with_stock, stock_value_paise) = restored.query_row(
        "SELECT count(DISTINCT product_id), coalesce(sum(remaining_value_paise),0)
         FROM stock_lots WHERE deleted_at IS NULL AND remaining_milli > 0",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let journal_line_count = restored.query_row(
        "SELECT count(*) FROM journal_lines WHERE deleted_at IS NULL",
        [],
        |row| row.get(0),
    )?;
    let mut balances = restored.prepare(
        "SELECT account_code,sum(debit_paise),sum(credit_paise) FROM journal_lines
         WHERE deleted_at IS NULL GROUP BY account_code ORDER BY account_code",
    )?;
    let account_balances = balances
        .query_map([], |row| {
            Ok(AccountBalance {
                account_code: row.get(0)?,
                debit_paise: row.get(1)?,
                credit_paise: row.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    Ok(OnlineMigrationReview {
        company_name: info.company_name,
        backup_created_at: info.created_at,
        verified_tables,
        invoice_count,
        invoice_total_paise,
        latest_invoice_number,
        quotation_count,
        products_with_stock,
        stock_value_paise,
        journal_line_count,
        account_balances,
    })
}

fn verify_restored_books(source: &Connection, restored: &Connection) -> Result<usize> {
    let schema = backup::schema(source)?;
    if schema != backup::schema(restored)? {
        return Err(Error::Invalid(
            "The restored copy has a different database schema.",
        ));
    }
    let mut verified = 0;
    for (_, table, _) in schema.iter().filter(|(kind, _, _)| kind == "table") {
        if table_digest(source, table)? != table_digest(restored, table)? {
            return Err(Error::Invalid(
                "The restored copy has records that differ from the backup.",
            ));
        }
        verified += 1;
    }
    Ok(verified)
}

fn table_digest(db: &Connection, table: &str) -> Result<(u64, [u8; 32])> {
    let quoted = format!("\"{}\"", table.replace('"', "\"\""));
    let query = format!("SELECT * FROM {quoted}");
    let columns = db.prepare(&query)?.column_count();
    let order = (1..=columns)
        .map(|column| column.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let mut statement = db.prepare(&format!("{query} ORDER BY {order}"))?;
    let mut rows = statement.query([])?;
    let mut digest = Sha256::new();
    let mut count = 0;
    while let Some(row) = rows.next()? {
        count += 1;
        for column in 0..columns {
            let field = row.get_ref(column)?;
            match field {
                ValueRef::Null => digest.update([0]),
                ValueRef::Integer(value) => {
                    digest.update([1]);
                    digest.update(value.to_le_bytes());
                }
                ValueRef::Real(value) => {
                    digest.update([2]);
                    digest.update(value.to_bits().to_le_bytes());
                }
                ValueRef::Text(value) | ValueRef::Blob(value) => {
                    digest.update([if matches!(field, ValueRef::Text(_)) {
                        3
                    } else {
                        4
                    }]);
                    digest.update((value.len() as u64).to_le_bytes());
                    digest.update(value);
                }
            }
        }
    }
    Ok((count, digest.finalize().into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parity_detects_changed_records_even_when_row_counts_match() -> Result<()> {
        let source = Connection::open_in_memory()?;
        source.execute_batch("CREATE TABLE ledger (id INTEGER PRIMARY KEY, balance INTEGER); INSERT INTO ledger VALUES (1, 200), (2, 300);")?;
        let mut copy = Connection::open_in_memory()?;
        backup::copy_database(&source, &mut copy)?;
        assert_eq!(verify_restored_books(&source, &copy)?, 1);
        copy.execute_batch("UPDATE ledger SET balance = CASE id WHEN 1 THEN 300 ELSE 200 END")?;
        assert!(verify_restored_books(&source, &copy).is_err());
        Ok(())
    }

    #[test]
    fn migration_requires_owner_access_and_rejects_a_damaged_backup() -> Result<()> {
        use super::super::{json, Uuid};

        let mut store = Store::from_connection(Connection::open_in_memory()?)?;
        let owner = store.create_company(serde_json::from_value(json!({
            "legalName": "Migration fixture", "stateCode": "27", "address": "Example address",
            "taxpayerType": "unregistered", "effectiveOn": "2026-04-01", "financialYearStartsOn": "2026-04-01",
            "ownerName": "Owner", "ownerPassword": "migration-fixture-password"
        })).unwrap())?;
        assert!(store.review_online_migration()?.verified_tables > 0);
        let mut damaged = store.create_backup()?;
        *damaged.last_mut().unwrap() ^= 1;
        assert!(rehearse_backup(&damaged).is_err());

        let auditor = store.grant_auditor("Auditor", "test-auditor-password")?;
        store.sign_in(
            Uuid::parse_str(&owner.company_id).unwrap(),
            Uuid::parse_str(&auditor.user_id).unwrap(),
            "test-auditor-password",
        )?;
        assert!(matches!(
            store.review_online_migration(),
            Err(Error::OwnerRequired)
        ));
        store.sign_out();
        assert!(matches!(
            store.review_online_migration(),
            Err(Error::SignedOut)
        ));
        Ok(())
    }
}

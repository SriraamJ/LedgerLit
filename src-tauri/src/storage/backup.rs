use std::{
    fs,
    io::{ErrorKind, Write},
    path::PathBuf,
};

use rusqlite::{
    backup::{Backup, StepResult},
    OpenFlags, MAIN_DB,
};
use sha2::{Digest, Sha256};

use super::*;

const MAGIC: &[u8] = b"LedgerLit backup v1\n";
const DIGEST_LEN: usize = 32;
const TIMESTAMP_LEN: usize = 24;
pub const MAX_BACKUP_BYTES: usize = 64 * 1024 * 1024;
const INVALID_FILE: Error = Error::Invalid("This file is not a valid LedgerLit backup.");

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    pub(super) company_name: String,
    pub(super) company_id: String,
    pub(super) created_at: String,
    checksum: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupSchedule {
    enabled: bool,
    interval_days: u32,
    last_backup: Option<NaiveDate>,
    folder: String,
}

fn last_scheduled_backup(directory: &Path) -> Result<Option<NaiveDate>> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Error::Invalid("Scheduled backup folder could not be read.")),
    };
    Ok(entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            if !entry.file_type().ok()?.is_file() {
                return None;
            }
            entry
                .file_name()
                .to_str()?
                .strip_prefix("ledgerlit-scheduled-")?
                .strip_suffix(".ledgerlit-backup")?
                .parse::<NaiveDate>()
                .ok()
        })
        .max())
}

fn backup_schedule(db: &Connection, company: &str, directory: &Path) -> Result<BackupSchedule> {
    let (interval_days, enabled) = db
        .query_row(
            "SELECT interval_days,enabled FROM local_backup_schedule WHERE company_id=?1",
            [company],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .unwrap_or((1, false));
    Ok(BackupSchedule {
        enabled,
        interval_days,
        last_backup: last_scheduled_backup(directory)?,
        folder: directory.to_string_lossy().into_owned(),
    })
}

fn publish_scheduled_backup(directory: &Path, day: NaiveDate, bytes: &[u8]) -> Result<()> {
    let failure = || Error::Invalid("LedgerLit could not save the scheduled backup.");
    fs::create_dir_all(directory).map_err(|_| failure())?;
    let temp = directory.join(format!(".ledgerlit-{}.tmp", Uuid::new_v4()));
    let path = directory.join(format!("ledgerlit-scheduled-{day}.ledgerlit-backup"));
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        match fs::hard_link(&temp, path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
            Err(error) => Err(error),
        }
    })();
    let _ = fs::remove_file(temp);
    result.map_err(|_| failure())
}

pub(super) fn copy_database(source: &Connection, target: &mut Connection) -> Result<()> {
    match Backup::new(source, target)?.step(-1)? {
        StepResult::Done => Ok(()),
        _ => Err(Error::Invalid(
            "The books are busy. Close other LedgerLit windows and try again.",
        )),
    }
}

/// Called by the per-user Windows installer. Keeps the entire installation,
/// including every company, in a standalone SQLite database for offline recovery.
pub fn create_update_backup(directory: &Path) -> Result<Option<PathBuf>> {
    let database = directory.join("ledgerlit.sqlite3");
    match fs::symlink_metadata(&database) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Ok(metadata) if metadata.is_file() => {}
        _ => {
            return Err(Error::Invalid(
                "LedgerLit could not read the existing books.",
            ))
        }
    }

    let failure = || Error::Invalid("LedgerLit could not save the pre-update backup.");
    let source = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let folder = directory.join("update-backups");
    fs::create_dir_all(&folder).map_err(|_| failure())?;
    let name = format!(
        "ledgerlit-before-{}-{}-{}",
        env!("CARGO_PKG_VERSION"),
        chrono::Utc::now().format("%Y%m%d-%H%M%SZ"),
        Uuid::new_v4(),
    );
    let pending = folder.join(format!(".{name}.tmp"));
    let destination = folder.join(format!("{name}.sqlite3"));
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&pending)
        .map_err(|_| failure())?;
    drop(file);
    let result = (|| {
        let mut snapshot =
            Connection::open_with_flags(&pending, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        copy_database(&source, &mut snapshot)?;
        // A recovery copy must be self-contained even when the source uses WAL.
        let journal_mode: String =
            snapshot.query_row("PRAGMA journal_mode=DELETE", [], |row| row.get(0))?;
        if journal_mode != "delete" {
            return Err(failure());
        }
        drop(snapshot);
        fs::OpenOptions::new()
            .write(true)
            .open(&pending)
            .and_then(|file| file.sync_all())
            .map_err(|_| failure())?;

        let verified = Connection::open_with_flags(&pending, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        verified.pragma_update(None, "trusted_schema", false)?;
        let version: usize = verified.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let integrity: String =
            verified.query_row("PRAGMA integrity_check(1)", [], |row| row.get(0))?;
        let has_foreign_key_errors = verified
            .query_row("PRAGMA foreign_key_check", [], |_| Ok(()))
            .optional()?
            .is_some();
        let mut expected = Connection::open_in_memory()?;
        if integrity != "ok" || has_foreign_key_errors || !(1..=MIGRATIONS.len()).contains(&version)
        {
            return Err(Error::Invalid(
                "The pre-update backup failed its integrity checks.",
            ));
        }
        migrate_to(&mut expected, version)?;
        if schema(&verified)? != schema(&expected)? {
            return Err(Error::Invalid(
                "The pre-update backup has an unexpected database schema.",
            ));
        }
        drop(verified);
        fs::rename(&pending, &destination).map_err(|_| failure())?;
        Ok(Some(destination))
    })();
    if result.is_err() {
        let _ = fs::remove_file(pending);
    }
    result
}

fn pack(source: &Connection) -> Result<Vec<u8>> {
    let page_count: u64 = source.pragma_query_value(None, "page_count", |row| row.get(0))?;
    let page_size: u64 = source.pragma_query_value(None, "page_size", |row| row.get(0))?;
    if page_count.saturating_mul(page_size) > MAX_BACKUP_BYTES as u64 {
        return Err(Error::Invalid(
            "The database exceeds the 64 MiB limit of this backup workflow.",
        ));
    }
    let mut snapshot = Connection::open_in_memory()?;
    copy_database(source, &mut snapshot)?;
    let payload = snapshot.serialize(MAIN_DB)?;
    let timestamp = now();
    let size = MAGIC.len() + DIGEST_LEN + timestamp.len() + payload.len();
    if size > MAX_BACKUP_BYTES {
        return Err(Error::Invalid(
            "The database exceeds the 64 MiB limit of this backup workflow.",
        ));
    }
    let checksum = Sha256::new()
        .chain_update(timestamp.as_bytes())
        .chain_update(&*payload)
        .finalize();
    let mut backup = Vec::with_capacity(size);
    backup.extend_from_slice(MAGIC);
    backup.extend_from_slice(&checksum);
    backup.extend_from_slice(timestamp.as_bytes());
    backup.extend_from_slice(&payload);
    Ok(backup)
}

pub(super) fn schema(db: &Connection) -> Result<Vec<(String, String, String)>> {
    let mut query = db.prepare(
        "SELECT type,name,sql FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%' AND sql IS NOT NULL ORDER BY type,name",
    )?;
    let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn unpack(bytes: &[u8]) -> Result<(Connection, BackupInfo)> {
    if bytes.len() > MAX_BACKUP_BYTES {
        return Err(Error::Invalid("Select a LedgerLit backup of up to 64 MiB."));
    }
    let Some(rest) = bytes.strip_prefix(MAGIC) else {
        return Err(INVALID_FILE);
    };
    if rest.len() <= DIGEST_LEN + TIMESTAMP_LEN {
        return Err(INVALID_FILE);
    }
    let (checksum, content) = rest.split_at(DIGEST_LEN);
    let digest = Sha256::digest(content);
    if checksum != &digest[..] {
        return Err(Error::Invalid(
            "The backup checksum failed. Choose an intact copy.",
        ));
    }
    let (timestamp, payload) = content.split_at(TIMESTAMP_LEN);
    let timestamp = std::str::from_utf8(timestamp).map_err(|_| INVALID_FILE)?;
    if chrono::DateTime::parse_from_rfc3339(timestamp).is_err()
        || !payload.starts_with(b"SQLite format 3\0")
    {
        return Err(INVALID_FILE);
    }
    let mut source = Connection::open_in_memory()?;
    source.pragma_update(None, "trusted_schema", false)?;
    source.deserialize_read_exact(MAIN_DB, payload, payload.len(), false)?;
    let version: usize = source.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if !(8..=MIGRATIONS.len()).contains(&version) {
        return Err(Error::Invalid(
            "This backup was made with a different LedgerLit database version.",
        ));
    }
    let mut expected = Connection::open_in_memory()?;
    migrate_to(&mut expected, version)?;
    if schema(&source)? != schema(&expected)? {
        return Err(INVALID_FILE);
    }
    let integrity: String = source.query_row("PRAGMA integrity_check(1)", [], |row| row.get(0))?;
    let foreign_key_error = source
        .query_row("PRAGMA foreign_key_check", [], |_| Ok(()))
        .optional()?
        .is_some();
    if integrity != "ok" || foreign_key_error {
        return Err(Error::Invalid(
            "The backup database failed its integrity checks.",
        ));
    }
    let installations: i64 =
        source.query_row("SELECT count(*) FROM installation", [], |row| row.get(0))?;
    if installations != 1 {
        return Err(INVALID_FILE);
    }
    let count: i64 = source.query_row("SELECT count(*) FROM companies", [], |row| row.get(0))?;
    if count != 1 {
        return Err(Error::Invalid(
            "This backup must contain exactly one company.",
        ));
    }
    let (company_id, company_name) = source.query_row(
        "SELECT c.id,coalesce(c.trade_name,c.legal_name) FROM companies c JOIN company_users u ON u.company_id=c.id
         WHERE c.deleted_at IS NULL AND u.role='owner' AND u.deleted_at IS NULL",
        [], |row| Ok((row.get(0)?, row.get(1)?)),
    ).optional()?.ok_or(INVALID_FILE)?;
    if version < MIGRATIONS.len() {
        migrate(&mut source)?;
    }
    Ok((
        source,
        BackupInfo {
            company_name,
            company_id,
            created_at: timestamp.into(),
            checksum: format!("{digest:x}"),
        },
    ))
}

fn save_recovery(directory: &Path, bytes: &[u8]) -> Result<String> {
    let failure = || {
        Error::Invalid("LedgerLit could not save the recovery copy. Your current books were kept.")
    };
    fs::create_dir_all(directory).map_err(|_| failure())?;
    let path = directory.join(format!(
        "ledgerlit-recovery-{}.ledgerlit-backup",
        Uuid::new_v4()
    ));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|_| failure())?;
    if file.write_all(bytes).and_then(|_| file.sync_all()).is_err() {
        drop(file);
        let _ = fs::remove_file(&path);
        return Err(failure());
    }
    Ok(path.to_string_lossy().into_owned())
}

impl Store {
    pub fn scheduled_backup_status(&self, directory: &Path) -> Result<BackupSchedule> {
        let company = self.backup_company()?.ok_or(Error::Invalid(
            "Create a company before scheduling backups.",
        ))?;
        backup_schedule(&self.db, &company, &directory.join(&company))
    }

    pub fn set_backup_schedule(
        &mut self,
        directory: &Path,
        interval_days: u32,
        enabled: bool,
    ) -> Result<BackupSchedule> {
        if ![1, 7].contains(&interval_days) {
            return Err(Error::Invalid("Choose daily or weekly backups."));
        }
        let company = self.backup_company()?.ok_or(Error::Invalid(
            "Create a company before scheduling backups.",
        ))?;
        let folder = directory.join(&company);
        let account = self.owner()?;
        let before = backup_schedule(&self.db, &company, &folder)?;
        if before.enabled == enabled && before.interval_days == interval_days {
            return Ok(before);
        }
        let stamp = now();
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO local_backup_schedule(company_id,interval_days,enabled) VALUES(?1,?2,?3)
             ON CONFLICT(company_id) DO UPDATE SET interval_days=excluded.interval_days,enabled=excluded.enabled",
            params![company,interval_days,enabled],
        )?;
        let after = backup_schedule(&tx, &company, &folder)?;
        append_audit(
            &tx,
            &account,
            &stamp,
            &self.device_id,
            AuditChange {
                action: "update",
                entity_type: "backup_schedule",
                entity_id: &company,
                old: Some(json!({"enabled":before.enabled,"intervalDays":before.interval_days})),
                new: Some(json!({"enabled":enabled,"intervalDays":interval_days})),
                reason: None,
            },
        )?;
        tx.commit()?;
        Ok(after)
    }

    pub fn run_scheduled_backup(&self, directory: &Path, day: NaiveDate) -> Result<bool> {
        let company: Option<String> = self.db.query_row(
            "SELECT s.company_id FROM local_backup_schedule s JOIN companies c ON c.id=s.company_id
             WHERE s.enabled=1 AND c.deleted_at IS NULL AND (SELECT count(*) FROM companies)=1",
            [], |row| row.get(0),
        ).optional()?;
        let Some(company) = company else {
            return Ok(false);
        };
        let path = directory.join(&company);
        let schedule = backup_schedule(&self.db, &company, &path)?;
        if schedule.last_backup.is_some_and(|last| {
            day.signed_duration_since(last).num_days() < i64::from(schedule.interval_days)
        }) {
            return Ok(false);
        }
        let bytes = pack(&self.db)?;
        let (_, info) = unpack(&bytes)?;
        check_company(Some(&company), &info)?;
        publish_scheduled_backup(&path, day, &bytes)?;
        Ok(true)
    }

    fn backup_company(&self) -> Result<Option<String>> {
        let count: i64 = self
            .db
            .query_row("SELECT count(*) FROM companies", [], |row| row.get(0))?;
        match count {
            0 => Ok(None),
            1 => Ok(Some(self.owner()?.company_id)),
            _ => Err(Error::Invalid("This installation has multiple companies. A full database backup or restore needs authorization from every company owner.")),
        }
    }

    pub fn create_backup(&self) -> Result<Vec<u8>> {
        let company = self
            .backup_company()?
            .ok_or(Error::Invalid("Create a company before making a backup."))?;
        let backup = pack(&self.db)?;
        let (_, info) = unpack(&backup)?;
        check_company(Some(&company), &info)?;
        Ok(backup)
    }

    pub fn inspect_backup(&self, bytes: &[u8]) -> Result<BackupInfo> {
        let current_company = self.backup_company()?;
        let (_, info) = unpack(bytes)?;
        check_company(current_company.as_deref(), &info)?;
        Ok(info)
    }

    pub fn restore_backup(
        &mut self,
        bytes: &[u8],
        checksum: &str,
        recovery_directory: &Path,
    ) -> Result<Option<String>> {
        let (source, info) = unpack(bytes)?;
        if checksum != info.checksum {
            return Err(Error::Invalid(
                "The selected backup changed. Review it again before restoring.",
            ));
        }
        // Hold the file lock through both recovery and replacement, including against another app window.
        self.db.pragma_update(None, "locking_mode", "EXCLUSIVE")?;
        let restored = (|| {
            self.db.execute_batch("BEGIN EXCLUSIVE; COMMIT;")?;
            let company = self.backup_company()?;
            check_company(company.as_deref(), &info)?;
            let recovery = if company.is_some() {
                Some(save_recovery(recovery_directory, &pack(&self.db)?)?)
            } else {
                None
            };
            // Preserve the local device identity while retaining historical device IDs in the restored records.
            source.execute(
                "UPDATE installation SET id=?1, device_id=?1, updated_at=?2",
                params![self.device_id, now()],
            )?;
            copy_database(&source, &mut self.db)?;
            self.sign_out();
            self.login_attempts.clear();
            Ok(recovery)
        })();
        let _ = self.db.pragma_update(None, "locking_mode", "NORMAL");
        // A read allows SQLite to release the exclusive lock after switching back to normal mode.
        let _ = self
            .db
            .query_row("SELECT count(*) FROM sqlite_schema", [], |row| {
                row.get::<_, i64>(0)
            });
        restored
    }
}

fn check_company(company: Option<&str>, info: &BackupInfo) -> Result<()> {
    if company.is_some_and(|id| id != info.company_id) {
        return Err(Error::Invalid("This backup belongs to a different company. Restore it on an empty LedgerLit installation."));
    }
    Ok(())
}

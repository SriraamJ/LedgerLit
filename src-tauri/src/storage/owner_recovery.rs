use super::*;
use rand_core::{OsRng, RngCore};
use std::fmt::Write as _;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnerSetup {
    account: Account,
    recovery_code: String,
}

struct RecoveryCode {
    display: String,
    hash: String,
}

impl RecoveryCode {
    fn generate() -> Result<Self> {
        let mut bytes = [0; 16];
        OsRng
            .try_fill_bytes(&mut bytes)
            .map_err(|_| Error::CredentialHash)?;
        let mut code = String::with_capacity(32);
        for byte in bytes {
            write!(&mut code, "{byte:02X}").expect("writing to a String cannot fail");
        }
        let hash = hash_credential(&code, false)?;
        let display = (0..32)
            .step_by(4)
            .map(|index| &code[index..index + 4])
            .collect::<Vec<_>>()
            .join("-");
        Ok(Self { display, hash })
    }

    fn verify(input: &str, hash: &str) -> bool {
        if input.len() > 96 {
            return false;
        }
        let code: String = input
            .chars()
            .filter(|c| *c != '-' && !c.is_ascii_whitespace())
            .map(|c| c.to_ascii_uppercase())
            .collect();
        code.len() == 32
            && code.bytes().all(|c| c.is_ascii_hexdigit())
            && verify_credential(&code, hash)
    }
}

impl Store {
    pub fn create_company_with_recovery(&mut self, input: CompanySetup) -> Result<OwnerSetup> {
        let recovery = RecoveryCode::generate()?;
        let account = self.create_company_inner(input, Some(&recovery.hash))?;
        Ok(OwnerSetup {
            account,
            recovery_code: recovery.display,
        })
    }

    pub fn owner_recovery_configured(&self) -> Result<bool> {
        let owner = self.owner()?;
        Ok(self.db.query_row(
            "SELECT owner_recovery_hash IS NOT NULL FROM company_users WHERE id=?1 AND company_id=?2 AND role='owner'",
            params![owner.user_id, owner.company_id],
            |row| row.get(0),
        )?)
    }

    pub fn replace_owner_recovery_code(&mut self, password: &str) -> Result<String> {
        let owner = self.owner()?;
        let attempts_key = format!("recovery-setup:{}", owner.user_id);
        let attempts = self.login_attempts.entry(attempts_key.clone()).or_default();
        attempts.check()?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let hash: String = tx.query_row(
            "SELECT credential_hash FROM company_users WHERE id=?1 AND company_id=?2 AND role='owner' AND deleted_at IS NULL",
            params![owner.user_id, owner.company_id],
            |row| row.get(0),
        )?;
        if !verify_credential(password, &hash) {
            attempts.record_failure();
            return Err(Error::InvalidCredential);
        }

        let recovery = RecoveryCode::generate()?;
        let stamp = now();
        tx.execute(
            "UPDATE company_users SET owner_recovery_hash=?1,updated_at=?2,device_id=?3,version=version+1
             WHERE id=?4 AND company_id=?5 AND role='owner' AND deleted_at IS NULL",
            params![recovery.hash, stamp, self.device_id, owner.user_id, owner.company_id],
        )?;
        audit_recovery(
            &tx,
            &owner,
            &stamp,
            &self.device_id,
            "Owner recovery code generated",
        )?;
        tx.commit()?;
        self.login_attempts.remove(&attempts_key);
        Ok(recovery.display)
    }

    pub fn reset_owner_password(
        &mut self,
        company: Uuid,
        code: &str,
        password: &str,
    ) -> Result<String> {
        if self.signed_in.is_some() {
            return Err(Error::Invalid(
                "Sign out before recovering an owner password.",
            ));
        }
        let company_id = company.to_string();
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (owner, recovery_hash) = tx.query_row(
            "SELECT u.id,u.display_name,u.owner_recovery_hash FROM company_users u
             JOIN companies c ON c.id=u.company_id
             WHERE u.company_id=?1 AND u.role='owner' AND u.deleted_at IS NULL AND c.deleted_at IS NULL",
            [&company_id],
            |row| Ok((Account {
                user_id: row.get(0)?, company_id: company_id.clone(),
                display_name: row.get(1)?, role: "owner".into(),
            }, row.get::<_, Option<String>>(2)?)),
        ).optional()?.ok_or(Error::Invalid("Select a company to recover."))?;
        let recovery_hash = recovery_hash.ok_or(Error::Invalid(
            "This company has no owner recovery code set up.",
        ))?;
        let attempts_key = format!("recovery:{}", owner.user_id);
        let attempts = self.login_attempts.entry(attempts_key.clone()).or_default();
        attempts.check()?;
        if !RecoveryCode::verify(code, &recovery_hash) {
            attempts.record_failure();
            return Err(Error::Invalid(
                "The recovery code is incorrect or has already been used.",
            ));
        }
        let credential_hash = hash_credential(password, false)?;
        let replacement = RecoveryCode::generate()?;
        let stamp = now();
        tx.execute(
            "UPDATE company_users SET credential_hash=?1,owner_recovery_hash=?2,updated_at=?3,device_id=?4,version=version+1
             WHERE id=?5 AND company_id=?6 AND role='owner' AND deleted_at IS NULL",
            params![credential_hash, replacement.hash, stamp, self.device_id, owner.user_id, owner.company_id],
        )?;
        audit_recovery(
            &tx,
            &owner,
            &stamp,
            &self.device_id,
            "Owner password reset using recovery code",
        )?;
        tx.commit()?;
        self.login_attempts.remove(&attempts_key);
        self.login_attempts.remove(&owner.user_id);
        self.login_attempts
            .remove(&format!("recovery-setup:{}", owner.user_id));
        Ok(replacement.display)
    }
}

fn audit_recovery(
    tx: &Transaction<'_>,
    owner: &Account,
    stamp: &str,
    device: &str,
    reason: &str,
) -> Result<()> {
    append_audit(
        tx,
        owner,
        stamp,
        device,
        AuditChange {
            action: "update",
            entity_type: "company_user",
            entity_id: &owner.user_id,
            old: None,
            new: None,
            reason: Some(reason),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> CompanySetup {
        serde_json::from_value(json!({
            "legalName": "Recovery test company",
            "stateCode": "33",
            "address": "Local test",
            "taxpayerType": "unregistered",
            "effectiveOn": "2026-04-01",
            "financialYearStartsOn": "2026-04-01",
            "ownerName": "Test Owner",
            "ownerPassword": "original owner password"
        }))
        .unwrap()
    }

    #[test]
    fn recovery_consumes_the_code_and_preserves_company_records() {
        let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
        let created = store.create_company_with_recovery(setup()).unwrap();
        let company = created.account.company_id.parse().unwrap();
        let owner = created.account.user_id.parse().unwrap();
        let code = created.recovery_code.to_lowercase().replace('-', " ");
        assert!(store.owner_recovery_configured().unwrap());
        assert!(store
            .reset_owner_password(company, &code, "new owner password")
            .is_err());
        let hash: String = store
            .db
            .query_row(
                "SELECT owner_recovery_hash FROM company_users WHERE id=?1",
                [&created.account.user_id],
                |row| row.get(0),
            )
            .unwrap();
        assert!(hash.starts_with("$argon2id$"));
        store.sign_out();
        assert!(store.reset_owner_password(company, &code, "short").is_err());
        store
            .db
            .execute_batch(
                "CREATE TRIGGER test_fail_recovery BEFORE INSERT ON audit_events
            BEGIN SELECT RAISE(ABORT,'test rollback'); END;",
            )
            .unwrap();
        assert!(store
            .reset_owner_password(company, &code, "new owner password")
            .is_err());
        store
            .db
            .execute_batch("DROP TRIGGER test_fail_recovery")
            .unwrap();
        let replacement = store
            .reset_owner_password(company, &code, "new owner password")
            .unwrap();
        assert_ne!(replacement, created.recovery_code);
        assert!(store.active_account().is_err());
        assert!(store
            .reset_owner_password(company, &code, "another password")
            .is_err());
        assert!(store
            .sign_in(company, owner, "original owner password")
            .is_err());
        assert!(store.sign_in(company, owner, "new owner password").is_ok());
        let workspace = json!(store.workspace().unwrap());
        assert_eq!(workspace["name"], "Recovery test company");
        let audit: String = store.db.query_row(
            "SELECT json_object('reason',reason,'old',old_values_json,'new',new_values_json) FROM audit_events
             WHERE reason='Owner password reset using recovery code'", [], |row| row.get(0),
        ).unwrap();
        assert!(!audit.contains(&replacement));
        assert!(!audit.contains("new owner password"));
    }

    #[test]
    fn existing_owner_can_configure_and_rotate_recovery_but_auditor_cannot() {
        let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
        let owner = store.create_company(setup()).unwrap();
        let company = owner.company_id.parse().unwrap();
        assert!(!store.owner_recovery_configured().unwrap());
        assert!(store
            .replace_owner_recovery_code("incorrect password")
            .is_err());
        let first = store
            .replace_owner_recovery_code("original owner password")
            .unwrap();
        let second = store
            .replace_owner_recovery_code("original owner password")
            .unwrap();
        let auditor = store.grant_auditor("Test auditor", "654321").unwrap();
        store
            .sign_in(company, auditor.user_id.parse().unwrap(), "654321")
            .unwrap();
        assert!(matches!(
            store.replace_owner_recovery_code("654321"),
            Err(Error::OwnerRequired)
        ));
        store.sign_out();
        assert!(store
            .reset_owner_password(company, &first, "new owner password")
            .is_err());
        for _ in 0..4 {
            assert!(store
                .reset_owner_password(company, "incorrect", "new owner password")
                .is_err());
        }
        assert!(matches!(
            store.reset_owner_password(company, &second, "new owner password"),
            Err(Error::SignInCooldown)
        ));
        assert!(store
            .sign_in(
                company,
                owner.user_id.parse().unwrap(),
                "original owner password"
            )
            .is_ok());
    }
}

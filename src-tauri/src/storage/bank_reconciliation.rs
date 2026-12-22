use std::collections::{HashMap, HashSet};

use super::{reports::MoneyAccount, *};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StatementInput {
    date: NaiveDate,
    description: String,
    reference: String,
    amount_paise: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StatementLine {
    id: String,
    date: String,
    description: String,
    reference: String,
    amount_paise: i64,
    match_id: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BankLine {
    id: String,
    date: String,
    description: String,
    amount_paise: i64,
    matched: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankReconciliation {
    statement: Vec<StatementLine>,
    book: Vec<BankLine>,
    statement_net_paise: i64,
    book_net_paise: i64,
    book_closing_paise: i64,
}

fn end_of_month(month: NaiveDate) -> Result<NaiveDate> {
    period_month(month)?;
    month
        .checked_add_months(chrono::Months::new(1))
        .and_then(|next| next.pred_opt())
        .ok_or(Error::Invalid("Choose an earlier reporting month."))
}

impl Store {
    pub fn import_bank_statement(
        &mut self,
        month: NaiveDate,
        rows: Vec<StatementInput>,
    ) -> Result<usize> {
        let owner = self.owner()?;
        let through = end_of_month(month)?;
        if rows.is_empty() || rows.len() > 5_000 {
            return Err(Error::Invalid(
                "Import between 1 and 5,000 bank entries at a time.",
            ));
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut occurrences = HashMap::new();
        let mut inserted = 0;
        for row in rows {
            if !(month..=through).contains(&row.date) {
                return Err(Error::Invalid(
                    "Every statement entry must be in the selected month.",
                ));
            }
            if row.amount_paise == 0 || row.amount_paise.unsigned_abs() > 999_999_999_999 {
                return Err(Error::Invalid(
                    "Enter a nonzero statement amount within the supported range.",
                ));
            }
            let description = required(
                &row.description,
                250,
                "Enter a statement description of up to 250 bytes.",
            )?;
            let reference = row.reference.trim();
            if reference.len() > 120
                || reference.chars().any(char::is_control)
                || description.chars().any(char::is_control)
            {
                return Err(Error::Invalid(
                    "Bank statement descriptions and references cannot contain control characters.",
                ));
            }
            let occurrence = occurrences
                .entry((
                    row.date,
                    row.amount_paise,
                    description.to_owned(),
                    reference.to_owned(),
                ))
                .or_insert(0);
            *occurrence += 1;
            inserted += tx.execute(
                "INSERT INTO bank_statement_lines(company_id,id,posting_date,amount_paise,description,reference,occurrence)
                 VALUES(?1,?2,?3,?4,?5,?6,?7)
                 ON CONFLICT(company_id,posting_date,amount_paise,description,reference,occurrence) DO NOTHING",
                params![owner.company_id,Uuid::new_v4().to_string(),row.date.to_string(),row.amount_paise,description,reference,*occurrence],
            )?;
        }
        if inserted > 0 {
            append_audit(
                &tx,
                &owner,
                &now(),
                &self.device_id,
                AuditChange {
                    action: "create",
                    entity_type: "bank_statement",
                    entity_id: &month.to_string(),
                    old: None,
                    new: Some(json!({"importedEntries":inserted})),
                    reason: None,
                },
            )?;
        }
        tx.commit()?;
        Ok(inserted)
    }

    pub fn bank_reconciliation(&self, month: NaiveDate) -> Result<BankReconciliation> {
        let account = self.active_account()?;
        let through = end_of_month(month)?;
        let mut statement_query = self.db.prepare(
            "SELECT s.id,s.posting_date,s.description,s.reference,s.amount_paise,m.journal_id
             FROM bank_statement_lines s LEFT JOIN bank_matches m
             ON m.company_id=s.company_id AND m.statement_id=s.id
             WHERE s.company_id=?1 AND s.posting_date BETWEEN ?2 AND ?3
             ORDER BY s.posting_date,s.id",
        )?;
        let statement = statement_query
            .query_map(
                params![account.company_id, month.to_string(), through.to_string()],
                |r| {
                    Ok(StatementLine {
                        id: r.get(0)?,
                        date: r.get(1)?,
                        description: r.get(2)?,
                        reference: r.get(3)?,
                        amount_paise: r.get(4)?,
                        match_id: r.get(5)?,
                    })
                },
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let ledger = self.money_book_export(MoneyAccount::Bank, month, through)?;
        let mut matched_query = self.db.prepare(
            "SELECT m.journal_id FROM bank_matches m JOIN journal_lines j ON j.company_id=m.company_id AND j.id=m.journal_id
             WHERE m.company_id=?1 AND j.posting_date BETWEEN ?2 AND ?3",
        )?;
        let matched = matched_query
            .query_map(
                params![account.company_id, month.to_string(), through.to_string()],
                |r| r.get::<_, String>(0),
            )?
            .collect::<rusqlite::Result<HashSet<_>>>()?;
        Ok(BankReconciliation {
            statement_net_paise: statement
                .iter()
                .try_fold(0i64, |sum, row| sum.checked_add(row.amount_paise))
                .ok_or(Error::Invalid(
                    "The statement total is outside the supported range.",
                ))?,
            book_net_paise: ledger.receipts_paise - ledger.payments_paise,
            book_closing_paise: ledger.closing_paise,
            book: ledger
                .rows
                .into_iter()
                .map(|row| BankLine {
                    matched: matched.contains(&row.journal_line_id),
                    id: row.journal_line_id,
                    date: row.posting_date,
                    description: row
                        .reference
                        .unwrap_or_else(|| row.source_type.replace('_', " ")),
                    amount_paise: row.receipts_paise - row.payments_paise,
                })
                .collect(),
            statement,
        })
    }

    pub fn set_bank_match(&mut self, statement_id: Uuid, journal_id: Option<Uuid>) -> Result<()> {
        let owner = self.owner()?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let statement = statement_id.to_string();
        let amount: i64 = tx
            .query_row(
                "SELECT amount_paise FROM bank_statement_lines WHERE company_id=?1 AND id=?2",
                params![owner.company_id, statement],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(Error::Invalid(
                "Select a statement entry from this company.",
            ))?;
        let prior = tx
            .query_row(
                "SELECT journal_id FROM bank_matches WHERE company_id=?1 AND statement_id=?2",
                params![owner.company_id, statement],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        let new = journal_id.map(|id| id.to_string());
        if prior == new {
            return Ok(());
        }
        if let Some(journal) = &new {
            let candidate = tx.query_row(
                "SELECT debit_paise-credit_paise FROM journal_lines WHERE company_id=?1 AND id=?2
                 AND account_code='bank' AND deleted_at IS NULL",
                params![owner.company_id,journal], |r| r.get::<_,i64>(0),
            ).optional()?;
            if candidate != Some(amount) {
                return Err(Error::Invalid(
                    "Select a bank book entry with the same amount and direction.",
                ));
            }
            let in_use: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM bank_matches WHERE company_id=?1 AND journal_id=?2)",
                params![owner.company_id, journal],
                |r| r.get(0),
            )?;
            if prior.is_some() || in_use {
                return Err(Error::Invalid(
                    "This statement or bank book entry is already matched.",
                ));
            }
            tx.execute(
                "INSERT INTO bank_matches(company_id,statement_id,journal_id) VALUES(?1,?2,?3)",
                params![owner.company_id, statement, journal],
            )?;
        } else {
            tx.execute(
                "DELETE FROM bank_matches WHERE company_id=?1 AND statement_id=?2",
                params![owner.company_id, statement],
            )?;
        }
        append_audit(
            &tx,
            &owner,
            &now(),
            &self.device_id,
            AuditChange {
                action: "update",
                entity_type: "bank_reconciliation",
                entity_id: &statement,
                old: prior.map(|id| json!({"journalId":id})),
                new: new.map(|id| json!({"journalId":id})),
                reason: None,
            },
        )?;
        tx.commit()?;
        Ok(())
    }
}

use chrono::Months;
use sha2::{Digest, Sha256};

use super::*;
use crate::storage::reports::{journal_balances, value, AccountClass, DebitCredit};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FinancialYear {
    id: String,
    starts_on: NaiveDate,
    ends_before: NaiveDate,
    closed_at: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClosingRow {
    account_code: String,
    account_name: String,
    account_class: AccountClass,
    before_close: DebitCredit,
    entry: DebitCredit,
    next_opening: DebitCredit,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YearEndReview {
    year: FinancialYear,
    posting_date: NaiveDate,
    profit_or_loss_paise: i64,
    rows: Vec<ClosingRow>,
    token: String,
    reason: Option<String>,
}

fn read_year(row: &Row<'_>) -> rusqlite::Result<FinancialYear> {
    fn date(row: &Row<'_>, column: usize) -> rusqlite::Result<NaiveDate> {
        row.get::<_, String>(column)?.parse().map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                column,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })
    }
    Ok(FinancialYear {
        id: row.get(0)?,
        starts_on: date(row, 1)?,
        ends_before: date(row, 2)?,
        closed_at: row.get(3)?,
    })
}

fn close_row(
    code: String,
    name: String,
    class: AccountClass,
    balance: i128,
    entry: i128,
) -> Result<ClosingRow> {
    Ok(ClosingRow {
        account_code: code,
        account_name: name,
        account_class: class,
        before_close: DebitCredit::from_balance(balance)?,
        entry: DebitCredit::from_balance(entry)?,
        next_opening: DebitCredit::from_balance(balance + entry)?,
    })
}

fn preview(db: &Connection, company: &str, year_id: &str) -> Result<YearEndReview> {
    let (year, saved) = db
        .query_row(
            "SELECT id,starts_on,ends_before,closed_at,closing_review_json FROM financial_years
         WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL",
            params![company, year_id],
            |row| Ok((read_year(row)?, row.get::<_, Option<String>>(4)?)),
        )
        .optional()?
        .ok_or(Error::Invalid("Select a financial year from this company."))?;
    if let Some(saved) = saved {
        return serde_json::from_str(&saved)
            .map_err(|_| Error::Invalid("The saved year-end review could not be read."));
    }
    if year.closed_at.is_some() {
        return Err(Error::Invalid("This year was already closed."));
    }
    let earlier_open: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM financial_years
         WHERE company_id=?1 AND starts_on<?2 AND closed_at IS NULL AND deleted_at IS NULL)",
        params![company, year.starts_on.to_string()],
        |row| row.get(0),
    )?;
    if earlier_open {
        return Err(Error::Invalid("Close the earlier financial year first."));
    }
    let posting_date = year
        .ends_before
        .pred_opt()
        .ok_or(Error::Invalid("The year-end date is invalid."))?;
    let balances = journal_balances(db, company, year.starts_on, posting_date, true)?;
    if balances.iter().map(|balance| balance.opening).sum::<i128>() != 0
        || balances
            .iter()
            .map(|balance| balance.closing())
            .sum::<i128>()
            != 0
    {
        return Err(Error::Invalid(
            "The year-end trial balance must balance before closing.",
        ));
    }
    let mut rows = Vec::new();
    let mut retained_balance = 0;
    let mut profit = 0;
    for balance in balances {
        let closing = balance.closing();
        if balance.code == "retained_earnings" {
            retained_balance = closing;
            continue;
        }
        let temporary = matches!(
            balance.class,
            AccountClass::Revenue | AccountClass::CostOfSales | AccountClass::Expense
        );
        if temporary && balance.opening != 0 {
            return Err(Error::Invalid(
                "Review the prior year's revenue and expense balances before closing.",
            ));
        }
        if closing == 0 {
            continue;
        }
        let entry = if temporary { -closing } else { 0 };
        profit += entry;
        rows.push(close_row(
            balance.code,
            balance.name.into(),
            balance.class,
            closing,
            entry,
        )?);
    }
    if profit != 0 || retained_balance != 0 {
        rows.push(close_row(
            "retained_earnings".into(),
            "Retained earnings".into(),
            AccountClass::Equity,
            retained_balance,
            -profit,
        )?);
    }
    let mut review = YearEndReview {
        year,
        posting_date,
        profit_or_loss_paise: value(profit)?,
        rows,
        token: String::new(),
        reason: None,
    };
    let bytes = serde_json::to_vec(&review)
        .map_err(|_| Error::Invalid("The year-end review could not be prepared."))?;
    review.token = format!("{:x}", Sha256::digest(bytes));
    Ok(review)
}

impl Store {
    pub fn list_financial_years(&self) -> Result<Vec<FinancialYear>> {
        let company = self.active_account()?.company_id;
        let mut query = self.db.prepare(
            "SELECT id,starts_on,ends_before,closed_at FROM financial_years
             WHERE company_id=?1 AND deleted_at IS NULL ORDER BY starts_on DESC",
        )?;
        let years = query
            .query_map([company], read_year)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(years)
    }

    pub fn review_year_end(&self, year_id: Uuid) -> Result<YearEndReview> {
        let company = self.active_account()?.company_id;
        let tx = self.db.unchecked_transaction()?;
        let review = preview(&tx, &company, &year_id.to_string())?;
        tx.commit()?;
        Ok(review)
    }

    pub fn close_financial_year(&mut self, year_id: Uuid, token: &str, reason: &str) -> Result<()> {
        let reason = required(reason, 500, "Enter a closing reason of up to 500 bytes.")?;
        let p = self.begin_posting()?;
        let id = year_id.to_string();
        let mut review = preview(&p.tx, p.company(), &id)?;
        if review.token != token {
            return Err(Error::Invalid(
                "The year-end figures changed. Run the review again before closing.",
            ));
        }
        if review.year.closed_at.is_some() {
            return if review.reason.as_deref() == Some(reason) {
                Ok(())
            } else {
                Err(Error::Invalid(
                    "This year is already closed with a different reason.",
                ))
            };
        }
        let india = FixedOffset::east_opt(19_800).expect("valid India offset");
        if Utc::now().with_timezone(&india).date_naive() < review.year.ends_before {
            return Err(Error::Invalid(
                "Close the year after its last day has ended.",
            ));
        }
        let posting_date = review.posting_date.to_string();
        let source = Source {
            location: None,
            kind: "year_end_close",
            id: &id,
            date: &posting_date,
        };
        let entries: Vec<JournalEntry<'_>> = review
            .rows
            .iter()
            .map(|row| {
                (
                    row.account_code.as_str(),
                    None,
                    row.entry.debit_paise,
                    row.entry.credit_paise,
                )
            })
            .collect();
        p.journal(&source, &entries)?;
        let next_start = review.year.ends_before;
        let next_end = next_start
            .checked_add_months(Months::new(12))
            .ok_or(Error::Invalid(
                "The next financial year is outside the supported range.",
            ))?;
        let next_id = Uuid::new_v4().to_string();
        let next_start_text = next_start.to_string();
        let created = p.tx.execute(
            "INSERT INTO financial_years(id,company_id,starts_on,ends_before,created_at,updated_at,device_id)
             SELECT ?1,?2,?3,?4,?5,?5,?6 WHERE NOT EXISTS(
               SELECT 1 FROM financial_years WHERE company_id=?2 AND starts_on=?3 AND deleted_at IS NULL
             )",
            params![next_id, p.company(), next_start_text, next_end.to_string(), p.stamp, p.device],
        )?;
        if created == 1 {
            p.audit(
                "financial_year",
                &next_id,
                json!({"startsOn":next_start, "endsBefore":next_end}),
            )?;
        }
        review.year.closed_at = Some(p.stamp.clone());
        review.reason = Some(reason.into());
        let saved = json!(review);
        p.tx.execute(
            "UPDATE financial_years SET closed_at=?1, closing_review_json=?2,
             updated_at=?1, version=version+1, device_id=?3 WHERE company_id=?4 AND id=?5",
            params![p.stamp, saved.to_string(), p.device, p.company(), id],
        )?;
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "lock",
                entity_type: "year_end_close",
                entity_id: &id,
                old: None,
                new: Some(saved),
                reason: Some(reason),
            },
        )?;
        p.tx.commit()?;
        Ok(())
    }
}

use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReturnForm {
    Gstr1,
    Gstr3b,
}

impl ReturnForm {
    fn code(self) -> &'static str {
        match self {
            Self::Gstr1 => "gstr1",
            Self::Gstr3b => "gstr3b",
        }
    }
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FiledFigures {
    outward_tax_paise: i64,
    reverse_charge_paise: i64,
    net_itc_paise: i64,
    paid_cash_paise: i64,
    paid_itc_paise: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FilingRecordInput {
    month: NaiveDate,
    form: ReturnForm,
    reference: String,
    filed_on: NaiveDate,
    figures: Option<FiledFigures>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FiledReturn {
    reference: String,
    filed_on: String,
    figures: Option<FiledFigures>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GstFilingStatus {
    from: NaiveDate,
    filing_month: NaiveDate,
    locked_months: usize,
    months: usize,
    record: Option<FiledReturn>,
}

fn bounds(db: &Connection, company: &str, month: NaiveDate) -> Result<(NaiveDate, NaiveDate)> {
    period_month(month)?;
    if frequency_for(db, company, month)? == FilingFrequency::Quarterly {
        let start = quarter_start(month);
        Ok((
            start,
            start
                .checked_add_months(Months::new(2))
                .ok_or(Error::Invalid("Select a supported filing period."))?,
        ))
    } else {
        Ok((month, month))
    }
}

fn status(
    db: &Connection,
    company: &str,
    month: NaiveDate,
    form: ReturnForm,
) -> Result<GstFilingStatus> {
    let (from, filing_month) = bounds(db, company, month)?;
    let row: Option<(String, String, Option<String>)> = db.query_row(
        "SELECT reference,filed_on,figures_json FROM gst_filing_records WHERE company_id=?1 AND form=?2 AND filing_month=?3",
        params![company,form.code(),filing_month.to_string()], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?)),
    ).optional()?;
    let record = if let Some((reference, filed_on, figures)) = row {
        let figures = figures
            .map(|raw| serde_json::from_str(&raw))
            .transpose()
            .map_err(|_| Error::Invalid("The recorded filed amounts could not be read."))?;
        Some(FiledReturn {
            reference,
            filed_on,
            figures,
        })
    } else {
        None
    };
    let months = if from == filing_month { 1 } else { 3 };
    let locked_months = if filed_gstr1(db, company, &filing_month.to_string(), true)? {
        months
    } else {
        0
    };
    Ok(GstFilingStatus {
        from,
        filing_month,
        locked_months,
        months,
        record,
    })
}

pub(in crate::storage::sales) fn filed_gstr1(
    db: &Connection,
    company: &str,
    month: &str,
    locked_only: bool,
) -> Result<bool> {
    let version: usize = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version < 20 {
        return Ok(false);
    }
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM gst_filing_records WHERE company_id=?1 AND form='gstr1'
         AND ?2 BETWEEN period_start AND filing_month AND (?3=0 OR reopened_at IS NULL))",
        params![company, month, locked_only],
        |row| row.get(0),
    )?)
}

fn set_lock(p: &Posting<'_>, filing: &GstFilingStatus, reason: Option<&str>) -> Result<()> {
    let month = filing.filing_month.to_string();
    p.tx.execute(
        "UPDATE gst_filing_records SET reopened_at=?1 WHERE company_id=?2 AND form='gstr1' AND filing_month=?3",
        params![reason.map(|_| &p.stamp),p.company(),month],
    )?;
    append_audit(
        &p.tx,
        &p.owner,
        &p.stamp,
        p.device,
        AuditChange {
            action: if reason.is_some() { "unlock" } else { "lock" },
            entity_type: "gst_filing_record",
            entity_id: &month,
            old: None,
            new: Some(json!({"from":filing.from,"filingMonth":month,"locked":reason.is_none()})),
            reason,
        },
    )
}

impl Store {
    pub fn gst_filing_status(&self, month: NaiveDate, form: ReturnForm) -> Result<GstFilingStatus> {
        let account = self.active_account()?;
        status(&self.db, &account.company_id, month, form)
    }

    pub fn record_gst_filing(&mut self, input: FilingRecordInput) -> Result<GstFilingStatus> {
        let p = self.begin_posting()?;
        let filing = status(&p.tx, p.company(), input.month, input.form)?;
        let reference = required(
            &input.reference,
            120,
            "Enter the acknowledgement reference from the filed return.",
        )?;
        let today = Utc::now()
            .with_timezone(&FixedOffset::east_opt(19_800).unwrap())
            .date_naive();
        let next = filing
            .filing_month
            .checked_add_months(Months::new(1))
            .ok_or(Error::Invalid("Select a supported filing period."))?;
        if input.filed_on < next
            || input.filed_on > today
            || reference.chars().any(char::is_control)
        {
            return Err(Error::Invalid(
                "Check the acknowledgement and the filing date after the selected period.",
            ));
        }
        let regular: Option<String> = p.tx.query_row(
            "SELECT taxpayer_type FROM taxpayer_registrations WHERE company_id=?1 AND effective_on<?2
             AND deleted_at IS NULL ORDER BY effective_on DESC LIMIT 1",
            params![p.company(),next.to_string()],|row| row.get(0),
        ).optional()?;
        if regular.as_deref() != Some("regular") {
            return Err(Error::Invalid(
                "The selected period requires regular taxpayer status.",
            ));
        }
        match (&input.form, &input.figures) {
            (ReturnForm::Gstr1, None) => (),
            (ReturnForm::Gstr3b, Some(figures)) => {
                for value in [
                    figures.reverse_charge_paise,
                    figures.paid_cash_paise,
                    figures.paid_itc_paise,
                ] {
                    amount(i128::from(value))?;
                }
                amount(i128::from(figures.net_itc_paise).abs())?;
                amount(i128::from(figures.outward_tax_paise).abs())?;
            }
            _ => return Err(Error::Invalid("Enter the filed amounts for GSTR-3B only.")),
        }
        let month = filing.filing_month.to_string();
        let filed_on = input.filed_on.to_string();
        if let Some(existing) = &filing.record {
            if existing.reference != reference
                || existing.filed_on != filed_on
                || existing.figures != input.figures
            {
                return Err(Error::Invalid(
                    "A different filing record already exists for this period.",
                ));
            }
        } else {
            let added = p.tx.execute(
                "INSERT INTO gst_filing_records(company_id,form,period_start,filing_month,reference,reference_key,filed_on,figures_json)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(company_id,form,reference_key) DO NOTHING",
                params![p.company(),input.form.code(),filing.from.to_string(),month,reference,reference.to_ascii_uppercase(),filed_on,
                    input.figures.as_ref().map(|figures| json!(figures).to_string())],
            )?;
            if added == 0 {
                return Err(Error::Invalid(
                    "This acknowledgement is already recorded for another period.",
                ));
            }
            p.audit(
                "gst_filing_record",
                reference,
                json!({
                    "form":input.form.code(),"from":filing.from,"filingMonth":month,
                    "reference":reference,"filedOn":filed_on,"figures":input.figures,
                }),
            )?;
        }
        if input.form == ReturnForm::Gstr1 && filing.record.is_some() && filing.locked_months == 0 {
            set_lock(&p, &filing, None)?;
        }
        let result = status(&p.tx, p.company(), input.month, input.form)?;
        p.tx.commit()?;
        Ok(result)
    }

    pub fn reopen_gstr1(&mut self, month: NaiveDate, reason: &str) -> Result<GstFilingStatus> {
        let reason = required(
            reason,
            1000,
            "Enter a reason for reopening this filing period.",
        )?;
        let p = self.begin_posting()?;
        let before = status(&p.tx, p.company(), month, ReturnForm::Gstr1)?;
        if before.record.is_none() || before.locked_months == 0 {
            return Err(Error::Invalid(
                "There is no recorded locked GSTR-1 period to reopen.",
            ));
        }
        set_lock(&p, &before, Some(reason))?;
        let result = status(&p.tx, p.company(), month, ReturnForm::Gstr1)?;
        p.tx.commit()?;
        Ok(result)
    }
}

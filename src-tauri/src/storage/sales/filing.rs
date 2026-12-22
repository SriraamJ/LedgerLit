use std::{collections::HashSet, sync::LazyLock};

use super::*;
use chrono::{Datelike, Months};

mod preflight;
mod records;
mod rules;
pub use preflight::{Gstr3bReport, PreflightInput, PreflightReport};
pub(super) use records::filed_gstr1;
pub use records::{FilingRecordInput, GstFilingStatus, ReturnForm};

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FilingFrequency {
    Monthly,
    Quarterly,
}

fn quarter_start(month: NaiveDate) -> NaiveDate {
    month
        .checked_sub_months(Months::new(month.month0() % 3))
        .unwrap()
}

fn frequency_for(db: &Connection, company: &str, month: NaiveDate) -> Result<FilingFrequency> {
    let preference: Option<String> = db
        .query_row(
            "SELECT frequency FROM gstr1_filing_frequencies
         WHERE company_id=?1 AND quarter_start<=?2 ORDER BY quarter_start DESC LIMIT 1",
            params![company, quarter_start(month).to_string()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(if preference.as_deref() == Some("quarterly") {
        FilingFrequency::Quarterly
    } else {
        FilingFrequency::Monthly
    })
}

impl Store {
    pub fn gstr1_filing_frequency(&self, month: NaiveDate) -> Result<FilingFrequency> {
        period_month(month)?;
        frequency_for(&self.db, &self.active_account()?.company_id, month)
    }

    pub fn set_gstr1_filing_frequency(
        &mut self,
        month: NaiveDate,
        frequency: FilingFrequency,
    ) -> Result<()> {
        period_month(month)?;
        let quarter = quarter_start(month);
        let p = self.begin_posting()?;
        let previous = frequency_for(&p.tx, p.company(), month)?;
        if previous == frequency {
            return Ok(());
        }
        let code = match frequency {
            FilingFrequency::Monthly => "monthly",
            FilingFrequency::Quarterly => "quarterly",
        };
        let would_change_filed_period: bool = p.tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM gst_filing_records WHERE company_id=?1 AND filing_month>=?2
             AND filing_month < coalesce((SELECT min(quarter_start) FROM gstr1_filing_frequencies
               WHERE company_id=?1 AND quarter_start>?2),'9999-12-31'))",
            params![p.company(),quarter.to_string()], |row| row.get(0),
        )?;
        if would_change_filed_period {
            return Err(Error::Invalid(
                "This filing frequency change would affect a recorded GST return.",
            ));
        }
        p.tx.execute(
            "INSERT INTO gstr1_filing_frequencies(company_id,quarter_start,frequency) VALUES (?1,?2,?3)
             ON CONFLICT(company_id,quarter_start) DO UPDATE SET frequency=excluded.frequency",
            params![p.company(), quarter.to_string(), code],
        )?;
        p.audit(
            "gstr1_filing_frequency",
            p.company(),
            json!({
                "effectiveFrom": quarter, "previousFrequency": previous, "frequency": frequency
            }),
        )?;
        p.tx.commit()?;
        Ok(())
    }
}

#[derive(Deserialize)]
struct HsnSacMaster {
    hsn: HashSet<String>,
    sac: HashSet<String>,
}

static HSN_SAC: LazyLock<HsnSacMaster> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../reference/gst/hsn-sac.json"))
        .expect("the packaged HSN/SAC master is valid")
});
static GOODS_UQC: LazyLock<HashSet<String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../reference/gst/uqc-goods.json"))
        .expect("the packaged UQC master is valid")
});

fn known_hsn_sac(code: &str) -> bool {
    HSN_SAC.hsn.contains(code) || HSN_SAC.sac.contains(code)
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(super) struct Codes {
    pub(super) hsn_sac: Option<String>,
    pub(super) uqc: Option<String>,
}

pub(super) fn goods_codes<'a>(hsn: &'a str, uqc: &str) -> Result<(&'a str, String)> {
    let hsn = hsn.trim();
    let uqc = uqc.trim().to_ascii_uppercase();
    if hsn.len() < 4 || !HSN_SAC.hsn.contains(hsn) {
        return Err(Error::Invalid(
            "Select a goods HSN of at least four digits from the supplied master.",
        ));
    }
    if !GOODS_UQC.contains(&uqc) {
        return Err(Error::Invalid(
            "Select a goods UQC from the reference list.",
        ));
    }
    Ok((hsn, uqc))
}

pub(super) fn original_codes(
    db: &Connection,
    company: &str,
    invoice: &str,
    position: u32,
) -> Result<Option<Codes>> {
    Ok(db
        .query_row(
            "SELECT coalesce(c.hsn,CAST(json_extract(l.snapshot_json,'$.hsnSac') AS TEXT)),
                coalesce(c.uqc,CAST(json_extract(l.snapshot_json,'$.uqc') AS TEXT))
         FROM sales_lines l LEFT JOIN sales_line_filing_classifications c
           ON c.company_id=l.company_id AND c.sale_line_id=l.id AND c.revision=(
                SELECT max(r.revision) FROM sales_line_filing_classifications r
                WHERE r.company_id=l.company_id AND r.sale_line_id=l.id)
                 WHERE l.company_id=?1 AND l.invoice_id=?2 AND l.position=?3 AND l.deleted_at IS NULL
                   AND NOT EXISTS(SELECT 1 FROM sales_invoice_cancellations c
                     WHERE c.company_id=?1 AND c.invoice_id=?2)",
            params![company, invoice, position],
            |row| {
                Ok(Codes {
                    hsn_sac: row.get(0)?,
                    uqc: row.get(1)?,
                })
            },
        )
        .optional()?)
}

impl Store {
    pub fn set_product_filing_codes(&mut self, product: Uuid, hsn: &str, uqc: &str) -> Result<()> {
        let p = self.begin_posting()?;
        let (hsn, uqc) = goods_codes(hsn, uqc)?;
        let product = product.to_string();
        let previous = p.tx.query_row(
            "SELECT filing_hsn,filing_uqc FROM products WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL",
            params![p.company(), product], |row| Ok(Codes { hsn_sac: row.get(0)?, uqc: row.get(1)? }),
        ).optional()?.ok_or(Error::Invalid("Select a product from this company."))?;
        if previous.hsn_sac.as_deref() == Some(hsn) && previous.uqc.as_deref() == Some(uqc.as_str())
        {
            return Ok(());
        }
        p.tx.execute(
            "UPDATE products SET filing_hsn=?1,filing_uqc=?2,updated_at=?3,device_id=?4,version=version+1
             WHERE company_id=?5 AND id=?6",
            params![hsn, uqc, p.stamp, p.device, p.company(), product],
        )?;
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "update",
                entity_type: "product_filing_codes",
                entity_id: &product,
                old: Some(json!(previous)),
                new: Some(json!({"hsnSac": hsn, "uqc": uqc})),
                reason: None,
            },
        )?;
        p.tx.commit()?;
        Ok(())
    }

    pub fn record_invoice_line_filing_codes(
        &mut self,
        invoice: Uuid,
        position: u32,
        hsn: &str,
        uqc: &str,
        reason: &str,
    ) -> Result<()> {
        let p = self.begin_posting()?;
        let (hsn, uqc) = goods_codes(hsn, uqc)?;
        let reason = required(
            reason,
            1_000,
            "Enter a reason for the filing classification correction.",
        )?;
        let invoice = invoice.to_string();
        let (line, date): (String, String) =
            p.tx.query_row(
                "SELECT l.id,d.invoice_date FROM sales_lines l
             JOIN sales_invoices d ON d.company_id=l.company_id AND d.id=l.invoice_id
             WHERE l.company_id=?1 AND l.invoice_id=?2 AND l.position=?3
               AND l.deleted_at IS NULL AND d.deleted_at IS NULL",
                params![p.company(), invoice, position],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or(Error::Invalid("Select an invoice line from this company."))?;
        let day = date
            .parse()
            .map_err(|_| Error::Invalid("The original invoice date is invalid."))?;
        open_year(&p.tx, p.company(), day)?;
        let previous = original_codes(&p.tx, p.company(), &invoice, position)?;
        if previous.as_ref().is_some_and(|codes| {
            codes.hsn_sac.as_deref() == Some(hsn) && codes.uqc.as_deref() == Some(uqc.as_str())
        }) {
            return Ok(());
        }
        let id = Uuid::new_v4().to_string();
        p.tx.execute(
            "INSERT INTO sales_line_filing_classifications
             (id,company_id,sale_line_id,revision,hsn,uqc,reason,created_at,updated_at,device_id)
             VALUES (?1,?2,?3,(SELECT coalesce(max(revision),0)+1 FROM sales_line_filing_classifications
                  WHERE company_id=?2 AND sale_line_id=?3),?4,?5,?6,?7,?7,?8)",
            params![id, p.company(), line, hsn, uqc, reason, p.stamp, p.device],
        )?;
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "create",
                entity_type: "invoice_line_filing_codes",
                entity_id: &id,
                old: previous.as_ref().map(|codes| json!(codes)),
                new: Some(
                    json!({"invoiceId": invoice, "saleLineId": line, "hsnSac": hsn, "uqc": uqc}),
                ),
                reason: Some(reason),
            },
        )?;
        p.tx.commit()?;
        Ok(())
    }
}

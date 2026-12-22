use chrono::Days;

use super::{quotations::quotation_today, *};

const DEFAULT_LOOKAHEAD: u32 = 30;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExpiringBatch {
    purchase_line_id: String,
    product_name: String,
    uqc: Option<String>,
    supplier_batch_number: Option<String>,
    expiry_date: String,
    location_id: Option<String>,
    location_name: String,
    supplier_name: String,
    purchase_reference: String,
    on_hand_milli: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpiringStock {
    as_of: NaiveDate,
    through: NaiveDate,
    rows: Vec<ExpiringBatch>,
}

// Each annotated purchase line is one receipt batch. Transfers and returns
// retain that original identity, even when FIFO creates several child lots.
const ON_HAND: &str = "
    FROM supplier_stock_batches b
    JOIN stock_lots l ON l.company_id=b.company_id AND l.supplier_batch_line_id=b.purchase_line_id
    WHERE b.company_id=?1 AND b.expiry_date IS NOT NULL AND b.expiry_date<=?2
      AND l.supplier_batch_line_id IS NOT NULL AND l.remaining_milli>0 AND l.deleted_at IS NULL";

fn cutoff(today: NaiveDate, days: u32) -> Result<NaiveDate> {
    if days > 365 {
        return Err(Error::Invalid("Enter a lookahead from 0 to 365 days."));
    }
    today
        .checked_add_days(Days::new(u64::from(days)))
        .ok_or(Error::Invalid(
            "The expiry lookahead exceeds the supported date range.",
        ))
}

impl Store {
    pub fn expiry_alert_count(&self) -> Result<i64> {
        let user = self.active_account()?;
        let through = cutoff(quotation_today(), DEFAULT_LOOKAHEAD)?;
        Ok(self.db.query_row(
            &format!(
                "SELECT count(*) FROM (SELECT b.purchase_line_id,l.location_id {ON_HAND}
                  GROUP BY b.purchase_line_id,l.location_id)"
            ),
            params![user.company_id, through.to_string()],
            |row| row.get(0),
        )?)
    }

    pub fn expiring_stock(
        &self,
        warehouse: Option<String>,
        lookahead_days: Option<u32>,
    ) -> Result<ExpiringStock> {
        let account = self.active_account()?;
        let as_of = quotation_today();
        let through = cutoff(as_of, lookahead_days.unwrap_or(DEFAULT_LOOKAHEAD))?;
        let warehouse = warehouse.as_deref();
        if let Some(id) = warehouse.filter(|id| !id.is_empty()) {
            let exists: bool = self.db.query_row(
                "SELECT EXISTS(SELECT 1 FROM stock_locations WHERE company_id=?1 AND id=?2)",
                params![account.company_id, id],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(Error::Invalid("Select a warehouse from this company."));
            }
        }
        let mut query = self.db.prepare(&format!("
            WITH balances AS (
                SELECT b.purchase_line_id,b.supplier_batch_number,b.expiry_date,l.location_id,
                    sum(l.remaining_milli) on_hand
                {ON_HAND}
                AND (?3 IS NULL OR coalesce(l.location_id,'')=?3)
                GROUP BY b.purchase_line_id,l.location_id
            )
            SELECT a.purchase_line_id,p.name,p.filing_uqc,a.supplier_batch_number,a.expiry_date,
                a.location_id,coalesce(w.name,'Main'),s.name,
                coalesce(json_extract(i.snapshot_json,'$.supplierReference'),i.reference_key),a.on_hand
            FROM balances a
            JOIN purchase_lines pl ON pl.company_id=?1 AND pl.id=a.purchase_line_id
            JOIN products p ON p.company_id=pl.company_id AND p.id=pl.product_id
            JOIN purchase_bills i ON i.company_id=pl.company_id AND i.id=pl.bill_id
            JOIN suppliers s ON s.company_id=i.company_id AND s.id=i.supplier_id
            LEFT JOIN stock_locations w ON w.company_id=?1 AND w.id=a.location_id
            ORDER BY a.expiry_date,p.name COLLATE NOCASE,w.name,a.purchase_line_id"
        ))?;
        let rows = query
            .query_map(
                params![account.company_id, through.to_string(), warehouse],
                |r| {
                    Ok(ExpiringBatch {
                        purchase_line_id: r.get(0)?,
                        product_name: r.get(1)?,
                        uqc: r.get(2)?,
                        supplier_batch_number: r.get(3)?,
                        expiry_date: r.get(4)?,
                        location_id: r.get(5)?,
                        location_name: r.get(6)?,
                        supplier_name: r.get(7)?,
                        purchase_reference: r.get(8)?,
                        on_hand_milli: r.get(9)?,
                    })
                },
            )?
            .collect::<rusqlite::Result<_>>()?;
        Ok(ExpiringStock {
            as_of,
            through,
            rows,
        })
    }
}

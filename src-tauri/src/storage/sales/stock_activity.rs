use chrono::Days;

use super::{quotations::quotation_today, *};

const DEFAULT_INACTIVITY_DAYS: u32 = 90;
pub(super) const SALES_HISTORY_DAYS: u64 = 90;
const FAST_SALES_INTERVAL_DAYS: u64 = 7;

// Keep demand based on stock actually issued or returned, excluding void sales.
pub(super) const SALES_STOCK_EVENTS: &str = "
    SELECT m.product_id,coalesce(l.location_id,'') warehouse,
           m.movement_date,-m.quantity_milli units,m.source_type='sales_invoice' is_sale
    FROM stock_movements m JOIN stock_lots l ON l.company_id=m.company_id AND l.id=m.lot_id
    JOIN products_in_scope p ON p.id=m.product_id
    WHERE m.company_id=?1 AND m.deleted_at IS NULL AND m.movement_date<=?2
    AND ((m.source_type='sales_invoice' AND EXISTS (
        SELECT 1 FROM sales_invoices i WHERE i.company_id=m.company_id AND i.id=m.source_id AND i.deleted_at IS NULL
        AND NOT EXISTS(SELECT 1 FROM sales_invoice_cancellations c WHERE c.company_id=i.company_id AND c.invoice_id=i.id AND c.cancellation_date<=?2)
    )) OR (m.source_type='sales_credit_note' AND EXISTS (
        SELECT 1 FROM sales_credit_notes c WHERE c.company_id=m.company_id AND c.id=m.source_id AND c.deleted_at IS NULL
    )))";

const MOVEMENT_BALANCES: &str = "
    SELECT m.product_id,coalesce(l.location_id,'') warehouse,sum(m.quantity_milli) on_hand,
           sum(m.value_paise) stock_value,max(m.movement_date) last_movement,
           max(CASE WHEN m.source_type='purchase_bill' AND EXISTS (
               SELECT 1 FROM purchase_bills b WHERE b.company_id=m.company_id AND b.id=m.source_id AND b.deleted_at IS NULL
               AND NOT EXISTS(SELECT 1 FROM purchase_bill_cancellations c WHERE c.company_id=b.company_id AND c.bill_id=b.id AND c.cancellation_date<=?2)
           ) THEN m.movement_date END) last_purchase
    FROM stock_movements m JOIN stock_lots l ON l.company_id=m.company_id AND l.id=m.lot_id
    JOIN products_in_scope p ON p.id=m.product_id
    WHERE m.company_id=?1 AND m.deleted_at IS NULL AND m.movement_date<=?2
    GROUP BY m.product_id,warehouse";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ActivityRow {
    product_id: String,
    product_name: String,
    uqc: Option<String>,
    location_id: Option<String>,
    location_name: String,
    on_hand_milli: i64,
    available_milli: i64,
    stock_value_paise: i64,
    last_movement: String,
    last_purchase: Option<String>,
    last_sale: Option<String>,
    net_sales_milli: i64,
    selling_days: u64,
    monthly_sales_milli: i64,
    coverage_days: Option<i64>,
    dead_stock: bool,
    movement_class: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StockActivityReport {
    as_of: NaiveDate,
    sales_from: NaiveDate,
    history_days: u64,
    fast_interval_days: u64,
    saved_inactivity_days: u32,
    inactivity_days: u32,
    rows: Vec<ActivityRow>,
}

fn inactivity_setting(db: &Connection, company: &str) -> Result<u32> {
    Ok(db
        .query_row(
            "SELECT inactivity_days FROM stock_activity_settings WHERE company_id=?1",
            [company],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(DEFAULT_INACTIVITY_DAYS))
}

fn validate_days(days: u32) -> Result<()> {
    if !(1..=3650).contains(&days) {
        return Err(Error::Invalid(
            "Enter an inactivity period from 1 to 3,650 days.",
        ));
    }
    Ok(())
}

impl Store {
    pub fn set_stock_inactivity_days(&mut self, days: u32) -> Result<()> {
        validate_days(days)?;
        let p = self.begin_posting()?;
        let old = inactivity_setting(&p.tx, p.company())?;
        if days == old {
            return Ok(());
        }
        p.tx.execute(
            "INSERT INTO stock_activity_settings(company_id,inactivity_days) VALUES(?1,?2)
             ON CONFLICT(company_id) DO UPDATE SET inactivity_days=excluded.inactivity_days",
            params![p.company(), days],
        )?;
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "update",
                entity_type: "stock_activity_settings",
                entity_id: p.company(),
                old: Some(json!({"inactivityDays":old})),
                new: Some(json!({"inactivityDays":days})),
                reason: None,
            },
        )?;
        p.tx.commit()?;
        Ok(())
    }

    pub fn dead_stock_alert_count(&self) -> Result<i64> {
        let account = self.active_account()?;
        let today = quotation_today();
        let days = inactivity_setting(&self.db, &account.company_id)?;
        let cutoff = today - Days::new(u64::from(days));
        Ok(self.db.query_row(
            &format!("WITH products_in_scope AS (SELECT id FROM products WHERE company_id=?1 AND deleted_at IS NULL),
                balances AS ({MOVEMENT_BALANCES})
                SELECT count(*) FROM balances WHERE on_hand>0 AND last_movement<=?3"),
            params![account.company_id,today.to_string(),cutoff.to_string()], |row| row.get(0),
        )?)
    }

    pub fn stock_activity_report(
        &self,
        product_id: Option<Uuid>,
        warehouse: Option<String>,
        inactivity_days: Option<u32>,
    ) -> Result<StockActivityReport> {
        self.stock_activity_report_at(quotation_today(), product_id, warehouse, inactivity_days)
    }

    pub(super) fn stock_activity_report_at(
        &self,
        today: NaiveDate,
        product_id: Option<Uuid>,
        warehouse: Option<String>,
        inactivity_days: Option<u32>,
    ) -> Result<StockActivityReport> {
        let account = self.active_account()?;
        let sales_from = today - Days::new(SALES_HISTORY_DAYS - 1);
        let saved_inactivity_days = inactivity_setting(&self.db, &account.company_id)?;
        let inactivity_days = inactivity_days.unwrap_or(saved_inactivity_days);
        validate_days(inactivity_days)?;
        let cutoff = (today - Days::new(u64::from(inactivity_days))).to_string();
        let warehouse = warehouse.as_deref();
        if let Some(location) = warehouse.filter(|location| !location.is_empty()) {
            let exists: bool = self.db.query_row(
                "SELECT EXISTS(SELECT 1 FROM stock_locations WHERE company_id=?1 AND id=?2)",
                params![account.company_id, location],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(Error::Invalid("Select a warehouse from this company."));
            }
        }
        let sql = format!("WITH products_in_scope AS (
                SELECT id,name,filing_uqc FROM products WHERE company_id=?1 AND deleted_at IS NULL AND (?5 IS NULL OR id=?5)
             ), balances AS ({MOVEMENT_BALANCES}), events AS ({SALES_STOCK_EVENTS}), sales AS (
                SELECT product_id,warehouse,max(CASE WHEN is_sale THEN movement_date END) last_sale,
                   max(0,sum(CASE WHEN movement_date>=?3 THEN units ELSE 0 END)) net_sales,
                   count(DISTINCT CASE WHEN is_sale AND movement_date>=?3 THEN movement_date END) selling_days
                FROM events GROUP BY product_id,warehouse
             ), holds AS (
                SELECT r.product_id,coalesce(o.location_id,'') warehouse,sum(r.quantity_milli) reserved
                FROM sales_order_reservations r JOIN sales_orders o ON o.company_id=r.company_id AND o.id=r.order_id
                JOIN products_in_scope p ON p.id=r.product_id
                WHERE r.company_id=?1 AND o.status='confirmed' AND o.expires_on>=?2 GROUP BY r.product_id,warehouse
             )
             SELECT p.id,p.name,p.filing_uqc,nullif(b.warehouse,''),coalesce(w.name,'Main'),
                b.on_hand,b.on_hand-coalesce(h.reserved,0),b.stock_value,b.last_movement,b.last_purchase,
                s.last_sale,coalesce(s.net_sales,0),coalesce(s.selling_days,0)
             FROM balances b JOIN products_in_scope p ON p.id=b.product_id
             LEFT JOIN sales s ON s.product_id=b.product_id AND s.warehouse=b.warehouse
             LEFT JOIN holds h ON h.product_id=b.product_id AND h.warehouse=b.warehouse
             LEFT JOIN stock_locations w ON w.company_id=?1 AND w.id=b.warehouse
             WHERE (?4 IS NULL OR b.warehouse=?4)
             ORDER BY p.name COLLATE NOCASE,w.name,b.warehouse,p.id");
        let mut query = self.db.prepare(&sql)?;
        let queried = query.query_map(
            params![
                account.company_id,
                today.to_string(),
                sales_from.to_string(),
                warehouse,
                product_id.map(|uuid| uuid.to_string())
            ],
            |r| {
                let on_hand_milli: i64 = r.get(5)?;
                let last_movement: String = r.get(8)?;
                Ok(ActivityRow {
                    product_id: r.get(0)?,
                    product_name: r.get(1)?,
                    uqc: r.get(2)?,
                    location_id: r.get(3)?,
                    location_name: r.get(4)?,
                    on_hand_milli,
                    available_milli: r.get(6)?,
                    stock_value_paise: r.get(7)?,
                    dead_stock: on_hand_milli > 0 && last_movement <= cutoff,
                    last_movement,
                    last_purchase: r.get(9)?,
                    last_sale: r.get(10)?,
                    net_sales_milli: r.get(11)?,
                    selling_days: r.get(12)?,
                    monthly_sales_milli: 0,
                    coverage_days: None,
                    movement_class: "no_recent_sales",
                })
            },
        )?;
        let mut rows = queried.collect::<rusqlite::Result<Vec<_>>>()?;
        let days = i128::from(SALES_HISTORY_DAYS);
        for row in &mut rows {
            let sold = i128::from(row.net_sales_milli);
            row.monthly_sales_milli = amount((sold * 30 + days / 2) / days)?;
            if sold > 0 {
                row.movement_class =
                    if row.selling_days * FAST_SALES_INTERVAL_DAYS >= SALES_HISTORY_DAYS {
                        "fast"
                    } else {
                        "slow"
                    };
                row.coverage_days = Some(amount(
                    i128::from(row.available_milli.max(0)) * days / sold,
                )?);
            }
        }
        Ok(StockActivityReport {
            as_of: today,
            sales_from,
            history_days: SALES_HISTORY_DAYS,
            fast_interval_days: FAST_SALES_INTERVAL_DAYS,
            saved_inactivity_days,
            inactivity_days,
            rows,
        })
    }
}

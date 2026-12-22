use chrono::Days;

use super::{
    quotations::quotation_today,
    stock_activity::{SALES_HISTORY_DAYS as HISTORY_DAYS, SALES_STOCK_EVENTS},
    *,
};

const COVER_DAYS: i64 = 7;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReorderPolicyInput {
    product_id: Uuid,
    location_id: Option<Uuid>,
    minimum_milli: Option<i64>,
    supplier_id: Option<Uuid>,
    lead_days: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReorderRow {
    pub(super) product_id: String,
    pub(super) product_name: String,
    pub(super) uqc: Option<String>,
    pub(super) location_id: Option<String>,
    location_name: String,
    on_hand_milli: i64,
    reserved_milli: i64,
    available_milli: i64,
    minimum_milli: Option<i64>,
    net_sales_milli: i64,
    supplier_id: Option<String>,
    supplier_name: Option<String>,
    supplier_suggested: bool,
    lead_days: Option<i64>,
    stock_status: &'static str,
    reorder_point_milli: Option<i64>,
    pub(super) suggested_milli: i64,
    pub(super) order_on: Option<NaiveDate>,
    expected_on: Option<NaiveDate>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReorderPlan {
    as_of: NaiveDate,
    history_from: NaiveDate,
    history_days: u64,
    coverage_days: i64,
    pub(super) rows: Vec<ReorderRow>,
}

fn ceil_div(numerator: i128, denominator: i128) -> i128 {
    (numerator + denominator - 1) / denominator
}

fn add_days(start: NaiveDate, days: i128) -> Option<NaiveDate> {
    start
        .checked_add_days(Days::new(u64::try_from(days).ok()?))
        .filter(|day| day.year() <= 9999)
}

impl ReorderRow {
    fn purchase_quantity(&self, mut quantity: i128) -> Result<i64> {
        if matches!(
            self.uqc.as_deref(),
            Some("NOS" | "PCS" | "BOX" | "SET" | "PRS" | "PAC")
        ) {
            quantity = ceil_div(quantity, 1000) * 1000;
        }
        amount(quantity)
    }

    fn forecast(&mut self, today: NaiveDate) -> Result<()> {
        let floor = i128::from(self.minimum_milli.unwrap_or(0));
        let available = i128::from(self.available_milli.max(0));
        let movement = i128::from(self.net_sales_milli);
        let days = i128::from(HISTORY_DAYS);

        self.stock_status = if self.on_hand_milli <= 0 {
            "out_of_stock"
        } else if self.available_milli <= 0 {
            "fully_reserved"
        } else if self
            .minimum_milli
            .is_some_and(|minimum| self.available_milli <= minimum)
        {
            "low_stock"
        } else {
            "in_stock"
        };
        let Some(lead_days) = self.lead_days else {
            self.suggested_milli = self.purchase_quantity((floor - available).max(0))?;
            if self.suggested_milli > 0 {
                self.order_on = Some(today);
            }
            return Ok(());
        };
        let lead = i128::from(lead_days);
        let point = floor + ceil_div(movement * lead, days);
        let target = floor + ceil_div(movement * (lead + i128::from(COVER_DAYS)), days);
        self.reorder_point_milli = Some(amount(point)?);
        if available > point && movement == 0 {
            return Ok(());
        }
        let wait = if available > point {
            (available - point) * days / movement
        } else {
            0
        };
        let projected = if wait == 0 {
            available
        } else {
            (available - ceil_div(movement * wait, days)).max(0)
        };
        let quantity = (target - projected).max(0);
        if let Some(order_on) = add_days(today, wait).filter(|_| quantity > 0) {
            self.suggested_milli = self.purchase_quantity(quantity)?;
            self.order_on = Some(order_on);
            self.expected_on = add_days(order_on, lead);
        }
        Ok(())
    }
}

impl Store {
    pub fn set_reorder_policy(&mut self, input: ReorderPolicyInput) -> Result<()> {
        let p = self.begin_posting()?;
        let location = p.location(input.location_id)?;
        let product = input.product_id.to_string();
        let supplier = input.supplier_id.map(|uuid| uuid.to_string());
        let product_exists: bool = p.tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM products WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL)",
            params![p.company(),product], |row| row.get(0),
        )?;
        if !product_exists {
            return Err(Error::Invalid("Select a stock item from this company."));
        }
        if let Some(minimum) = input.minimum_milli {
            amount(i128::from(minimum))?;
        }
        if input
            .lead_days
            .is_some_and(|days| !(0..=365).contains(&days) || supplier.is_none())
        {
            return Err(Error::Invalid(
                "Choose a supplier and enter a lead time of 0 to 365 calendar days.",
            ));
        }
        if let Some(supplier) = &supplier {
            let exists: bool = p.tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM suppliers WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL)",
                params![p.company(),supplier], |row| row.get(0),
            )?;
            if !exists {
                return Err(Error::Invalid("Select a supplier from this company."));
            }
        }
        let previous =
            p.tx.query_row(
                "SELECT id,minimum_milli,supplier_id,lead_days FROM warehouse_reorder_policies
             WHERE company_id=?1 AND product_id=?2 AND location_id IS ?3",
                params![p.company(), product, location],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<i64>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<i64>>(3)?,
                    ))
                },
            )
            .optional()?;
        let new = (input.minimum_milli, supplier, input.lead_days);
        let old = previous
            .as_ref()
            .map(|(_, minimum, supplier, days)| (*minimum, supplier.clone(), *days))
            .unwrap_or_default();
        if old == new {
            return Ok(());
        }
        let details = |data: &(Option<i64>, Option<String>, Option<i64>)| json!({"productId":product,"locationId":location,"minimumMilli":data.0,"supplierId":data.1,"leadDays":data.2});
        let key = previous
            .map(|(id, ..)| id)
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        if new == (None, None, None) {
            p.tx.execute(
                "DELETE FROM warehouse_reorder_policies WHERE company_id=?1 AND id=?2",
                params![p.company(), key],
            )?;
        } else {
            p.tx.execute(
                "INSERT INTO warehouse_reorder_policies(company_id,id,product_id,location_id,minimum_milli,supplier_id,lead_days)
                VALUES(?1,?2,?3,?4,?5,?6,?7)
                ON CONFLICT(company_id,id) DO UPDATE SET minimum_milli=excluded.minimum_milli,
                 supplier_id=excluded.supplier_id,lead_days=excluded.lead_days",
                params![p.company(),key,product,location,new.0,new.1,new.2],
            )?;
        }
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "update",
                entity_type: "warehouse_reorder_policy",
                entity_id: &key,
                old: Some(details(&old)),
                new: Some(details(&new)),
                reason: None,
            },
        )?;
        p.tx.commit()?;
        Ok(())
    }

    pub fn reorder_plan(
        &self,
        product_id: Option<Uuid>,
        warehouse: Option<String>,
    ) -> Result<ReorderPlan> {
        let account = self.active_account()?;
        Self::reorder_plan_for(
            &self.db,
            &account.company_id,
            quotation_today(),
            product_id,
            warehouse,
        )
    }

    pub(super) fn reorder_plan_for(
        db: &Connection,
        company: &str,
        today: NaiveDate,
        product_id: Option<Uuid>,
        warehouse: Option<String>,
    ) -> Result<ReorderPlan> {
        let history_from = today
            .checked_sub_days(Days::new(HISTORY_DAYS - 1))
            .expect("recent inventory date");
        let warehouse = warehouse.as_deref();
        if let Some(location) = warehouse.filter(|location| !location.is_empty()) {
            let exists: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM stock_locations WHERE company_id=?1 AND id=?2)",
                params![company, location],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(Error::Invalid("Select a warehouse from this company."));
            }
        }
        let query_sql = format!(
            "WITH products_in_scope AS (
                SELECT id,name,filing_uqc FROM products WHERE company_id=?1 AND deleted_at IS NULL AND (?5 IS NULL OR id=?5)
             ), policies AS (
                SELECT product_id,coalesce(location_id,'') warehouse,minimum_milli,supplier_id,lead_days
                FROM warehouse_reorder_policies WHERE company_id=?1
             ), levels AS (
                SELECT l.product_id,coalesce(l.location_id,'') warehouse,sum(l.remaining_milli) on_hand
                FROM stock_lots l JOIN products_in_scope p ON p.id=l.product_id
                WHERE l.company_id=?1 AND l.deleted_at IS NULL AND l.received_on<=?2
                GROUP BY l.product_id,warehouse
             ), reservations AS (
                SELECT r.product_id,coalesce(o.location_id,'') warehouse,sum(r.quantity_milli) reserved
                FROM sales_order_reservations r JOIN sales_orders o ON o.company_id=r.company_id AND o.id=r.order_id
                JOIN products_in_scope p ON p.id=r.product_id
                WHERE r.company_id=?1 AND o.status='confirmed' AND o.expires_on>=?2 GROUP BY r.product_id,warehouse
             ), events AS ({SALES_STOCK_EVENTS} AND m.movement_date>=?3), demand AS (
                SELECT product_id,warehouse,max(0,sum(units)) net_sales FROM events GROUP BY product_id,warehouse
             ), purchased AS (
                SELECT pl.product_id,coalesce(json_extract(b.snapshot_json,'$.locationId'),'') warehouse,b.supplier_id,
                   row_number() OVER (PARTITION BY pl.product_id,coalesce(json_extract(b.snapshot_json,'$.locationId'),'')
                      ORDER BY b.bill_date DESC,b.created_at DESC,b.id DESC,pl.id DESC) position
                FROM purchase_lines pl JOIN purchase_bills b ON b.company_id=pl.company_id AND b.id=pl.bill_id
                JOIN products_in_scope p ON p.id=pl.product_id
                JOIN suppliers s ON s.company_id=b.company_id AND s.id=b.supplier_id AND s.deleted_at IS NULL
                WHERE pl.company_id=?1 AND pl.deleted_at IS NULL AND b.deleted_at IS NULL AND b.bill_date<=?2
                 AND NOT EXISTS(SELECT 1 FROM purchase_bill_cancellations c WHERE c.company_id=b.company_id AND c.bill_id=b.id AND c.cancellation_date<=?2)
             ), observed AS (
                SELECT product_id,warehouse FROM policies UNION SELECT product_id,warehouse FROM levels
                UNION SELECT product_id,warehouse FROM reservations UNION SELECT product_id,warehouse FROM demand
             ), candidates AS (
                SELECT product_id,warehouse FROM observed WHERE ?4 IS NULL OR warehouse=?4
                UNION SELECT id,?4 FROM products_in_scope WHERE ?4 IS NOT NULL AND ?5 IS NOT NULL
                UNION SELECT p.id,'' FROM products_in_scope p WHERE (?4 IS NULL OR ?4='')
                 AND NOT EXISTS(SELECT 1 FROM observed o WHERE o.product_id=p.id)
             )
             SELECT p.id,p.name,p.filing_uqc,nullif(k.warehouse,''),coalesce(w.name,'Main'),
                coalesce(l.on_hand,0),coalesce(r.reserved,0),q.minimum_milli,coalesce(d.net_sales,0),
                s.id,s.name,q.supplier_id IS NULL AND s.id IS NOT NULL,q.lead_days
             FROM candidates k JOIN products_in_scope p ON p.id=k.product_id
             LEFT JOIN stock_locations w ON w.company_id=?1 AND w.id=k.warehouse
             LEFT JOIN levels l ON l.product_id=k.product_id AND l.warehouse=k.warehouse
             LEFT JOIN reservations r ON r.product_id=k.product_id AND r.warehouse=k.warehouse
             LEFT JOIN demand d ON d.product_id=k.product_id AND d.warehouse=k.warehouse
             LEFT JOIN policies q ON q.product_id=k.product_id AND q.warehouse=k.warehouse
             LEFT JOIN purchased b ON b.product_id=k.product_id AND b.warehouse=k.warehouse AND b.position=1
             LEFT JOIN suppliers s ON s.company_id=?1 AND s.id=coalesce(q.supplier_id,b.supplier_id) AND s.deleted_at IS NULL
             ORDER BY p.name COLLATE NOCASE,w.name,k.warehouse,p.id"
        );
        let mut query = db.prepare(&query_sql)?;
        let mut rows = query
            .query_map(
                params![
                    company,
                    today.to_string(),
                    history_from.to_string(),
                    warehouse,
                    product_id.map(|id| id.to_string())
                ],
                |row| {
                    let on_hand_milli: i64 = row.get(5)?;
                    let reserved_milli: i64 = row.get(6)?;
                    let supplier_id: Option<String> = row.get(9)?;
                    Ok(ReorderRow {
                        product_id: row.get(0)?,
                        product_name: row.get(1)?,
                        uqc: row.get(2)?,
                        location_id: row.get(3)?,
                        location_name: row.get(4)?,
                        on_hand_milli,
                        reserved_milli,
                        available_milli: on_hand_milli - reserved_milli,
                        minimum_milli: row.get(7)?,
                        net_sales_milli: row.get(8)?,
                        supplier_name: row.get(10)?,
                        supplier_suggested: row.get(11)?,
                        lead_days: if supplier_id.is_some() {
                            row.get(12)?
                        } else {
                            None
                        },
                        supplier_id,
                        stock_status: "in_stock",
                        reorder_point_milli: None,
                        suggested_milli: 0,
                        order_on: None,
                        expected_on: None,
                    })
                },
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for row in &mut rows {
            row.forecast(today)?;
        }
        Ok(ReorderPlan {
            as_of: today,
            history_from,
            history_days: HISTORY_DAYS,
            coverage_days: COVER_DAYS,
            rows,
        })
    }
}

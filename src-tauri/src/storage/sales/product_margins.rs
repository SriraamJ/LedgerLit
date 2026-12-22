use std::collections::{BTreeMap, HashMap};

use super::{quotations::quotation_today, *};
use crate::storage::reports::value;

const DEFAULT_MINIMUM_BPS: i64 = 1500;
const RECEIPT_PAGE_SIZE: u32 = 30;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarginPeriod {
    from: NaiveDate,
    through: NaiveDate,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarginInput {
    period: MarginPeriod,
    comparison: Option<MarginPeriod>,
    product_id: Option<Uuid>,
}

struct Dates(String, String);

impl Dates {
    fn contains(&self, day: &str) -> bool {
        self.0.as_str() <= day && day <= self.1.as_str()
    }
}

impl MarginPeriod {
    fn dates(self) -> Result<Dates> {
        if self.from > self.through || self.through > quotation_today() {
            return Err(Error::Invalid(
                "Choose a start date on or before the end date, through today.",
            ));
        }
        Ok(Dates(self.from.to_string(), self.through.to_string()))
    }
}

#[derive(Default)]
struct MovementTotals {
    quantity: i128,
    revenue: i128,
    purchase: i128,
    tax: i128,
    extra: i128,
}

#[derive(Default)]
struct ProductTotals {
    current: MovementTotals,
    comparison: MovementTotals,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MarginFigures {
    quantity_milli: i64,
    net_sales_paise: i64,
    selling_price_paise: Option<i64>,
    purchase_cost_paise: i64,
    nonrecoverable_tax_paise: i64,
    extra_purchase_cost_paise: i64,
    additional_cost_paise: i64,
    gross_profit_paise: i64,
    margin_bps: Option<i64>,
}

impl MovementTotals {
    fn figures(self) -> Result<MarginFigures> {
        let gross_profit = self.revenue - self.purchase - self.tax - self.extra;
        let rounded = |numerator: i128, divisor| {
            value(numerator.signum() * ((numerator.abs() + divisor / 2) / divisor))
        };
        Ok(MarginFigures {
            quantity_milli: value(self.quantity)?,
            net_sales_paise: value(self.revenue)?,
            selling_price_paise: (self.quantity > 0)
                .then(|| rounded(self.revenue * 1000, self.quantity))
                .transpose()?,
            purchase_cost_paise: value(self.purchase)?,
            nonrecoverable_tax_paise: value(self.tax)?,
            extra_purchase_cost_paise: value(self.extra)?,
            additional_cost_paise: value(self.tax + self.extra)?,
            gross_profit_paise: value(gross_profit)?,
            margin_bps: (self.revenue > 0)
                .then(|| rounded(gross_profit * 10000, self.revenue))
                .transpose()?,
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProductMargin {
    product_id: String,
    name: String,
    uqc: Option<String>,
    current: MarginFigures,
    comparison: Option<MarginFigures>,
    low_margin: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarginReport {
    period: MarginPeriod,
    comparison: Option<MarginPeriod>,
    minimum_bps: i64,
    rows: Vec<ProductMargin>,
}

fn minimum_margin(db: &Connection, company: &str) -> Result<i64> {
    Ok(db
        .query_row(
            "SELECT minimum_bps FROM product_margin_settings WHERE company_id=?1",
            [company],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(DEFAULT_MINIMUM_BPS))
}

// Revenue follows each posting date, including credit notes and cancellation reversals.
const SALES_EVENTS: &str = "
    SELECT l.product_id, i.invoice_date day, l.quantity_milli units, json_extract(l.snapshot_json,'$.netPaise') revenue
    FROM sales_invoices i JOIN sales_lines l ON l.company_id=i.company_id AND l.invoice_id=i.id
    WHERE i.company_id=?1 AND i.deleted_at IS NULL AND l.deleted_at IS NULL
      AND i.invoice_date BETWEEN ?2 AND ?3 AND (?4 IS NULL OR l.product_id=?4)
    UNION ALL
    SELECT l.product_id, n.note_date, -c.returned_milli, -c.net_paise
    FROM sales_credit_notes n JOIN sales_credit_note_lines c ON c.company_id=n.company_id AND c.note_id=n.id
    JOIN sales_lines l ON l.company_id=c.company_id AND l.id=c.sale_line_id
    WHERE n.company_id=?1 AND n.deleted_at IS NULL AND c.deleted_at IS NULL
      AND n.note_date BETWEEN ?2 AND ?3 AND (?4 IS NULL OR l.product_id=?4)
    UNION ALL
    SELECT l.product_id, c.cancellation_date, -l.quantity_milli, -json_extract(l.snapshot_json,'$.netPaise')
    FROM sales_invoice_cancellations c JOIN sales_lines l ON l.company_id=c.company_id AND l.invoice_id=c.invoice_id
    WHERE c.company_id=?1 AND l.deleted_at IS NULL
      AND c.cancellation_date BETWEEN ?2 AND ?3 AND (?4 IS NULL OR l.product_id=?4)";

#[derive(Clone, Copy, Default)]
struct CostParts {
    quantity: i64,
    booked: i64,
    tax: i64,
    extra: i64,
}

impl CostParts {
    fn split(&mut self, quantity: i64, booked: i64) -> Result<Self> {
        if quantity > self.quantity || booked > self.booked {
            return Err(Error::Invalid(
                "A stock cost cannot be traced to its receipt.",
            ));
        }
        let tax = if self.tax == 0 {
            0
        } else {
            scaled(booked, self.tax, self.booked)?
        };
        let extra = scaled(quantity, self.extra, self.quantity)?;
        self.quantity -= quantity;
        self.booked -= booked;
        self.tax -= tax;
        self.extra -= extra;
        Ok(Self {
            quantity,
            booked,
            tax,
            extra,
        })
    }

    fn has_cost_parts(&self) -> bool {
        self.tax != 0 || self.extra != 0
    }
}

#[derive(Default)]
struct CostTrace {
    lots: HashMap<String, CostParts>,
    transfers: HashMap<String, CostParts>,
    sales: HashMap<String, CostParts>,
}

impl CostTrace {
    fn take(
        map: &mut HashMap<String, CostParts>,
        key: &str,
        quantity: i64,
        booked: i64,
    ) -> Result<CostParts> {
        let Some(parts) = map.get_mut(key) else {
            return Ok(CostParts::default());
        };
        let issued = parts.split(quantity, booked)?;
        if !parts.has_cost_parts() {
            map.remove(key);
        }
        Ok(issued)
    }

    fn movement(&mut self, row: &Row, kind: &str, quantity: i64, booked: i64) -> Result<CostParts> {
        let lot: Option<String> = row.get(4)?;
        let mut parts = CostParts::default();
        if quantity > 0 {
            if kind == "purchase_bill" {
                let net: Option<i64> = row.get(8)?;
                parts = CostParts {
                    quantity,
                    booked,
                    tax: net.map_or(0, |net| (booked - net).max(0)),
                    extra: row.get(9)?,
                };
            } else if kind == "stock_transfer" {
                let source: String = row.get(3)?;
                parts = self.transfers.remove(&source).unwrap_or_default();
            } else if let Some(issue) = row.get::<_, Option<String>>(7)? {
                parts = Self::take(&mut self.sales, &issue, quantity, booked)?;
            }
            if let Some(lot) = lot.filter(|_| parts.has_cost_parts()) {
                self.lots.insert(lot, parts);
            }
        } else if let Some(lot) = lot {
            parts = Self::take(&mut self.lots, &lot, -quantity, -booked)?;
            if parts.has_cost_parts() {
                if kind == "stock_transfer" {
                    self.transfers.insert(row.get(3)?, parts);
                } else if kind == "sales_invoice" && row.get::<_, bool>(10)? {
                    self.sales.insert(row.get(1)?, parts);
                }
            }
        }
        Ok(parts)
    }
}

impl Store {
    pub fn product_margins(&self, input: MarginInput) -> Result<MarginReport> {
        let current = input.period.dates()?;
        let comparison = input.comparison.map(MarginPeriod::dates).transpose()?;
        let (from, through) = comparison.as_ref().map_or((&current.0, &current.1), |p| {
            ((&current.0).min(&p.0), (&current.1).max(&p.1))
        });
        let account = self.active_account()?;
        let company = &account.company_id;
        let product_id = input.product_id.map(|id| id.to_string());
        let minimum_bps = minimum_margin(&self.db, company)?;
        let mut totals: BTreeMap<String, ProductTotals> = BTreeMap::new();
        let mut query = self.db.prepare(&format!(
            "SELECT product_id,day,sum(units),sum(revenue)
            FROM ({SALES_EVENTS}) GROUP BY product_id,day"
        ))?;
        let mut events = query.query(params![company, from, through, product_id])?;
        while let Some(row) = events.next()? {
            let day: String = row.get(1)?;
            let quantity = i128::from(row.get::<_, i64>(2)?);
            let revenue = i128::from(row.get::<_, i64>(3)?);
            let in_current = current.contains(&day);
            let in_comparison = comparison.as_ref().is_some_and(|p| p.contains(&day));
            if !in_current && !in_comparison {
                continue;
            }
            let product = totals.entry(row.get(0)?).or_default();
            if in_current {
                product.current.quantity += quantity;
                product.current.revenue += revenue;
            }
            if in_comparison {
                product.comparison.quantity += quantity;
                product.comparison.revenue += revenue;
            }
        }
        if !totals.is_empty() {
            let mut query = self.db.prepare(&format!(
                "WITH active AS (SELECT DISTINCT product_id FROM ({SALES_EVENTS}))
                 SELECT m.product_id,m.id,m.source_type,m.source_id,m.lot_id,m.quantity_milli,m.value_paise,
                        m.return_of_movement_id,json_extract(pl.snapshot_json,'$.netPaise'),coalesce(rc.amount_paise,0),
                        EXISTS(SELECT 1 FROM stock_movements r WHERE r.company_id=m.company_id
                          AND r.return_of_movement_id=m.id AND r.movement_date<=?3 AND r.deleted_at IS NULL),
                        m.movement_date
                 FROM active a JOIN stock_movements m ON m.company_id=?1 AND m.product_id=a.product_id
                 LEFT JOIN stock_lots l ON l.company_id=m.company_id AND l.id=m.lot_id
                 LEFT JOIN purchase_lines pl ON pl.company_id=l.company_id AND pl.id=l.purchase_line_id
                 LEFT JOIN purchase_receipt_costs rc ON rc.company_id=l.company_id AND rc.lot_id=l.id
                 WHERE m.movement_date<=?3 AND m.deleted_at IS NULL
                 ORDER BY m.product_id,m.movement_date,m.rowid"
            ))?;
            let mut movements = query.query(params![company, from, through, product_id])?;
            let mut active = String::new();
            let mut trace = CostTrace::default();
            while let Some(row) = movements.next()? {
                let product: String = row.get(0)?;
                let Some(totals) = totals.get_mut(&product) else {
                    continue;
                };
                if active != product {
                    active = product;
                    trace = CostTrace::default();
                }
                let kind: String = row.get(2)?;
                let quantity: i64 = row.get(5)?;
                let booked: i64 = row.get(6)?;
                let parts = trace.movement(row, &kind, quantity, booked)?;
                if !matches!(
                    kind.as_str(),
                    "sales_invoice" | "sales_credit_note" | "sales_invoice_cancellation"
                ) {
                    continue;
                }
                let day: String = row.get(11)?;
                let sign = -i128::from(quantity.signum());
                let accumulate = |totals: &mut MovementTotals| {
                    totals.purchase += -i128::from(booked) - sign * i128::from(parts.tax);
                    totals.tax += sign * i128::from(parts.tax);
                    totals.extra += sign * i128::from(parts.extra);
                };
                if current.contains(&day) {
                    accumulate(&mut totals.current);
                }
                if comparison.as_ref().is_some_and(|p| p.contains(&day)) {
                    accumulate(&mut totals.comparison);
                }
            }
        }
        let mut products = self
            .db
            .prepare("SELECT name,filing_uqc FROM products WHERE company_id=?1 AND id=?2")?;
        let mut rows = Vec::new();
        for (product_id, totals) in totals {
            let (name, uqc) =
                products.query_row(params![company, product_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            let current = totals.current.figures()?;
            let low_margin = current
                .margin_bps
                .is_some_and(|margin| margin < minimum_bps);
            rows.push(ProductMargin {
                product_id,
                name,
                uqc,
                current,
                low_margin,
                comparison: input
                    .comparison
                    .map(|_| totals.comparison.figures())
                    .transpose()?,
            });
        }
        rows.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.product_id.cmp(&b.product_id))
        });
        Ok(MarginReport {
            period: input.period,
            comparison: input.comparison,
            minimum_bps,
            rows,
        })
    }

    pub fn low_margin_alert_count(&self) -> Result<usize> {
        let through = quotation_today();
        let current = self.product_margins(MarginInput {
            period: MarginPeriod {
                from: through.with_day(1).unwrap(),
                through,
            },
            comparison: None,
            product_id: None,
        })?;
        Ok(current.rows.iter().filter(|row| row.low_margin).count())
    }

    pub fn set_minimum_product_margin(&mut self, minimum_bps: i64) -> Result<()> {
        if !(0..=10000).contains(&minimum_bps) {
            return Err(Error::Invalid("Enter a minimum margin from 0% to 100%."));
        }
        let p = self.begin_posting()?;
        let old = minimum_margin(&p.tx, p.company())?;
        if old == minimum_bps {
            return Ok(());
        }
        p.tx.execute(
            "INSERT INTO product_margin_settings(company_id,minimum_bps) VALUES(?1,?2)
            ON CONFLICT(company_id) DO UPDATE SET minimum_bps=excluded.minimum_bps",
            params![p.company(), minimum_bps],
        )?;
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "update",
                entity_type: "product_margin_settings",
                entity_id: p.company(),
                old: Some(json!({"minimumBps":old})),
                new: Some(json!({"minimumBps":minimum_bps})),
                reason: None,
            },
        )?;
        p.tx.commit()?;
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarginReceiptFilter {
    search: String,
    product_id: Option<Uuid>,
    page: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MarginReceipt {
    lot_id: String,
    product_name: String,
    supplier: String,
    reference: String,
    received_on: String,
    quantity_milli: i64,
    purchase_cost_paise: i64,
    nonrecoverable_tax_paise: i64,
    extra_purchase_cost_paise: i64,
    description: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarginReceiptPage {
    receipts: Vec<MarginReceipt>,
    has_more: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarginReceiptCostInput {
    lot_id: Uuid,
    amount_paise: i64,
    description: String,
}

const PURCHASE_RECEIPTS: &str = "
    FROM stock_lots l JOIN purchase_lines pl ON pl.company_id=l.company_id AND pl.id=l.purchase_line_id
    JOIN purchase_bills b ON b.company_id=pl.company_id AND b.id=pl.bill_id
    JOIN suppliers s ON s.company_id=b.company_id AND s.id=b.supplier_id
    JOIN products p ON p.company_id=l.company_id AND p.id=l.product_id
    LEFT JOIN purchase_receipt_costs rc ON rc.company_id=l.company_id AND rc.lot_id=l.id
    WHERE l.company_id=?1 AND l.deleted_at IS NULL AND pl.deleted_at IS NULL AND b.deleted_at IS NULL
      AND NOT EXISTS(SELECT 1 FROM purchase_bill_cancellations c WHERE c.company_id=b.company_id AND c.bill_id=b.id)";

impl Store {
    pub fn margin_receipts(&self, filter: MarginReceiptFilter) -> Result<MarginReceiptPage> {
        let account = self.active_account()?;
        let mut query = self.db.prepare(&format!(
            "SELECT l.id,p.name,s.name,coalesce(json_extract(b.snapshot_json,'$.supplierReference'),b.reference_key),
                    l.received_on,l.received_milli,l.received_value_paise,
                    coalesce(json_extract(pl.snapshot_json,'$.netPaise'),l.received_value_paise),
                    coalesce(rc.amount_paise,0),coalesce(rc.description,'')
             {PURCHASE_RECEIPTS}
             AND (?2 IS NULL OR l.product_id=?2)
             AND (?3='' OR instr(lower(p.name || char(10) || s.name || char(10) ||
                    coalesce(json_extract(b.snapshot_json,'$.supplierReference'),b.reference_key)), lower(?3))>0)
             ORDER BY l.received_on DESC,l.receipt_sequence DESC,l.id LIMIT ?4 OFFSET ?5"
        ))?;
        let mut receipts = query
            .query_map(
                params![
                    account.company_id,
                    filter.product_id.map(|id| id.to_string()),
                    filter.search.trim(),
                    RECEIPT_PAGE_SIZE + 1,
                    i64::from(filter.page) * i64::from(RECEIPT_PAGE_SIZE)
                ],
                |r| {
                    let net: i64 = r.get(7)?;
                    Ok(MarginReceipt {
                        lot_id: r.get(0)?,
                        product_name: r.get(1)?,
                        supplier: r.get(2)?,
                        reference: r.get(3)?,
                        received_on: r.get(4)?,
                        quantity_milli: r.get(5)?,
                        purchase_cost_paise: net,
                        nonrecoverable_tax_paise: r.get::<_, i64>(6)? - net,
                        extra_purchase_cost_paise: r.get(8)?,
                        description: r.get(9)?,
                    })
                },
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let has_more = receipts.len() > RECEIPT_PAGE_SIZE as usize;
        receipts.truncate(RECEIPT_PAGE_SIZE as usize);
        Ok(MarginReceiptPage { receipts, has_more })
    }

    pub fn set_purchase_receipt_cost(&mut self, input: MarginReceiptCostInput) -> Result<()> {
        amount(i128::from(input.amount_paise))?;
        let description = input.description.trim();
        if description.len() > 1000 {
            return Err(Error::Invalid("Use up to 1,000 bytes for the description."));
        }
        let p = self.begin_posting()?;
        let lot = input.lot_id.to_string();
        let old =
            p.tx.query_row(
                &format!(
                    "SELECT coalesce(rc.amount_paise,0),coalesce(rc.description,'')
             {PURCHASE_RECEIPTS} AND l.id=?2"
                ),
                params![p.company(), lot],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?
            .ok_or(Error::Invalid(
                "Select a posted purchase receipt for this company.",
            ))?;
        if old.0 == input.amount_paise && old.1 == description {
            return Ok(());
        }
        p.tx.execute(
            "INSERT INTO purchase_receipt_costs(company_id,lot_id,amount_paise,description)
            VALUES(?1,?2,?3,?4) ON CONFLICT(company_id,lot_id) DO UPDATE
            SET amount_paise=excluded.amount_paise,description=excluded.description",
            params![p.company(), lot, input.amount_paise, description],
        )?;
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "update",
                entity_type: "purchase_receipt_cost",
                entity_id: &lot,
                old: Some(json!({"amountPaise":old.0,"description":old.1})),
                new: Some(json!({"amountPaise":input.amount_paise,"description":description})),
                reason: None,
            },
        )?;
        p.tx.commit()?;
        Ok(())
    }
}

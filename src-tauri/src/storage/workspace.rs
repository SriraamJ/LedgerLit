use chrono::Datelike;
use serde::Serialize;

use super::*;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Party {
    id: String,
    name: String,
    state_code: String,
    gstin: Option<String>,
    kind: &'static str,
    phone: Option<String>,
    billing_address: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Product {
    id: String,
    name: String,
    barcode: Option<String>,
    price_paise: i64,
    purchase_price_paise: Option<i64>,
    gst_bps: i64,
    quantity_milli: i64,
    on_hand_milli: i64,
    reserved_milli: i64,
    available_milli: i64,
    stock_value_paise: i64,
    minimum_stock_milli: Option<i64>,
    hsn: Option<String>,
    uqc: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Series {
    id: String,
    prefix: String,
    starts_on: String,
    ends_before: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    invoice_design: super::sales::invoice_design::InvoiceDesign,
    locations: Vec<super::sales::locations::StockLocation>,
    name: String,
    legal_name: String,
    address: Option<String>,
    state_code: String,
    gstin: Option<String>,
    taxpayer_type: Option<String>,
    parties: Vec<Party>,
    products: Vec<Product>,
    series: Vec<Series>,
    credit_series: Vec<Series>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterRow {
    id: String,
    kind: String,
    reference: String,
    date: String,
    party: String,
    total_paise: i64,
    net_paise: Option<i64>,
    tax_paise: Option<i64>,
    party_gstin: Option<String>,
    hsn_codes: Option<String>,
    cancelled_at: Option<String>,
    cancellation_date: Option<String>,
    due_date: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TrendPoint {
    date: String,
    sales_paise: i64,
    purchases_paise: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspacePeriod {
    sales_paise: i64,
    purchases_paise: i64,
    receivable_paise: i64,
    payable_paise: i64,
    documents: i64,
    rows: Vec<RegisterRow>,
    trend: Vec<TrendPoint>,
}

impl Store {
    pub fn customer_reminder_phone(&self, customer_id: Uuid) -> Result<Option<String>> {
        let owner = self.owner()?;
        self.db
            .query_row(
                "SELECT phone FROM customers WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL",
                params![owner.company_id, customer_id.to_string()],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .ok_or(Error::Invalid("Select a customer from this company."))
    }

    pub fn workspace(&self) -> Result<Workspace> {
        let account = self.active_account()?;
        let company = &account.company_id;
        let (name, state_code, gstin, legal_name, address) = self.db.query_row(
            "SELECT coalesce(trade_name,legal_name),state_code,gstin,legal_name,
                    json_extract(address_json,'$.text') FROM companies WHERE id=?1",
            [company],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )?;
        let taxpayer_type = self.db.query_row(
            "SELECT taxpayer_type FROM taxpayer_registrations WHERE company_id=?1 AND deleted_at IS NULL
             AND effective_on<=date('now','+330 minutes') ORDER BY effective_on DESC LIMIT 1",
            [company], |row| row.get(0),
        ).optional()?;
        let mut parties_query = self.db.prepare(
            "SELECT id,name,state_code,gstin,0,phone,billing_address FROM customers WHERE company_id=?1 AND deleted_at IS NULL
             UNION ALL
             SELECT id,name,state_code,gstin,1,phone,billing_address FROM suppliers WHERE company_id=?1 AND deleted_at IS NULL
             ORDER BY 2,1",
        )?;
        let parties = parties_query
            .query_map([company], |row| {
                Ok(Party {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    state_code: row.get(2)?,
                    gstin: row.get(3)?,
                    phone: row.get(5)?,
                    billing_address: row.get(6)?,
                    kind: if row.get::<_, bool>(4)? {
                        "supplier"
                    } else {
                        "customer"
                    },
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut products_query = self.db.prepare(
            "SELECT p.id,p.name,p.sale_price_paise,p.gst_bps,p.filing_hsn,p.filing_uqc,
              coalesce(sum(l.remaining_milli),0),coalesce(sum(l.remaining_value_paise),0),p.barcode,
              coalesce((SELECT CAST(json_extract(pl.snapshot_json,'$.unitPricePaise') AS INTEGER)
                FROM purchase_lines pl JOIN purchase_bills b ON b.company_id=pl.company_id AND b.id=pl.bill_id
                WHERE pl.company_id=p.company_id AND pl.product_id=p.id AND pl.deleted_at IS NULL
                  AND b.deleted_at IS NULL AND NOT EXISTS (SELECT 1 FROM purchase_bill_cancellations c
                    WHERE c.company_id=b.company_id AND c.bill_id=b.id)
                ORDER BY b.bill_date DESC,b.created_at DESC,b.id DESC,pl.position DESC LIMIT 1),
                CASE WHEN p.opening_milli>0 OR p.opening_unit_cost_paise>0 THEN p.opening_unit_cost_paise END),p.minimum_stock_milli,
              coalesce((SELECT sum(r.quantity_milli) FROM sales_order_reservations r
                JOIN sales_orders o ON o.company_id=r.company_id AND o.id=r.order_id
                WHERE r.company_id=p.company_id AND r.product_id=p.id AND o.status='confirmed' AND o.expires_on>=?2),0),
              coalesce(sum(CASE WHEN l.received_on<=?2 THEN l.remaining_milli ELSE 0 END),0)
             FROM products p LEFT JOIN stock_lots l ON l.company_id=p.company_id AND l.product_id=p.id
              AND l.deleted_at IS NULL AND l.remaining_milli>0
             WHERE p.company_id=?1 AND p.deleted_at IS NULL GROUP BY p.id ORDER BY p.name,p.id",
        )?;
        let products = products_query
            .query_map(params![company,super::sales::quotations::quotation_today().to_string()], |row| {
                let quantity_milli: i64 = row.get(6)?;
                let reserved_milli: i64 = row.get(11)?;
                let on_hand_milli: i64 = row.get(12)?;
                Ok(Product {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    price_paise: row.get(2)?,
                    gst_bps: row.get(3)?,
                    hsn: row.get(4)?,
                    uqc: row.get(5)?,
                    quantity_milli,
                    on_hand_milli,
                    reserved_milli,
                    available_milli: on_hand_milli - reserved_milli,
                    stock_value_paise: row.get(7)?,
                    barcode: row.get(8)?,
                    purchase_price_paise: row.get(9)?,
                    minimum_stock_milli: row.get(10)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut series_query = self.db.prepare(
            "SELECT s.id,s.prefix,y.starts_on,y.ends_before,s.document_kind
             FROM invoice_series s JOIN financial_years y ON y.company_id=s.company_id AND y.id=s.year_id
             WHERE s.company_id=?1 AND s.deleted_at IS NULL
               AND y.deleted_at IS NULL AND y.closed_at IS NULL ORDER BY s.prefix,s.id",
        )?;
        let rows = series_query.query_map([company], |row| {
            Ok((
                row.get::<_, String>(4)?,
                Series {
                    id: row.get(0)?,
                    prefix: row.get(1)?,
                    starts_on: row.get(2)?,
                    ends_before: row.get(3)?,
                },
            ))
        })?;
        let (mut series, mut credit_series) = (Vec::new(), Vec::new());
        for row in rows {
            let (kind, item) = row?;
            match kind.as_str() {
                "sale" => series.push(item),
                "credit_note" => credit_series.push(item),
                _ => {}
            }
        }
        Ok(Workspace {
            invoice_design: super::sales::invoice_design::invoice_design(&self.db, company)?,
            locations: self.stock_locations()?,
            name,
            legal_name,
            address,
            state_code,
            gstin,
            taxpayer_type,
            parties,
            products,
            series,
            credit_series,
        })
    }

    pub fn workspace_period(&self, from: NaiveDate, through: NaiveDate) -> Result<WorkspacePeriod> {
        let account = self.active_account()?;
        validate_workspace_range(from, through)?;
        let tx = self.db.unchecked_transaction()?;
        let bind = params![account.company_id, from.to_string(), through.to_string()];
        let (trend, sales_paise, purchases_paise, documents) = {
            let mut query = tx.prepare(
                "SELECT day,sum(sales),sum(purchases),sum(documents) FROM (
                  SELECT invoice_date AS day,net_paise AS sales,0 AS purchases,1 AS documents FROM sales_invoices
                   WHERE company_id=?1 AND invoice_date BETWEEN ?2 AND ?3 AND deleted_at IS NULL
                  UNION ALL
                  SELECT c.cancellation_date,-s.net_paise,0,0 FROM sales_invoice_cancellations c
                   JOIN sales_invoices s ON s.company_id=c.company_id AND s.id=c.invoice_id
                   WHERE c.company_id=?1 AND c.cancellation_date BETWEEN ?2 AND ?3
                  UNION ALL
                  SELECT note_date,-net_paise,0,1 FROM sales_credit_notes
                   WHERE company_id=?1 AND note_date BETWEEN ?2 AND ?3 AND deleted_at IS NULL
                  UNION ALL
                  SELECT bill_date,0,net_paise,1 FROM purchase_bills
                   WHERE company_id=?1 AND bill_date BETWEEN ?2 AND ?3 AND deleted_at IS NULL
                  UNION ALL
                  SELECT c.cancellation_date,0,-b.net_paise,0 FROM purchase_bill_cancellations c
                   JOIN purchase_bills b ON b.company_id=c.company_id AND b.id=c.bill_id
                   WHERE c.company_id=?1 AND c.cancellation_date BETWEEN ?2 AND ?3
                 ) GROUP BY day ORDER BY day",
            )?;
            let totals = query.query_map(bind, |row| {
                Ok((
                    TrendPoint {
                        date: row.get(0)?,
                        sales_paise: row.get(1)?,
                        purchases_paise: row.get(2)?,
                    },
                    row.get::<_, i64>(3)?,
                ))
            })?;
            let mut amounts = [0i64; 3];
            let mut trend = Vec::new();
            for row in totals {
                let (point, count) = row?;
                for (total, value) in
                    amounts
                        .iter_mut()
                        .zip([point.sales_paise, point.purchases_paise, count])
                {
                    *total = total.checked_add(value).ok_or(Error::Invalid(
                        "A workspace total exceeds the supported range.",
                    ))?;
                }
                trend.push(point);
            }
            (trend, amounts[0], amounts[1], amounts[2])
        };
        let date = through.to_string();
        let (receivable_paise, payable_paise) = tx.query_row(
            "SELECT coalesce(sum(CASE WHEN account_code='trade_receivables' THEN debit_paise-credit_paise END),0),
                    coalesce(sum(CASE WHEN account_code='trade_payables' THEN credit_paise-debit_paise END),0)
             FROM journal_lines WHERE company_id=?1 AND posting_date<=?2 AND deleted_at IS NULL
              AND account_code IN ('trade_receivables','trade_payables')",
            params![account.company_id, date], |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let rows = register_rows(&tx, &account.company_id, from, through, 150, None, None, 0)?;
        tx.commit()?;
        Ok(WorkspacePeriod {
            sales_paise,
            purchases_paise,
            receivable_paise,
            payable_paise,
            documents,
            rows,
            trend,
        })
    }

    pub fn register(&self, from: NaiveDate, through: NaiveDate) -> Result<Vec<RegisterRow>> {
        let account = self.active_account()?;
        validate_workspace_range(from, through)?;
        register_rows(
            &self.db,
            &account.company_id,
            from,
            through,
            -1,
            None,
            None,
            0,
        )
    }
    pub fn search_documents(
        &self,
        query: &str,
        from: Option<NaiveDate>,
        through: Option<NaiveDate>,
        kind: Option<super::document_terms::BillKind>,
        offset: u32,
    ) -> Result<Vec<RegisterRow>> {
        let account = self.active_account()?;
        let query = query.trim();
        if query.len() > 200 {
            return Err(Error::Invalid("Enter a search of up to 200 characters."));
        }
        if query.is_empty() && from.is_none() && through.is_none() {
            return Ok(Vec::new());
        }
        let from = from.unwrap_or(NaiveDate::from_ymd_opt(2017, 7, 1).unwrap());
        let through = through.unwrap_or(NaiveDate::from_ymd_opt(9999, 12, 31).unwrap());
        if from > through {
            return Err(Error::Invalid(
                "Choose a search start date on or before the end date.",
            ));
        }
        register_rows(
            &self.db,
            &account.company_id,
            from,
            through,
            51,
            Some(query),
            kind.map(|value| value.code()),
            offset,
        )
    }
}

fn validate_workspace_range(from: NaiveDate, through: NaiveDate) -> Result<()> {
    period_month(from.with_day(1).expect("every month has a first day"))?;
    period_month(through.with_day(1).expect("every month has a first day"))?;
    if from > through || (through - from).num_days() > 370 {
        return Err(Error::Invalid("Choose a report range of up to one year."));
    }
    Ok(())
}

fn register_rows(
    db: &Connection,
    company: &str,
    from: NaiveDate,
    through: NaiveDate,
    limit: i32,
    search: Option<&str>,
    kind: Option<&str>,
    offset: u32,
) -> Result<Vec<RegisterRow>> {
    let mut query = db.prepare(
        "SELECT id,kind,reference,day,party,total,net,tax,gstin,cancelled,cancellation_date,hsn_codes,due_date FROM (
          SELECT s.id,'sale' AS kind,s.invoice_number AS reference,s.invoice_date AS day,
           coalesce(json_extract(s.snapshot_json,'$.customer.name'),'Customer') AS party,
           s.total_paise AS total,s.created_at AS created,s.net_paise AS net,s.tax_paise AS tax,
           json_extract(s.snapshot_json,'$.customer.gstin') AS gstin,c.created_at AS cancelled,c.cancellation_date,
           (SELECT group_concat(DISTINCT json_extract(l.value,'$.hsnSac')) FROM json_each(s.snapshot_json,'$.lines') l) AS hsn_codes,s.due_date
           FROM sales_invoices s
           LEFT JOIN sales_invoice_cancellations c ON c.company_id=s.company_id AND c.invoice_id=s.id
           WHERE s.company_id=?1 AND s.invoice_date BETWEEN ?2 AND ?3 AND s.deleted_at IS NULL
              UNION ALL
              SELECT b.id,'purchase',json_extract(b.snapshot_json,'$.supplierReference'),b.bill_date,
               coalesce(json_extract(b.snapshot_json,'$.supplier.name'),'Supplier'),b.payable_paise,b.created_at,
           b.net_paise,b.gst_paise,json_extract(b.snapshot_json,'$.supplier.gstin'),c.created_at,c.cancellation_date,
           (SELECT group_concat(DISTINCT json_extract(l.value,'$.hsnSac')) FROM json_each(b.snapshot_json,'$.lines') l),b.due_date
               FROM purchase_bills b LEFT JOIN purchase_bill_cancellations c ON c.company_id=b.company_id AND c.bill_id=b.id AND c.cancellation_date<=?3
               WHERE b.company_id=?1 AND b.bill_date BETWEEN ?2 AND ?3 AND b.deleted_at IS NULL
              UNION ALL
              SELECT n.id,'credit',n.note_number,n.note_date,
               coalesce(json_extract(n.snapshot_json,'$.customer.name'),'Customer'),n.total_paise,n.created_at,
           n.net_paise,n.tax_paise,json_extract(n.snapshot_json,'$.customer.gstin'),NULL,NULL,
           (SELECT group_concat(DISTINCT json_extract(original.value,'$.hsnSac'))
              FROM json_each(n.snapshot_json,'$.lines') l
              JOIN json_each(s.snapshot_json,'$.lines') original ON original.key + 1 = json_extract(l.value,'$.linePosition')),NULL
               FROM sales_credit_notes n JOIN sales_invoices s ON s.company_id=n.company_id AND s.id=n.invoice_id
               WHERE n.company_id=?1 AND n.note_date BETWEEN ?2 AND ?3 AND n.deleted_at IS NULL
              UNION ALL
              SELECT p.id,'payment',coalesce(p.reference,CASE WHEN p.customer_id IS NULL
               THEN 'Supplier payment' ELSE 'Customer receipt' END),p.payment_date,
               coalesce(json_extract(p.snapshot_json,'$.partyName'),'Party'),p.total_paise,p.created_at,
           NULL,NULL,NULL,r.created_at,r.reversal_date,NULL,NULL
               FROM payments p LEFT JOIN payment_reversals r ON r.company_id=p.company_id AND r.payment_id=p.id
               WHERE p.company_id=?1 AND p.payment_date BETWEEN ?2 AND ?3 AND p.deleted_at IS NULL
             ) WHERE (?5 IS NULL OR (kind IN ('sale','purchase') AND
                  instr(lower(reference || ' ' || party),lower(?5))>0))
               AND (?6 IS NULL OR kind=?6)
             ORDER BY day DESC,created DESC,id LIMIT ?4 OFFSET ?7",
        )?;
    let rows = query.query_map(
        params![
            company,
            from.to_string(),
            through.to_string(),
            limit,
            search,
            kind,
            offset
        ],
        |row| {
            Ok(RegisterRow {
                id: row.get(0)?,
                kind: row.get(1)?,
                reference: row.get(2)?,
                date: row.get(3)?,
                party: row.get(4)?,
                total_paise: row.get(5)?,
                net_paise: row.get(6)?,
                tax_paise: row.get(7)?,
                party_gstin: row.get(8)?,
                cancelled_at: row.get(9)?,
                cancellation_date: row.get(10)?,
                hsn_codes: row.get(11)?,
                due_date: row.get(12)?,
            })
        },
    )?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

use std::collections::BTreeMap;

use super::{
    quotations::{self, Quotation, QuoteStatus},
    *,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SalesOrderInput {
    id: Uuid,
    quotation_id: Uuid,
    location_id: Option<Uuid>,
    expires_on: NaiveDate,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SalesOrder {
    pub(super) id: String,
    pub(super) reference: String,
    quotation_id: String,
    quotation: Quotation,
    location_id: Option<String>,
    location_name: String,
    confirmed_on: String,
    expires_on: String,
    status: String,
    invoice_id: Option<String>,
    invoice_number: Option<String>,
}

const ORDER_ROWS: &str = "
    SELECT o.id,o.number,o.quotation_id,o.quote_snapshot,o.location_id,coalesce(l.name,'Main'),
           o.confirmed_on,o.expires_on,o.status,o.invoice_id,s.invoice_number
    FROM sales_orders o
    LEFT JOIN stock_locations l ON l.company_id=o.company_id AND l.id=o.location_id
    LEFT JOIN sales_invoices s ON s.company_id=o.company_id AND s.id=o.invoice_id
    WHERE o.company_id=?1";

fn order_row(row: &Row<'_>, today: &str) -> rusqlite::Result<SalesOrder> {
    let number: i64 = row.get(1)?;
    let snapshot: String = row.get(3)?;
    let quotation = serde_json::from_str(&snapshot).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, Box::new(error))
    })?;
    let expires_on: String = row.get(7)?;
    let mut status: String = row.get(8)?;
    if status == "confirmed" && expires_on.as_str() < today {
        status = "expired".into();
    }
    Ok(SalesOrder {
        id: row.get(0)?,
        reference: format!("SO/{number:06}"),
        quotation_id: row.get(2)?,
        quotation,
        location_id: row.get(4)?,
        location_name: row.get(5)?,
        confirmed_on: row.get(6)?,
        expires_on,
        status,
        invoice_id: row.get(9)?,
        invoice_number: row.get(10)?,
    })
}

fn find_order(db: &Connection, company: &str, id: &str, today: &str) -> Result<Option<SalesOrder>> {
    Ok(db
        .query_row(
            &format!("{ORDER_ROWS} AND o.id=?2"),
            params![company, id],
            |row| order_row(row, today),
        )
        .optional()?)
}

pub(super) fn active_order(
    db: &Connection,
    company: &str,
    quote: Uuid,
    today: NaiveDate,
) -> Result<Option<String>> {
    Ok(db.query_row(
        "SELECT id FROM sales_orders WHERE company_id=?1 AND quotation_id=?2 AND status='confirmed' AND expires_on>=?3",
        params![company,quote.to_string(),today.to_string()], |row| row.get(0),
    ).optional()?)
}

pub(super) fn reserved_quantity(
    db: &Connection,
    company: &str,
    product: &str,
    location: Option<&str>,
    today: &str,
) -> Result<i64> {
    Ok(db.query_row(
        "SELECT coalesce(sum(r.quantity_milli),0)
         FROM sales_order_reservations r JOIN sales_orders o ON o.company_id=r.company_id AND o.id=r.order_id
         WHERE r.company_id=?1 AND r.product_id=?2 AND o.location_id IS ?3 AND o.status='confirmed' AND o.expires_on>=?4",
        params![company,product,location,today], |row| row.get(0),
    )?)
}

impl Posting<'_> {
    pub(super) fn ensure_unreserved_stock(
        &self,
        product: &str,
        location: Option<&str>,
        posting_date: &str,
        quantity: i64,
    ) -> Result<()> {
        let today = quotations::quotation_today().to_string();
        let reserved = reserved_quantity(&self.tx, self.company(), product, location, &today)?;
        if reserved > 0 {
            let cutoff = posting_date.min(&today);
            let on_hand: i64 = self.tx.query_row(
                "SELECT coalesce(sum(remaining_milli),0) FROM stock_lots WHERE company_id=?1 AND product_id=?2
                 AND location_id IS ?3 AND received_on<=?4 AND deleted_at IS NULL",
                params![self.company(),product,location,cutoff], |row| row.get(0),
            )?;
            if quantity > on_hand - reserved {
                return Err(Error::Invalid(
                    "This posting would use stock reserved for a sales order at this warehouse.",
                ));
            }
        }
        Ok(())
    }
}

impl Store {
    pub fn sales_orders(&self) -> Result<Vec<SalesOrder>> {
        let account = self.active_account()?;
        let today = quotations::quotation_today().to_string();
        let mut query = self
            .db
            .prepare(&format!("{ORDER_ROWS} ORDER BY o.number DESC"))?;
        let rows = query.query_map([account.company_id], |row| order_row(row, &today))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn confirm_sales_order(&mut self, input: SalesOrderInput) -> Result<SalesOrder> {
        let p = self.begin_posting()?;
        let today = quotations::quotation_today();
        let date = today.to_string();
        let id = input.id.to_string();
        let quote_id = input.quotation_id.to_string();
        let location = p.location(input.location_id)?;
        let expiry = input.expires_on.to_string();
        if let Some(order) = find_order(&p.tx, p.company(), &id, &date)? {
            if order.quotation_id == quote_id
                && order.location_id == location
                && order.expires_on == expiry
            {
                return Ok(order);
            }
            return Err(Error::Invalid(
                "This request belongs to a different sales order.",
            ));
        }
        if input.expires_on < today {
            return Err(Error::Invalid(
                "Choose today or a later date for the reservation to expire.",
            ));
        }
        let quote = quotations::find(&p.tx, p.company(), input.quotation_id)?;
        if quote.invoice_id.is_some() || quote.effective_status(today) != QuoteStatus::Accepted {
            return Err(Error::Invalid(
                "Select an accepted, unexpired quotation which has not been invoiced.",
            ));
        }
        if active_order(&p.tx, p.company(), input.quotation_id, today)?.is_some() {
            return Err(Error::Invalid(
                "This quotation already has an active sales order.",
            ));
        }
        let mut required = BTreeMap::new();
        for line in &quote.lines {
            let quantity = required.entry(line.product_id.to_string()).or_insert(0);
            *quantity = add(*quantity, line.quantity_milli)?;
        }
        for (product, quantity) in &required {
            let (on_hand,name): (i64,String) = p.tx.query_row(
                "SELECT coalesce((SELECT sum(l.remaining_milli) FROM stock_lots l WHERE l.company_id=p.company_id
                 AND l.product_id=p.id AND l.location_id IS ?3 AND l.received_on<=?4 AND l.deleted_at IS NULL),0),p.name
                 FROM products p WHERE p.company_id=?1 AND p.id=?2 AND p.deleted_at IS NULL",
                params![p.company(),product,location,date], |row| Ok((row.get(0)?,row.get(1)?)),
            ).optional()?.ok_or(Error::Invalid("An item on this quotation is no longer available."))?;
            let reserved =
                reserved_quantity(&p.tx, p.company(), product, location.as_deref(), &date)?;
            if *quantity > on_hand - reserved {
                return Err(Error::InsufficientWarehouseStock(name));
            }
        }
        p.tx.execute(
            "UPDATE sales_orders SET status='expired' WHERE company_id=?1 AND quotation_id=?2
            AND status='confirmed' AND expires_on<?3",
            params![p.company(), quote_id, date],
        )?;
        let number: i64 = p.tx.query_row(
            "SELECT coalesce(max(number),0)+1 FROM sales_orders WHERE company_id=?1",
            [p.company()],
            |row| row.get(0),
        )?;
        p.tx.execute("INSERT INTO sales_orders(company_id,id,number,quotation_id,quote_snapshot,location_id,confirmed_on,expires_on,status)
            VALUES(?1,?2,?3,?4,?5,?6,?7,?8,'confirmed')",
            params![p.company(),id,number,quote_id,json!(quote).to_string(),location,date,expiry])?;
        for (product, quantity) in required {
            p.tx.execute("INSERT INTO sales_order_reservations(company_id,order_id,product_id,quantity_milli) VALUES(?1,?2,?3,?4)",
                params![p.company(),id,product,quantity])?;
        }
        let order = find_order(&p.tx, p.company(), &id, &date)?
            .ok_or(Error::Invalid("Could not read the confirmed sales order."))?;
        p.audit(
            "sales_order",
            &id,
            json!({"reference":order.reference,"quotationId":quote_id,
            "warehouse":order.location_name,"expiresOn":order.expires_on,"status":"confirmed"}),
        )?;
        p.tx.commit()?;
        Ok(order)
    }

    pub fn cancel_sales_order(&mut self, id: Uuid) -> Result<()> {
        let p = self.begin_posting()?;
        let today = quotations::quotation_today().to_string();
        let id = id.to_string();
        let order = find_order(&p.tx, p.company(), &id, &today)?
            .ok_or(Error::Invalid("Select a sales order from this company."))?;
        if order.status == "cancelled" {
            return Ok(());
        }
        if order.status != "confirmed" {
            return Err(Error::Invalid(
                "Only an active sales order can be cancelled.",
            ));
        }
        p.tx.execute(
            "UPDATE sales_orders SET status='cancelled' WHERE company_id=?1 AND id=?2",
            params![p.company(), id],
        )?;
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "cancel",
                entity_type: "sales_order",
                entity_id: &id,
                old: Some(json!({"status":"confirmed"})),
                new: Some(json!({"status":"cancelled","reference":order.reference})),
                reason: None,
            },
        )?;
        p.tx.commit()?;
        Ok(())
    }

    pub fn invoice_from_sales_order(
        &mut self,
        id: Uuid,
        input: SaleInput,
        payment: Option<SalePayment>,
        revision: Option<i64>,
    ) -> Result<PostedSale> {
        let p = self.begin_posting()?;
        let today = quotations::quotation_today().to_string();
        let key = id.to_string();
        let order = find_order(&p.tx, p.company(), &key, &today)?
            .ok_or(Error::Invalid("Select a sales order from this company."))?;
        let request_id = input.request_id.to_string();
        let retry = order.invoice_id.as_deref() == Some(&request_id);
        if !retry {
            if order.status != "confirmed" {
                return Err(Error::Invalid(
                    "This sales order has expired, been cancelled or already invoiced.",
                ));
            }
            let date = input.invoice_date.to_string();
            if date < order.confirmed_on || date > order.expires_on {
                return Err(Error::Invalid(
                    "Choose an invoice date within the reservation period.",
                ));
            }
        }
        if input.location_id.map(|location| location.to_string()) != order.location_id {
            return Err(Error::Invalid(
                "Post the invoice from the warehouse reserved on this sales order.",
            ));
        }
        let quote_id = order
            .quotation_id
            .parse()
            .map_err(|_| Error::Invalid("The original quotation could not be read."))?;
        if !retry {
            // Release this order's hold inside the same transaction that posts its stock issue.
            p.tx.execute(
                "UPDATE sales_orders SET status='fulfilled' WHERE company_id=?1 AND id=?2",
                params![p.company(), key],
            )?;
        }
        let sale = Self::post_quotation_sale(&p, quote_id, input, payment, revision, Some(&order))?;
        if !retry {
            p.tx.execute(
                "UPDATE sales_orders SET invoice_id=?1 WHERE company_id=?2 AND id=?3",
                params![sale.id.to_string(), p.company(), key],
            )?;
            p.audit("sales_order_invoice",&key,json!({"reference":order.reference,"invoiceId":sale.id,"invoiceNumber":sale.invoice_number}))?;
        }
        p.tx.commit()?;
        Ok(sale)
    }
}

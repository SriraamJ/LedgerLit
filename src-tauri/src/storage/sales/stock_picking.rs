use std::collections::{BTreeMap, BTreeSet};

use super::{orders::reserved_quantity, quotations::quotation_today, *};

const STALE: Error = Error::Invalid(
    "The selected batch quantities are no longer available. Review the batch picks again.",
);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StockPickInput {
    location_id: Option<Uuid>,
    date: NaiveDate,
    sales_order_id: Option<Uuid>,
    lines: Vec<RequestedPick>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RequestedPick {
    product_id: Uuid,
    quantity_milli: i64,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PickQuantity {
    lot_id: Uuid,
    quantity_milli: i64,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PickedLot {
    lot_id: String,
    lot_number: i64,
    supplier_batch_number: Option<String>,
    expiry_date: Option<String>,
    quantity_milli: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedPicking {
    available_milli: i64,
    requested_milli: i64,
    expired_milli: i64,
    picks: Vec<PickedLot>,
}

struct AvailableLot {
    id: String,
    lot_number: i64,
    batch_number: Option<String>,
    expiry: Option<String>,
    remaining: i64,
    value: i64,
}

impl AvailableLot {
    fn pick(&self, quantity: i64) -> PickedLot {
        PickedLot {
            lot_id: self.id.clone(),
            lot_number: self.lot_number,
            supplier_batch_number: self.batch_number.clone(),
            expiry_date: self.expiry.clone(),
            quantity_milli: quantity,
        }
    }
}

fn lots(
    db: &Connection,
    company: &str,
    product: &str,
    location: Option<&str>,
    date: &str,
) -> Result<Vec<AvailableLot>> {
    let mut query = db.prepare(
        "SELECT l.id,l.receipt_sequence,b.supplier_batch_number,b.expiry_date,l.remaining_milli,l.remaining_value_paise
         FROM stock_lots l LEFT JOIN supplier_stock_batches b
            ON b.company_id=l.company_id AND b.purchase_line_id=l.supplier_batch_line_id
         WHERE l.company_id=?1 AND l.product_id=?2 AND l.location_id IS ?3 AND l.received_on<=?4
            AND l.remaining_milli>0 AND l.deleted_at IS NULL
         ORDER BY b.expiry_date IS NULL,b.expiry_date,l.received_on,l.receipt_sequence",
    )?;
    let rows = query.query_map(params![company, product, location, date], |r| {
        Ok(AvailableLot {
            id: r.get(0)?,
            lot_number: r.get(1)?,
            batch_number: r.get(2)?,
            expiry: r.get(3)?,
            remaining: r.get(4)?,
            value: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn usable(lot: &AvailableLot, today: &str) -> bool {
    lot.expiry.as_deref().is_none_or(|date| date >= today)
}

impl Store {
    pub fn suggest_stock_picks(&self, input: StockPickInput) -> Result<Vec<SuggestedPicking>> {
        let account = self.active_account()?;
        let company = &account.company_id;
        let today = quotation_today();
        if input.date > today || !(1..=500).contains(&input.lines.len()) {
            return Err(Error::Invalid(
                "Pick stock for a valid posting date and between one and 500 lines.",
            ));
        }
        let date = input.date.to_string();
        let today = today.to_string();
        let location = input.location_id.map(|location| location.to_string());
        if let Some(id) = &location {
            let exists: bool = self.db.query_row(
                "SELECT EXISTS(SELECT 1 FROM stock_locations WHERE company_id=?1 AND id=?2)",
                params![company, id],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(Error::Invalid("Select a warehouse from this company."));
            }
        }
        let own_order = input.sales_order_id.map(|id| id.to_string());
        if let Some(order) = &own_order {
            let valid: bool = self.db.query_row(
                "SELECT EXISTS(SELECT 1 FROM sales_orders WHERE company_id=?1 AND id=?2 AND location_id IS ?3
                    AND status='confirmed' AND expires_on>=?4 AND ?5 BETWEEN confirmed_on AND expires_on)",
                params![company,order,location,today,date], |r| r.get(0),
            )?;
            if !valid {
                return Err(Error::Invalid(
                    "Choose an expiry pick within this sales order's reservation period.",
                ));
            }
        }
        let mut products = BTreeMap::new();
        let mut result = Vec::new();
        for line in input.lines {
            let quantity = amount(i128::from(line.quantity_milli))?;
            if quantity == 0 {
                return Err(Error::Invalid(
                    "Enter positive quantities before suggesting batch picks.",
                ));
            }
            let product = line.product_id.to_string();
            if !products.contains_key(&line.product_id) {
                let active: bool = self.db.query_row("SELECT EXISTS(SELECT 1 FROM products WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL)",
                    params![company,product], |r| r.get(0))?;
                if !active {
                    return Err(Error::Invalid("Select a stock item from this company."));
                }
                let remaining = lots(&self.db, company, &product, location.as_deref(), &date)?;
                let (eligible, expired): (Vec<_>, Vec<_>) =
                    remaining.into_iter().partition(|lot| usable(lot, &today));
                let mut reserved =
                    reserved_quantity(&self.db, company, &product, location.as_deref(), &today)?;
                if let Some(order) = &own_order {
                    let own: i64 = self.db.query_row(
                        "SELECT coalesce(sum(quantity_milli),0) FROM sales_order_reservations
                         WHERE company_id=?1 AND order_id=?2 AND product_id=?3",
                        params![company, order, product],
                        |r| r.get(0),
                    )?;
                    reserved = (reserved - own).max(0);
                }
                let available = (eligible
                    .iter()
                    .map(|lot| i128::from(lot.remaining))
                    .sum::<i128>()
                    - i128::from(reserved))
                .max(0);
                let expired = amount(expired.iter().map(|lot| i128::from(lot.remaining)).sum())?;
                products.insert(line.product_id, (eligible, amount(available)?, expired));
            }
            let (lots, available, expired) = products
                .get_mut(&line.product_id)
                .expect("product availability exists");
            let before = *available;
            let mut remaining = quantity.min(before);
            let mut picks = Vec::new();
            for lot in lots {
                if remaining == 0 {
                    break;
                }
                let taken = remaining.min(lot.remaining);
                if taken == 0 {
                    continue;
                }
                picks.push(lot.pick(taken));
                lot.remaining -= taken;
                remaining -= taken;
            }
            *available -= quantity.min(before);
            result.push(SuggestedPicking {
                available_milli: before,
                requested_milli: quantity,
                expired_milli: *expired,
                picks,
            });
        }
        Ok(result)
    }
}

impl Posting<'_> {
    pub(super) fn issue_picked_stock(
        &self,
        source: &Source,
        product: &str,
        line: Option<&str>,
        quantity: i64,
        destination: Option<&Source>,
        picks: &[PickQuantity],
    ) -> Result<(i64, Vec<PickedLot>)> {
        self.check_stock_order(source, product)?;
        self.ensure_unreserved_stock(product, source.location, source.date, quantity)?;
        let today = quotation_today().to_string();
        let lots: BTreeMap<_, _> = lots(
            &self.tx,
            self.company(),
            product,
            source.location,
            source.date,
        )?
        .into_iter()
        .filter(|lot| usable(lot, &today))
        .map(|lot| (lot.id.clone(), lot))
        .collect();
        let reserved =
            reserved_quantity(&self.tx, self.company(), product, source.location, &today)?;
        let usable = lots
            .values()
            .map(|lot| i128::from(lot.remaining))
            .sum::<i128>()
            - i128::from(reserved);
        if picks.is_empty()
            || i128::from(quantity) > usable
            || picks
                .iter()
                .map(|pick| i128::from(pick.quantity_milli))
                .sum::<i128>()
                != i128::from(quantity)
        {
            return Err(STALE);
        }
        let mut seen = BTreeSet::new();
        let mut cost = 0;
        let mut issued = Vec::new();
        for pick in picks {
            if pick.quantity_milli <= 0 || !seen.insert(pick.lot_id) {
                return Err(STALE);
            }
            let lot = lots
                .get(&pick.lot_id.to_string())
                .filter(|lot| lot.remaining >= pick.quantity_milli)
                .ok_or(STALE)?;
            let value = scaled(pick.quantity_milli, lot.value, lot.remaining)?;
            self.post_lot_issue(
                source,
                product,
                line,
                &lot.id,
                pick.quantity_milli,
                value,
                destination,
            )?;
            cost = add(cost, value)?;
            issued.push(lot.pick(pick.quantity_milli));
        }
        Ok((cost, issued))
    }
}

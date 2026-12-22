use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::{account, validate_range, value, AccountClass};
use crate::storage::{
    sales::{payments::PaymentDirection, quotations::quotation_today, scaled},
    *,
};

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grain {
    Daily,
    Monthly,
    Quarterly,
    Yearly,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupBy {
    Customer,
    Supplier,
    Product,
    Category,
    Salesperson,
    Branch,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DateRange {
    from: NaiveDate,
    through: NaiveDate,
}

impl DateRange {
    fn contains(self, day: NaiveDate) -> bool {
        day >= self.from && day <= self.through
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalyticsInput {
    period: DateRange,
    comparison: DateRange,
    grain: Grain,
    group_by: GroupBy,
}

fn bucket(date: NaiveDate, grain: Grain) -> String {
    let year = if date.month() < 4 {
        date.year() - 1
    } else {
        date.year()
    };
    match grain {
        Grain::Daily => date.to_string(),
        Grain::Monthly => date.format("%Y-%m").to_string(),
        Grain::Quarterly => format!(
            "FY {}–{:02} Q{}",
            year,
            (year + 1) % 100,
            (date.month() + 8) % 12 / 3 + 1
        ),
        Grain::Yearly => format!("FY {}–{:02}", year, (year + 1) % 100),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Sale,
    SaleReturn,
    SaleCancel,
    Purchase,
    PurchaseReturn,
    PurchaseCancel,
}

struct Event {
    kind: Kind,
    date: NaiveDate,
    document_id: String,
    reference: String,
    party_id: String,
    party: String,
    product_id: String,
    product: String,
    category: Option<String>,
    branch: Option<String>,
    salesperson: Option<String>,
    quantity: i64,
    net: i64,
    cost: i64,
    discount: i64,
    purchase_expense: i64,
    invoice_value: i64,
    paid_on_date: i64,
}

impl Event {
    fn sale(&self) -> bool {
        matches!(self.kind, Kind::Sale | Kind::SaleReturn | Kind::SaleCancel)
    }
    fn group(&self, dimension: GroupBy) -> Option<(String, String)> {
        let label = |value: &Option<String>| {
            let name = value.as_deref().unwrap_or("Unassigned");
            (name.to_lowercase(), name.to_string())
        };
        match dimension {
            GroupBy::Customer if self.sale() => Some((self.party_id.clone(), self.party.clone())),
            GroupBy::Supplier if !self.sale() => Some((self.party_id.clone(), self.party.clone())),
            GroupBy::Product => Some((self.product_id.clone(), self.product.clone())),
            GroupBy::Category => Some(label(&self.category)),
            GroupBy::Salesperson if self.sale() => Some(label(&self.salesperson)),
            GroupBy::Branch => Some(label(&self.branch)),
            _ => None,
        }
    }
}

#[derive(Default)]
struct Totals {
    sales: i128,
    purchases: i128,
    returns_sale: i128,
    returns_purchase: i128,
    sold: i128,
    bought: i128,
    cost: i128,
    discounts: i128,
    purchase_expense: i128,
    purchase_landed: i128,
    paid_sales: i128,
    credit_sales: i128,
    paid_purchases: i128,
    credit_purchases: i128,
    invoices: BTreeSet<String>,
    bills: BTreeSet<String>,
    cancelled_invoices: BTreeSet<String>,
    cancelled_bills: BTreeSet<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Metrics {
    sales_paise: i64,
    purchases_paise: i64,
    sale_returns_paise: i64,
    purchase_returns_paise: i64,
    sold_milli: i64,
    bought_milli: i64,
    cost_of_sales_paise: i64,
    discounts_paise: i64,
    purchase_expense_paise: i64,
    paid_sales_paise: i64,
    credit_sales_paise: i64,
    paid_purchases_paise: i64,
    credit_purchases_paise: i64,
    avg_purchase_paise: Option<i64>,
    gross_profit_paise: i64,
    invoices: usize,
    bills: usize,
}

impl Totals {
    fn add(&mut self, e: &Event) -> Result<()> {
        let net = i128::from(e.net);
        let qty = i128::from(e.quantity);
        let sign = if matches!(e.kind, Kind::Sale | Kind::Purchase) {
            1
        } else {
            -1
        };
        let paid =
            if e.invoice_value > 0 && !matches!(e.kind, Kind::SaleReturn | Kind::PurchaseReturn) {
                i128::from(scaled(
                    e.paid_on_date.clamp(0, e.invoice_value),
                    e.net,
                    e.invoice_value,
                )?)
            } else {
                0
            };
        if e.sale() {
            self.sales += sign * net;
            self.sold += sign * qty;
            self.cost += sign * i128::from(e.cost);
            self.discounts += sign * i128::from(e.discount);
            if e.kind == Kind::SaleReturn {
                self.returns_sale += net;
            } else {
                self.paid_sales += sign * paid;
                self.credit_sales += sign * (net - paid);
                if sign > 0 {
                    self.invoices.insert(e.document_id.clone());
                } else {
                    self.cancelled_invoices.insert(e.document_id.clone());
                }
            }
        } else {
            self.purchases += sign * net;
            self.bought += sign * qty;
            self.purchase_expense += sign * i128::from(e.purchase_expense);
            self.purchase_landed += sign * i128::from(e.cost);
            if e.kind == Kind::PurchaseReturn {
                self.returns_purchase += net;
            } else {
                self.paid_purchases += sign * paid;
                self.credit_purchases += sign * (net - paid);
                if sign > 0 {
                    self.bills.insert(e.document_id.clone());
                } else {
                    self.cancelled_bills.insert(e.document_id.clone());
                }
            }
        }
        Ok(())
    }
    fn metrics(self) -> Result<Metrics> {
        let avg = (self.purchase_landed >= 0 && self.bought > 0)
            .then(|| value((self.purchase_landed * 1000 + self.bought / 2) / self.bought))
            .transpose()?;
        Ok(Metrics {
            sales_paise: value(self.sales)?,
            purchases_paise: value(self.purchases)?,
            sale_returns_paise: value(self.returns_sale)?,
            purchase_returns_paise: value(self.returns_purchase)?,
            sold_milli: value(self.sold)?,
            bought_milli: value(self.bought)?,
            cost_of_sales_paise: value(self.cost)?,
            discounts_paise: value(self.discounts)?,
            purchase_expense_paise: value(self.purchase_expense)?,
            paid_sales_paise: value(self.paid_sales)?,
            credit_sales_paise: value(self.credit_sales)?,
            paid_purchases_paise: value(self.paid_purchases)?,
            credit_purchases_paise: value(self.credit_purchases)?,
            avg_purchase_paise: avg,
            gross_profit_paise: value(self.sales - self.cost)?,
            invoices: self.invoices.difference(&self.cancelled_invoices).count(),
            bills: self.bills.difference(&self.cancelled_bills).count(),
        })
    }
}

// Cash/bank allocations dated on the bill date classify the paid portion.
// The open portion and any same-day reversals are measured on the bill date.
const SALES: &str = "
WITH docs AS (
  SELECT i.*,c.cancellation_date,p.name party FROM sales_invoices i
  JOIN customers p ON p.company_id=i.company_id AND p.id=i.customer_id
  LEFT JOIN sales_invoice_cancellations c ON c.company_id=i.company_id AND c.invoice_id=i.id
  WHERE i.company_id=?1 AND i.deleted_at IS NULL
), events AS (
  SELECT id document_id,invoice_date day,'sale' kind,invoice_number reference,NULL note FROM docs WHERE invoice_date BETWEEN ?2 AND ?3
  UNION ALL SELECT id,cancellation_date,'sale_cancel',invoice_number,NULL FROM docs WHERE cancellation_date BETWEEN ?2 AND ?3
  UNION ALL SELECT i.id,n.note_date,'sale_return',n.note_number,n.id FROM docs i JOIN sales_credit_notes n ON n.company_id=i.company_id AND n.invoice_id=i.id
    WHERE n.note_date BETWEEN ?2 AND ?3 AND n.deleted_at IS NULL
)
SELECT e.kind,e.day,e.document_id,e.reference,i.customer_id,i.party,l.product_id,
       coalesce(json_extract(l.snapshot_json,'$.productName'),p.name),json_extract(l.snapshot_json,'$.categoryName'),
       json_extract(i.snapshot_json,'$.branchName'),json_extract(i.snapshot_json,'$.salespersonName'),
       coalesce(c.returned_milli,l.quantity_milli),coalesce(c.net_paise,json_extract(l.snapshot_json,'$.netPaise')),
       CASE WHEN c.id IS NULL THEN coalesce(json_extract(l.snapshot_json,'$.costPaise'),0)
           ELSE coalesce(json_extract(c.snapshot_json,'$.stockRestoredPaise'),0) END,
       CASE WHEN c.id IS NULL THEN coalesce(json_extract(l.snapshot_json,'$.discountPaise'),0)+coalesce(json_extract(l.snapshot_json,'$.specialPriceSavingsPaise'),0) ELSE 0 END,
       i.total_paise,CASE WHEN c.id IS NOT NULL THEN 0 ELSE (
         SELECT coalesce(sum(a.amount_paise),0) FROM payment_allocations a JOIN payments pay ON pay.company_id=a.company_id AND pay.id=a.payment_id
         LEFT JOIN payment_reversals r ON r.company_id=pay.company_id AND r.payment_id=pay.id AND r.reversal_date<=i.invoice_date
         WHERE a.company_id=?1 AND a.sales_invoice_id=i.id AND a.deleted_at IS NULL AND pay.deleted_at IS NULL
           AND pay.payment_date=i.invoice_date AND r.payment_id IS NULL
       ) END
FROM events e JOIN docs i ON i.id=e.document_id
JOIN sales_lines l ON l.company_id=?1 AND l.invoice_id=i.id AND l.deleted_at IS NULL
JOIN products p ON p.company_id=l.company_id AND p.id=l.product_id
LEFT JOIN sales_credit_note_lines c ON c.company_id=?1 AND c.note_id=e.note AND c.sale_line_id=l.id AND c.deleted_at IS NULL
WHERE e.note IS NULL OR c.id IS NOT NULL";

const PURCHASES: &str = "
WITH docs AS (
  SELECT i.*,c.cancellation_date,p.name party FROM purchase_bills i
  JOIN suppliers p ON p.company_id=i.company_id AND p.id=i.supplier_id
  LEFT JOIN purchase_bill_cancellations c ON c.company_id=i.company_id AND c.bill_id=i.id
  WHERE i.company_id=?1 AND i.deleted_at IS NULL
), events AS (
  SELECT id document_id,bill_date day,'purchase' kind,coalesce(json_extract(snapshot_json,'$.supplierReference'),reference_key) reference,NULL note FROM docs
    WHERE bill_date BETWEEN ?2 AND ?3
  UNION ALL SELECT id,cancellation_date,'purchase_cancel',coalesce(json_extract(snapshot_json,'$.supplierReference'),reference_key),NULL FROM docs
    WHERE cancellation_date BETWEEN ?2 AND ?3
  UNION ALL SELECT i.id,n.note_date,'purchase_return',n.reference,n.id FROM docs i JOIN purchase_credit_notes n ON n.company_id=i.company_id AND n.bill_id=i.id
    WHERE n.note_date BETWEEN ?2 AND ?3
)
SELECT e.kind,e.day,e.document_id,e.reference,i.supplier_id,i.party,l.product_id,
       coalesce(json_extract(l.snapshot_json,'$.productName'),p.name),json_extract(l.snapshot_json,'$.categoryName'),
       json_extract(i.snapshot_json,'$.branchName'),coalesce(c.quantity_milli,l.quantity_milli),json_extract(l.snapshot_json,'$.netPaise'),
       l.quantity_milli,CASE WHEN c.credit_note_id IS NOT NULL THEN (
           SELECT coalesce(sum(pc.quantity_milli),0) FROM purchase_credit_lines pc JOIN purchase_credit_notes pn ON pn.company_id=pc.company_id AND pn.id=pc.credit_note_id
           WHERE pc.company_id=?1 AND pc.purchase_line_id=l.id AND (pn.note_date<n.note_date OR (pn.note_date=n.note_date AND pn.rowid<n.rowid))
       ) ELSE 0 END,
       coalesce(json_extract(l.snapshot_json,'$.inventoryValuePaise')-json_extract(l.snapshot_json,'$.netPaise'),0)+coalesce(rc.amount_paise,0),
       i.payable_paise,CASE WHEN c.credit_note_id IS NOT NULL THEN 0 ELSE (
         SELECT coalesce(sum(a.amount_paise),0) FROM payment_allocations a JOIN payments pay ON pay.company_id=a.company_id AND pay.id=a.payment_id
         LEFT JOIN payment_reversals r ON r.company_id=pay.company_id AND r.payment_id=pay.id AND r.reversal_date<=i.bill_date
         WHERE a.company_id=?1 AND a.purchase_bill_id=i.id AND a.deleted_at IS NULL AND pay.deleted_at IS NULL
           AND pay.payment_date=i.bill_date AND r.payment_id IS NULL
       ) END
FROM events e JOIN docs i ON i.id=e.document_id
JOIN purchase_lines l ON l.company_id=?1 AND l.bill_id=i.id AND l.deleted_at IS NULL
JOIN products p ON p.company_id=l.company_id AND p.id=l.product_id
LEFT JOIN purchase_credit_notes n ON n.company_id=?1 AND n.id=e.note
LEFT JOIN purchase_credit_lines c ON c.company_id=?1 AND c.credit_note_id=e.note AND c.purchase_line_id=l.id
LEFT JOIN stock_lots lot ON lot.company_id=?1 AND lot.purchase_line_id=l.id
LEFT JOIN purchase_receipt_costs rc ON rc.company_id=?1 AND rc.lot_id=lot.id
WHERE e.note IS NULL OR c.credit_note_id IS NOT NULL";

fn event_date(date: String) -> Result<NaiveDate> {
    date.parse()
        .map_err(|_| Error::Invalid("A report document date could not be read."))
}

#[derive(Default)]
struct Comparison {
    current: Totals,
    prior: Totals,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ComparisonRow {
    key: String,
    name: String,
    current: Metrics,
    prior: Metrics,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TrendRow {
    label: String,
    sales_paise: i64,
    purchases_paise: i64,
    income_paise: i64,
    expenses_paise: i64,
    profit_paise: i64,
    revenue_growth_bps: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReturnRow {
    date: NaiveDate,
    kind: &'static str,
    reference: String,
    party: String,
    product: String,
    quantity_milli: i64,
    net_paise: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CustomerActivity {
    id: String,
    name: String,
    last_sale: Option<String>,
    inactive_days: Option<i64>,
    invoice_count: i64,
    outstanding_paise: i64,
    overdue_paise: i64,
    limit_paise: Option<i64>,
    current: Metrics,
    prior: Metrics,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BusinessAnalytics {
    period: DateRange,
    comparison: DateRange,
    current: Metrics,
    prior: Metrics,
    groups: Vec<ComparisonRow>,
    trend: Vec<TrendRow>,
    returns: Vec<ReturnRow>,
    customers: Vec<CustomerActivity>,
    aging: [i64; 4],
    stock_movement: Vec<(String, i64, i64)>,
}

fn totals_rows(groups: BTreeMap<(String, String), Comparison>) -> Result<Vec<ComparisonRow>> {
    let mut rows = groups
        .into_iter()
        .map(|((key, name), group)| {
            Ok(ComparisonRow {
                key,
                name,
                current: group.current.metrics()?,
                prior: group.prior.metrics()?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    rows.sort_by(|a, b| {
        (b.current.sales_paise + b.current.purchases_paise)
            .cmp(&(a.current.sales_paise + a.current.purchases_paise))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(rows)
}

impl Store {
    pub fn business_analytics(&self, input: AnalyticsInput) -> Result<BusinessAnalytics> {
        let account_info = self.active_account()?;
        let company = &account_info.company_id;
        validate_range(input.period.from, input.period.through)?;
        validate_range(input.comparison.from, input.comparison.through)?;
        let end = input.period.through.max(input.comparison.through);
        if end > quotation_today() {
            return Err(Error::Invalid("Choose report dates through today."));
        }
        let start = input.period.from.min(input.comparison.from).to_string();
        let end = end.to_string();
        let mut totals = Comparison::default();
        let mut groups = BTreeMap::<(String, String), Comparison>::new();
        let mut customers = HashMap::<String, Comparison>::new();
        let mut trends = BTreeMap::<String, (Totals, i128, i128)>::new();
        let mut returns = Vec::new();
        let mut add_event = |event: Event| -> Result<()> {
            let in_period = input.period.contains(event.date);
            let in_prior = input.comparison.contains(event.date);
            if !in_period && !in_prior {
                return Ok(());
            }
            let add_periods = |dest: &mut Comparison| -> Result<()> {
                if in_period {
                    dest.current.add(&event)?;
                }
                if in_prior {
                    dest.prior.add(&event)?;
                }
                Ok(())
            };
            add_periods(&mut totals)?;
            if let Some(key) = event.group(input.group_by) {
                add_periods(groups.entry(key).or_default())?;
            }
            if event.sale() {
                add_periods(customers.entry(event.party_id.clone()).or_default())?;
            }
            if in_period {
                trends
                    .entry(bucket(event.date, input.grain))
                    .or_default()
                    .0
                    .add(&event)?;
                if matches!(event.kind, Kind::SaleReturn | Kind::PurchaseReturn) {
                    returns.push(ReturnRow {
                        date: event.date,
                        kind: if event.sale() {
                            "Sales return / credit"
                        } else {
                            "Purchase return"
                        },
                        reference: event.reference,
                        party: event.party,
                        product: event.product,
                        quantity_milli: event.quantity,
                        net_paise: event.net,
                    });
                }
            }
            Ok(())
        };
        for is_sale in [true, false] {
            let mut query = self.db.prepare(if is_sale { SALES } else { PURCHASES })?;
            let mut rows = query.query(params![company, start, end])?;
            while let Some(r) = rows.next()? {
                let kind = match r.get::<_, String>(0)?.as_str() {
                    "sale" => Kind::Sale,
                    "sale_return" => Kind::SaleReturn,
                    "sale_cancel" => Kind::SaleCancel,
                    "purchase" => Kind::Purchase,
                    "purchase_return" => Kind::PurchaseReturn,
                    _ => Kind::PurchaseCancel,
                };
                let (
                    salesperson,
                    quantity,
                    net,
                    cost,
                    discount,
                    purchase_expense,
                    invoice_value,
                    paid_on_date,
                ) = if is_sale {
                    (
                        r.get(10)?,
                        r.get(11)?,
                        r.get(12)?,
                        r.get(13)?,
                        r.get(14)?,
                        0,
                        r.get(15)?,
                        r.get(16)?,
                    )
                } else {
                    let qty: i64 = r.get(10)?;
                    let full_net: i64 = r.get(11)?;
                    let bought: i64 = r.get(12)?;
                    let previous: i64 = r.get(13)?;
                    let portion = |amount| -> Result<i64> {
                        if kind == Kind::PurchaseReturn {
                            Ok(scaled(previous + qty, amount, bought)?
                                - scaled(previous, amount, bought)?)
                        } else {
                            Ok(amount)
                        }
                    };
                    let expense = portion(r.get(14)?)?;
                    let net = portion(full_net)?;
                    (
                        None,
                        qty,
                        net,
                        net + expense,
                        0,
                        expense,
                        r.get(15)?,
                        r.get(16)?,
                    )
                };
                add_event(Event {
                    kind,
                    date: event_date(r.get(1)?)?,
                    document_id: r.get(2)?,
                    reference: r.get(3)?,
                    party_id: r.get(4)?,
                    party: r.get(5)?,
                    product_id: r.get(6)?,
                    product: r.get(7)?,
                    category: r.get(8)?,
                    branch: r.get(9)?,
                    salesperson,
                    quantity,
                    net,
                    cost,
                    discount,
                    purchase_expense,
                    invoice_value,
                    paid_on_date,
                })?;
            }
        }
        let from = input.period.from.to_string();
        let through = input.period.through.to_string();
        let mut journal=self.db.prepare("SELECT posting_date,account_code,sum(debit_paise-credit_paise) FROM journal_lines
            WHERE company_id=?1 AND posting_date BETWEEN ?2 AND ?3 AND source_type<>'year_end_close' AND deleted_at IS NULL
            GROUP BY posting_date,account_code")?;
        let mut journal_rows = journal.query(params![company, from, through])?;
        while let Some(r) = journal_rows.next()? {
            let class = account(&r.get::<_, String>(1)?)?.0;
            let amount = i128::from(r.get::<_, i64>(2)?);
            let key = bucket(event_date(r.get(0)?)?, input.grain);
            match class {
                AccountClass::Revenue => trends.entry(key).or_default().1 -= amount,
                AccountClass::CostOfSales | AccountClass::Expense => {
                    trends.entry(key).or_default().2 += amount
                }
                _ => (),
            }
        }
        let mut day = input.period.from;
        while day <= input.period.through {
            trends.entry(bucket(day, input.grain)).or_default();
            let Some(next) = day.succ_opt() else {
                break;
            };
            day = next;
        }
        drop(journal_rows);
        let mut previous_income = None;
        if trends.len() == 1 {
            let mut rows = journal.query(params![
                company,
                input.comparison.from.to_string(),
                input.comparison.through.to_string()
            ])?;
            let mut total = 0i128;
            while let Some(row) = rows.next()? {
                if matches!(account(&row.get::<_, String>(1)?)?.0, AccountClass::Revenue) {
                    total -= i128::from(row.get::<_, i64>(2)?);
                }
            }
            previous_income = Some(total);
        }
        let trend = trends
            .into_iter()
            .map(|(label, (totals, income, expenses))| {
                let revenue_growth_bps = previous_income
                    .filter(|prior| *prior > 0)
                    .map(|prior| value((income - prior) * 10000 / prior))
                    .transpose()?;
                previous_income = Some(income);
                Ok(TrendRow {
                    label,
                    sales_paise: value(totals.sales)?,
                    purchases_paise: value(totals.purchases)?,
                    income_paise: value(income)?,
                    expenses_paise: value(expenses)?,
                    profit_paise: value(income - expenses)?,
                    revenue_growth_bps,
                })
            })
            .collect::<Result<_>>()?;
        returns.sort_by(|a, b| {
            b.date
                .cmp(&a.date)
                .then_with(|| a.reference.cmp(&b.reference))
        });
        let overdue = self.outstanding_documents_export(
            PaymentDirection::CustomerReceipt,
            input.period.through,
            None,
        )?;
        let mut aging = [0i128; 4];
        let mut open = HashMap::<String, (i128, i128)>::new();
        for doc in overdue {
            let entry = open.entry(doc.party_id).or_default();
            let amount = i128::from(doc.outstanding_paise);
            entry.0 += amount;
            let days = doc
                .due_date
                .map(event_date)
                .transpose()?
                .map_or(0, |due| (input.period.through - due).num_days());
            if days > 0 {
                entry.1 += amount;
            }
            aging[if days <= 0 {
                0
            } else if days <= 30 {
                1
            } else if days <= 60 {
                2
            } else {
                3
            }] += amount;
        }
        let mut directory=self.db.prepare(
            "SELECT c.id,c.name,b.credit_limit_paise,max(i.invoice_date),count(CASE WHEN i.invoice_date>=?2 THEN 1 END)
             FROM customers c LEFT JOIN customer_billing_policies b ON b.company_id=c.company_id AND b.customer_id=c.id
             LEFT JOIN sales_invoices i ON i.company_id=c.company_id AND i.customer_id=c.id AND i.invoice_date<=?3 AND i.deleted_at IS NULL
                AND NOT EXISTS(SELECT 1 FROM sales_invoice_cancellations z WHERE z.company_id=i.company_id AND z.invoice_id=i.id AND z.cancellation_date<=?3)
             WHERE c.company_id=?1 AND c.deleted_at IS NULL GROUP BY c.id ORDER BY c.name COLLATE NOCASE",
        )?;
        let mut directory_rows = directory.query(params![company, from, through])?;
        let mut customer_rows = Vec::new();
        while let Some(row) = directory_rows.next()? {
            let id: String = row.get(0)?;
            let amounts = customers.remove(&id).unwrap_or_default();
            let (outstanding, overdue) = open.remove(&id).unwrap_or_default();
            let last_sale: Option<String> = row.get(3)?;
            let inactivity = last_sale
                .clone()
                .map(event_date)
                .transpose()?
                .map(|date| (input.period.through - date).num_days());
            customer_rows.push(CustomerActivity {
                id,
                name: row.get(1)?,
                limit_paise: row.get(2)?,
                last_sale,
                inactive_days: inactivity,
                invoice_count: row.get(4)?,
                outstanding_paise: value(outstanding)?,
                overdue_paise: value(overdue)?,
                current: amounts.current.metrics()?,
                prior: amounts.prior.metrics()?,
            });
        }
        let mut stock=self.db.prepare("SELECT coalesce(w.name,'Main'),
            coalesce(sum(CASE WHEN m.value_paise>0 THEN m.value_paise ELSE 0 END),0),
            coalesce(-sum(CASE WHEN m.value_paise<0 THEN m.value_paise ELSE 0 END),0)
            FROM stock_movements m LEFT JOIN stock_lots l ON l.company_id=m.company_id AND l.id=m.lot_id
            LEFT JOIN stock_locations w ON w.company_id=l.company_id AND w.id=l.location_id
            WHERE m.company_id=?1 AND m.movement_date BETWEEN ?2 AND ?3 AND m.deleted_at IS NULL
            GROUP BY l.location_id ORDER BY w.name")?;
        let moves = stock
            .query_map(params![company, from, through], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(BusinessAnalytics {
            period: input.period,
            comparison: input.comparison,
            current: totals.current.metrics()?,
            prior: totals.prior.metrics()?,
            groups: totals_rows(groups)?,
            trend,
            returns,
            customers: customer_rows,
            aging: [
                value(aging[0])?,
                value(aging[1])?,
                value(aging[2])?,
                value(aging[3])?,
            ],
            stock_movement: moves,
        })
    }
}

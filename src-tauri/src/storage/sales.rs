use super::*;
use chrono::{FixedOffset, Utc};

pub mod advances;
pub mod batch_adjustments;
pub mod business_labels;
pub mod cancellation;
pub mod credit_notes;
pub mod customer_billing;
pub mod customer_follow_ups;
pub mod corrections;
pub mod einvoice;
mod fifo;
pub mod filing;
pub mod invoice_design;
pub mod itc;
pub mod locations;
pub mod master_data;
pub mod opening_balances;
pub mod orders;
pub mod payments;
pub mod product_margins;
pub mod purchase_cancellation;
pub mod purchase_credits;
pub mod purchase_orders;
pub mod purchases;
pub mod quotations;
pub mod reorder;
pub mod refunds;
pub mod reverse_charge;
pub mod stock;
pub mod stock_activity;
pub mod stock_expiry;
pub mod stock_picking;
pub mod warehouse_counts;
pub mod stock_valuation;
pub mod year_end;

pub(super) const MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CustomerInput {
    pub name: String,
    pub state_code: String,
    pub gstin: Option<String>,
    pub billing_address: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProductInput {
    pub name: String,
    pub barcode: Option<String>,
    pub sale_price_paise: i64,
    pub gst_bps: i64,
    pub opening_date: NaiveDate,
    pub opening_milli: i64,
    pub opening_unit_cost_paise: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProductDetailsInput {
    name: String,
    sale_price_paise: i64,
    gst_bps: i64,
    barcode: Option<String>,
    hsn: Option<String>,
    uqc: Option<String>,
    minimum_stock: Option<StockMinimum>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StockMinimum {
    quantity_milli: Option<i64>,
}

fn product_codes<'a>(
    hsn: Option<&'a str>,
    uqc: Option<&str>,
) -> Result<(Option<&'a str>, Option<String>)> {
    match (hsn, uqc) {
        (None, None) => Ok((None, None)),
        (Some(hsn), Some(uqc)) => {
            filing::goods_codes(hsn, uqc).map(|(hsn, uqc)| (Some(hsn), Some(uqc)))
        }
        _ => Err(Error::Invalid("Enter both the HSN and unit code.")),
    }
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum LocalTax {
    Sgst,
    Utgst,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaleInput {
    pub request_id: Uuid,
    pub customer_id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_customer: Option<CustomerInput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub customer_phone: Option<String>,
    pub series_id: Uuid,
    pub invoice_date: NaiveDate,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_date: Option<NaiveDate>,
    pub place_of_supply: String,
    pub local_tax: LocalTax,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location_id: Option<Uuid>,
    pub lines: Vec<SaleLineInput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expiry_picks: Option<Vec<Vec<stock_picking::PickQuantity>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub customer_pricing: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub billing_policy_revision: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credit_override_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub salesperson_id: Option<Uuid>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaleLineInput {
    pub product_id: Uuid,
    pub quantity_milli: i64,
    #[serde(default)]
    pub discount_paise: i64,
    #[serde(default, skip_serializing_if = "SupplyTreatment::is_taxable")]
    pub treatment: SupplyTreatment,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SupplyTreatment {
    #[default]
    Taxable,
    NilRated,
    Exempt,
    NonGst,
}

impl SupplyTreatment {
    fn is_taxable(&self) -> bool {
        *self == Self::Taxable
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostedSale {
    pub id: Uuid,
    pub invoice_number: String,
    pub invoice_date: NaiveDate,
    pub net_paise: i64,
    pub tax_paise: i64,
    pub total_paise: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Customer {
    name: String,
    state_code: String,
    gstin: Option<String>,
    billing_address: String,
}

struct Product {
    name: String,
    price: i64,
    rate: i64,
    opening_date: String,
    filing_hsn: Option<String>,
    filing_uqc: Option<String>,
}

#[derive(Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct Tax {
    cgst_paise: i64,
    sgst_paise: i64,
    utgst_paise: i64,
    igst_paise: i64,
}

impl Tax {
    fn from_components([cgst_paise, sgst_paise, utgst_paise, igst_paise]: [i64; 4]) -> Self {
        Self {
            cgst_paise,
            sgst_paise,
            utgst_paise,
            igst_paise,
        }
    }

    fn amounts(&self) -> [(&'static str, i64); 4] {
        [
            ("output_cgst", self.cgst_paise),
            ("output_sgst", self.sgst_paise),
            ("output_utgst", self.utgst_paise),
            ("output_igst", self.igst_paise),
        ]
    }

    fn add(&mut self, line: &Self) -> Result<()> {
        self.cgst_paise = add(self.cgst_paise, line.cgst_paise)?;
        self.sgst_paise = add(self.sgst_paise, line.sgst_paise)?;
        self.utgst_paise = add(self.utgst_paise, line.utgst_paise)?;
        self.igst_paise = add(self.igst_paise, line.igst_paise)?;
        Ok(())
    }
}

fn amount(value: i128) -> Result<i64> {
    if !(0..=i128::from(MAX_SAFE_INTEGER)).contains(&value) {
        return Err(Error::Invalid(
            "A quantity or amount is outside the supported range.",
        ));
    }
    Ok(value as i64)
}

fn add(first: i64, second: i64) -> Result<i64> {
    amount(i128::from(first) + i128::from(second))
}

// Match the TypeScript invoice calculator's half-up rounding per component.
pub(super) fn scaled(value: i64, multiplier: i64, divisor: i64) -> Result<i64> {
    amount(
        (i128::from(value) * i128::from(multiplier) + i128::from(divisor / 2))
            / i128::from(divisor),
    )
}

fn line_tax(net: i64, rate: i64, interstate: bool, local: LocalTax) -> Result<Tax> {
    if interstate {
        return Ok(Tax {
            igst_paise: scaled(net, rate, 10_000)?,
            ..Tax::default()
        });
    }
    let half = scaled(net, rate, 20_000)?;
    Ok(match local {
        LocalTax::Sgst => Tax {
            cgst_paise: half,
            sgst_paise: half,
            ..Tax::default()
        },
        LocalTax::Utgst => Tax {
            cgst_paise: half,
            utgst_paise: half,
            ..Tax::default()
        },
    })
}

fn state_code(state: &str) -> Result<()> {
    if state.len() != 2 || !state.bytes().all(|byte| byte.is_ascii_digit()) || state == "96" {
        return Err(Error::Invalid("Enter a two-digit GST state code."));
    }
    Ok(())
}

#[cfg(test)]
mod tests;

fn open_year(tx: &Transaction<'_>, company: &str, date: NaiveDate) -> Result<String> {
    let month = date.with_day(1).expect("every month has a first day");
    period_month(month)?;
    let india = FixedOffset::east_opt(19_800).expect("valid India offset");
    if date > Utc::now().with_timezone(&india).date_naive() {
        return Err(Error::Invalid("The posting date cannot be in the future."));
    }
    if find_period(tx, company, &month.to_string())?
        .is_some_and(|period| period.locked_at.is_some())
        || filing::filed_gstr1(tx, company, &month.to_string(), true)?
    {
        return Err(Error::Invalid("This filing period is locked."));
    }
    tx.query_row(
        "SELECT id FROM financial_years WHERE company_id = ?1 AND starts_on <= ?2 AND ends_before > ?2
         AND closed_at IS NULL AND deleted_at IS NULL",
        params![company, date.to_string()], |row| row.get(0),
    ).optional()?.ok_or(Error::Invalid("The posting date must be in an open financial year."))
}

struct Posting<'a> {
    tx: Transaction<'a>,
    owner: Account,
    device: &'a str,
    stamp: String,
}

impl Posting<'_> {
    fn product_barcode<'a>(
        &self,
        raw: Option<&'a str>,
        product_id: Option<&str>,
    ) -> Result<Option<&'a str>> {
        let Some(barcode) = raw.map(str::trim).filter(|code| !code.is_empty()) else {
            return Ok(None);
        };
        if barcode.len() > 128 || barcode.chars().any(char::is_control) {
            return Err(Error::Invalid(
                "Use a barcode of up to 128 bytes without control characters.",
            ));
        }
        let duplicate: bool = self.tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM products WHERE company_id=?1 AND barcode=?2
             AND deleted_at IS NULL AND (?3 IS NULL OR id<>?3))",
            params![self.company(), barcode, product_id],
            |row| row.get(0),
        )?;
        if duplicate {
            return Err(Error::Invalid(
                "This barcode is already assigned to another item in this company.",
            ));
        }
        Ok(Some(barcode))
    }

    fn company(&self) -> &str {
        &self.owner.company_id
    }

    fn next_document_number(&self, year: &str, series: &str, kind: &str) -> Result<String> {
        let (prefix, number): (String, i64) = self
            .tx
            .query_row(
                "SELECT prefix,next_number FROM invoice_series WHERE company_id=?1 AND year_id=?2
             AND id=?3 AND document_kind=?4 AND deleted_at IS NULL",
                params![self.company(), year, series, kind],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or(Error::Invalid(
                "Select a series for this document type and financial year.",
            ))?;
        if number > 999_999 {
            return Err(Error::Invalid(
                "This series is full. Create a new series for this financial year.",
            ));
        }
        Ok(format!("{prefix}/{number:06}"))
    }

    fn advance_series(&self, series: &str) -> Result<()> {
        self.tx.execute(
            "UPDATE invoice_series SET next_number=next_number+1,version=version+1,
             updated_at=?1,device_id=?2 WHERE company_id=?3 AND id=?4",
            params![self.stamp, self.device, self.company(), series],
        )?;
        Ok(())
    }

    fn audit(&self, entity: &str, id: &str, values: Value) -> Result<()> {
        append_audit(
            &self.tx,
            &self.owner,
            &self.stamp,
            self.device,
            AuditChange {
                action: "create",
                entity_type: entity,
                entity_id: id,
                old: None,
                new: Some(values),
                reason: None,
            },
        )
    }

    fn movement(
        &self,
        source: &Source<'_>,
        product: &str,
        lot: &str,
        sale_line: Option<&str>,
        quantity: i64,
        value: i64,
    ) -> Result<String> {
        let id = Uuid::new_v4().to_string();
        self.tx.execute(
            "INSERT INTO stock_movements (id, company_id, product_id, lot_id, sale_line_id, source_type, source_id,
             movement_date, quantity_milli, value_paise, created_at, updated_at, device_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11, ?12)",
            params![
                id,
                self.company(),
                product,
                lot,
                sale_line,
                source.kind,
                source.id,
                source.date,
                quantity,
                value,
                self.stamp,
                self.device
            ],
        )?;
        Ok(id)
    }

    fn journal(&self, source: &Source<'_>, entries: &[JournalEntry<'_>]) -> Result<()> {
        let (debits, credits) = entries.iter().fold((0i128, 0i128), |(d, c), entry| {
            (d + i128::from(entry.2), c + i128::from(entry.3))
        });
        if debits != credits {
            return Err(Error::Invalid("The generated journal does not balance."));
        }
        let mut insert = self.tx.prepare(
            "INSERT INTO journal_lines (id, company_id, source_type, source_id, posting_date,
             account_code, party_id, supplier_id, debit_paise, credit_paise, created_at, updated_at, device_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11, ?12)",
        )?;
        for &(account, party, debit, credit) in entries {
            if debit != 0 || credit != 0 {
                let (customer, supplier) = match party {
                    Some(JournalParty::Customer(id)) => (Some(id), None),
                    Some(JournalParty::Supplier(id)) => (None, Some(id)),
                    None => (None, None),
                };
                insert.execute(params![
                    Uuid::new_v4().to_string(),
                    self.company(),
                    source.kind,
                    source.id,
                    source.date,
                    account,
                    customer,
                    supplier,
                    debit,
                    credit,
                    self.stamp,
                    self.device
                ])?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum JournalParty<'a> {
    Customer(&'a str),
    Supplier(&'a str),
}

type JournalEntry<'a> = (&'a str, Option<JournalParty<'a>>, i64, i64);

struct Source<'a> {
    location: Option<&'a str>,
    kind: &'static str,
    id: &'a str,
    date: &'a str,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SalePayment {
    cash_request_id: Uuid,
    bank_request_id: Uuid,
    cash_paise: i64,
    bank_paise: i64,
}

impl Store {
    fn begin_posting(&mut self) -> Result<Posting<'_>> {
        let owner = self.owner()?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        Ok(Posting {
            tx,
            owner,
            device: &self.device_id,
            stamp: now(),
        })
    }

    pub fn create_customer(&mut self, input: CustomerInput) -> Result<Uuid> {
        let p = self.begin_posting()?;
        let id = Uuid::new_v4();
        Self::insert_customer(&p, id, &input)?;
        p.tx.commit()?;
        Ok(id)
    }

    fn insert_customer(p: &Posting<'_>, id: Uuid, input: &CustomerInput) -> Result<()> {
        state_code(&input.state_code)?;
        let name = required(
            &input.name,
            200,
            "Enter a customer name of up to 200 bytes.",
        )?;
        let address = required(
            &input.billing_address,
            1000,
            "Enter a billing address of up to 1,000 bytes.",
        )?;
        let gstin = input
            .gstin
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| gstin(value, &input.state_code))
            .transpose()?;
        p.tx.execute(
            "INSERT INTO customers (id, company_id, name, state_code, gstin, billing_address,
             created_at, updated_at, device_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8)",
            params![
                id.to_string(),
                p.company(),
                name,
                input.state_code,
                gstin,
                address,
                p.stamp,
                p.device
            ],
        )?;
        p.audit(
            "customer",
            &id.to_string(),
            json!({"name": name, "stateCode": input.state_code,
            "gstin": gstin, "billingAddress": address}),
        )?;
        Ok(())
    }

    pub fn create_product(&mut self, input: ProductInput) -> Result<Uuid> {
        self.create_product_with_codes(input, None, None)
    }

    pub fn create_product_with_codes(
        &mut self,
        input: ProductInput,
        hsn: Option<&str>,
        uqc: Option<&str>,
    ) -> Result<Uuid> {
        self.create_product_with_minimum(input, hsn, uqc, None)
    }

    pub fn create_product_with_minimum(
        &mut self,
        input: ProductInput,
        hsn: Option<&str>,
        uqc: Option<&str>,
        minimum_stock_milli: Option<i64>,
    ) -> Result<Uuid> {
        let p = self.begin_posting()?;
        let id = Self::insert_product(&p, input, hsn, uqc, minimum_stock_milli)?;
        p.tx.commit()?;
        Ok(id)
    }

    fn insert_product(
        p: &Posting<'_>,
        input: ProductInput,
        hsn: Option<&str>,
        uqc: Option<&str>,
        minimum_stock_milli: Option<i64>,
    ) -> Result<Uuid> {
        if let Some(minimum) = minimum_stock_milli {
            amount(i128::from(minimum))?;
        }
        let name = required(&input.name, 200, "Enter a product name of up to 200 bytes.")?;
        let barcode = p.product_barcode(input.barcode.as_deref(), None)?;
        let (hsn, uqc) = product_codes(hsn, uqc)?;
        for value in [
            input.sale_price_paise,
            input.opening_milli,
            input.opening_unit_cost_paise,
        ] {
            amount(i128::from(value))?;
        }
        if !(0..=10_000).contains(&input.gst_bps) {
            return Err(Error::Invalid(
                "Enter a GST rate from 0 to 10,000 basis points.",
            ));
        }
        open_year(&p.tx, p.company(), input.opening_date)?;
        let id = Uuid::new_v4();
        let id_text = id.to_string();
        let date = input.opening_date.to_string();
        p.tx.execute(
            "INSERT INTO products (id, company_id, name, sale_price_paise, gst_bps, opening_date,
             opening_milli, opening_unit_cost_paise, created_at, updated_at, device_id, barcode,filing_hsn,filing_uqc)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, ?10, ?11,?12,?13)",
            params![
                id_text,
                p.company(),
                name,
                input.sale_price_paise,
                input.gst_bps,
                date,
                input.opening_milli,
                input.opening_unit_cost_paise,
                p.stamp,
                p.device,
                barcode,hsn,uqc
            ],
        )?;
        if let Some(minimum) = minimum_stock_milli {
            p.tx.execute(
                "UPDATE products SET minimum_stock_milli=?1 WHERE company_id=?2 AND id=?3",
                params![minimum, p.company(), id_text],
            )?;
        }
        if input.opening_milli > 0 {
            let value = scaled(input.opening_milli, input.opening_unit_cost_paise, 1_000)?;
            let source = Source {
                location: None,
                kind: "opening_stock",
                id: &id_text,
                date: &date,
            };
            p.receive_stock(&source, &id_text, None, None, input.opening_milli, value)?;
            p.journal(
                &source,
                &[
                    ("inventory", None, value, 0),
                    ("opening_equity", None, 0, value),
                ],
            )?;
        }
        p.audit(
            "product",
            &id_text,
            json!({"name": name, "salePricePaise": input.sale_price_paise,
            "gstBps": input.gst_bps, "openingDate": date, "openingMilli": input.opening_milli,
            "openingUnitCostPaise": input.opening_unit_cost_paise, "barcode": barcode,"hsn":hsn,"uqc":uqc,
            "minimumStockMilli":minimum_stock_milli}),
        )?;
        Ok(id)
    }

    pub fn update_product_details(
        &mut self,
        product_id: Uuid,
        input: ProductDetailsInput,
    ) -> Result<()> {
        let p = self.begin_posting()?;
        let id = product_id.to_string();
        let name = required(&input.name, 200, "Enter a product name of up to 200 bytes.")?;
        amount(i128::from(input.sale_price_paise))?;
        if !(0..=10_000).contains(&input.gst_bps) {
            return Err(Error::Invalid("Enter a GST rate between 0% and 100%."));
        }
        let barcode = p.product_barcode(input.barcode.as_deref(), Some(&id))?;
        let (hsn, uqc) = product_codes(input.hsn.as_deref(), input.uqc.as_deref())?;
        let old = p.tx.query_row(
            "SELECT name,sale_price_paise,gst_bps,barcode,filing_hsn,filing_uqc,minimum_stock_milli FROM products
             WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL",params![p.company(),id], |r| Ok(json!({
               "name":r.get::<_,String>(0)?,"salePricePaise":r.get::<_,i64>(1)?,"gstBps":r.get::<_,i64>(2)?,
               "barcode":r.get::<_,Option<String>>(3)?,"hsn":r.get::<_,Option<String>>(4)?,"uqc":r.get::<_,Option<String>>(5)?, "minimumStockMilli":r.get::<_,Option<i64>>(6)?,
             })),
        ).optional()?.ok_or(Error::Invalid("Select a stock item from this company."))?;
        let minimum = input
            .minimum_stock
            .map(|value| value.quantity_milli)
            .unwrap_or_else(|| old["minimumStockMilli"].as_i64());
        if let Some(minimum) = minimum {
            amount(i128::from(minimum))?;
        }
        let new = json!({"name":name,"salePricePaise":input.sale_price_paise,"gstBps":input.gst_bps,"barcode":barcode,"hsn":hsn,"uqc":uqc,"minimumStockMilli":minimum});
        if old == new {
            return Ok(());
        }
        p.tx.execute("UPDATE products SET name=?1,sale_price_paise=?2,gst_bps=?3,barcode=?4,filing_hsn=?5,filing_uqc=?6,
                      updated_at=?7,device_id=?8,version=version+1,minimum_stock_milli=?11 WHERE company_id=?9 AND id=?10",
            params![name,input.sale_price_paise,input.gst_bps,barcode,hsn,uqc,p.stamp,p.device,p.company(),id,minimum])?;
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "update",
                entity_type: "product",
                entity_id: &id,
                old: Some(old),
                new: Some(new),
                reason: None,
            },
        )?;
        p.tx.commit()?;
        Ok(())
    }

    pub fn set_product_barcode(&mut self, product_id: Uuid, barcode: Option<String>) -> Result<()> {
        let p = self.begin_posting()?;
        let id = product_id.to_string();
        let previous: Option<String> =
            p.tx.query_row(
                "SELECT barcode FROM products WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL",
                params![p.company(), id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(Error::Invalid("Select a stock item from this company."))?;
        let barcode = p.product_barcode(barcode.as_deref(), Some(&id))?;
        if previous.as_deref() == barcode {
            return Ok(());
        }
        p.tx.execute(
            "UPDATE products SET barcode=?1,updated_at=?2,device_id=?3,version=version+1 WHERE company_id=?4 AND id=?5",
            params![barcode,p.stamp,p.device,p.company(),id],
        )?;
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "update",
                entity_type: "product",
                entity_id: &id,
                old: Some(json!({"barcode": previous})),
                new: Some(json!({"barcode": barcode})),
                reason: None,
            },
        )?;
        p.tx.commit()?;
        Ok(())
    }

    pub fn create_invoice_series(&mut self, date: NaiveDate, prefix: &str) -> Result<Uuid> {
        self.create_document_series(date, prefix, "sale")
    }

    fn create_document_series(
        &mut self,
        date: NaiveDate,
        prefix: &str,
        kind: &str,
    ) -> Result<Uuid> {
        let p = self.begin_posting()?;
        let year = open_year(&p.tx, p.company(), date)?;
        let prefix = prefix.trim().to_ascii_uppercase();
        if prefix.is_empty()
            || prefix.len() > 8
            || !prefix
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'/'))
        {
            return Err(Error::Invalid(
                "Enter a prefix of one to eight letters, digits, hyphens, or slashes.",
            ));
        }
        if p.tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM invoice_series WHERE company_id=?1 AND year_id=?2 AND prefix=?3)",
            params![p.company(), year, prefix], |row| row.get::<_, bool>(0),
        )? {
            return Err(Error::Invalid("That prefix already has a series for this financial year."));
        }
        let id = Uuid::new_v4();
        p.tx.execute(
            "INSERT INTO invoice_series (id, company_id, year_id, prefix, document_kind, created_at, updated_at, device_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7)",
            params![id.to_string(), p.company(), year, prefix, kind, p.stamp, p.device],
        )?;
        p.audit(
            "invoice_series",
            &id.to_string(),
            json!({"financialYearId": year, "prefix": prefix, "documentKind": kind, "nextNumber": 1}),
        )?;
        p.tx.commit()?;
        Ok(id)
    }

    pub fn post_sale(&mut self, input: SaleInput) -> Result<PostedSale> {
        self.post_sale_with_payment(input, None)
    }

    pub fn post_sale_with_payment(
        &mut self,
        input: SaleInput,
        payment: Option<SalePayment>,
    ) -> Result<PostedSale> {
        self.post_sale_transaction(input, payment, None)
    }

    pub fn post_sale_transaction(
        &mut self,
        input: SaleInput,
        payment: Option<SalePayment>,
        draft_revision: Option<i64>,
    ) -> Result<PostedSale> {
        let p = self.begin_posting()?;
        let sale = Self::post_sale_in(&p, input, payment, draft_revision, None, None)?;
        p.tx.commit()?;
        Ok(sale)
    }

    fn post_sale_in(
        p: &Posting<'_>,
        input: SaleInput,
        payment: Option<SalePayment>,
        draft_revision: Option<i64>,
        quotation: Option<&quotations::Quotation>,
        order: Option<&orders::SalesOrder>,
    ) -> Result<PostedSale> {
        let id = input.request_id.to_string();
        let request = match (&payment, quotation, order) {
            (_, Some(quote), Some(order)) => json!({"sale":&input,"payment":payment,"quotationId":quote.id,"salesOrderId":order.id}).to_string(),
            (_, Some(quote), None) => json!({"sale":&input,"payment":payment,"quotationId":quote.id}).to_string(),
            (Some(payment), None, _) => json!({"sale":&input,"payment":payment}).to_string(),
            (None, None, _) => serde_json::to_string(&input).expect("sale input serializes"),
        };
        if let Some((previous_request, snapshot)) = p.tx.query_row(
            "SELECT request_json, snapshot_json FROM sales_invoices WHERE company_id=?1 AND id=?2",
            params![p.company(), id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        ).optional()? {
            if previous_request != request {
                return Err(Error::Invalid("This request ID was already used for a different sale."));
            }
            return serde_json::from_str(&snapshot)
                .map_err(|_| Error::Invalid("The saved invoice snapshot could not be read."));
        }
        if let Some(revision) = draft_revision {
            super::transaction_drafts::consume_draft(
                &p.tx,
                p.company(),
                &id,
                super::transaction_drafts::DraftKind::Sale,
                revision,
            )?;
        }
        if input.lines.is_empty() || input.lines.len() > 500 {
            return Err(Error::Invalid("Enter between 1 and 500 invoice lines."));
        }
        if input.expiry_picks.as_ref().is_some_and(|picks| picks.len() != input.lines.len()) {
            return Err(Error::Invalid("Review the batch picks again for these invoice lines."));
        }
        state_code(&input.place_of_supply)?;
        super::document_terms::validate_due_date(input.invoice_date, input.due_date)?;
        let date = input.invoice_date.to_string();
        let year = open_year(&p.tx, p.company(), input.invoice_date)?;
        let series = input.series_id.to_string();
        let invoice_number = p.next_document_number(&year, &series, "sale")?;
        let phone = input
            .customer_phone
            .as_deref()
            .map(|value| {
                let value = value.trim();
                let digits = value.strip_prefix("+91").unwrap_or(value);
                if digits.len() != 10 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                    return Err(Error::Invalid("Enter a 10-digit customer phone number."));
                }
                Ok(format!("+91{digits}"))
            })
            .transpose()?;
        let customer_id = if let Some(customer) = &input.new_customer {
            if phone.is_none() || !input.customer_id.is_nil() {
                return Err(Error::Invalid(
                    "Enter a phone number and details for the new customer.",
                ));
            }
            Self::insert_customer(&p, input.request_id, customer)?;
            p.tx.execute(
                "UPDATE customers SET phone=?1 WHERE company_id=?2 AND id=?3",
                params![phone, p.company(), id],
            )?;
            input.request_id.to_string()
        } else {
            input.customer_id.to_string()
        };
        let customer =
            p.tx.query_row(
                "SELECT name, state_code, gstin, billing_address FROM customers
             WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL",
                params![p.company(), customer_id],
                |row| {
                    Ok(Customer {
                        name: row.get(0)?,
                        state_code: row.get(1)?,
                        gstin: row.get(2)?,
                        billing_address: row.get(3)?,
                    })
                },
            )
            .optional()?
            .ok_or(Error::Invalid("Select a customer from this company."))?;
        let policy = customer_billing::policy(&p.tx,p.company(),&customer_id)?;
        if input.billing_policy_revision.is_some_and(|revision| revision != policy.revision) {
            return Err(Error::Invalid("Customer billing settings changed. Review the refreshed settings before posting."));
        }
        let due_date = policy.due_date(input.invoice_date,input.due_date)?;
        let branch = business_labels::label(&p.tx,p.company(),input.branch_id,business_labels::LabelKind::Branch)?;
        let salesperson = business_labels::label(&p.tx,p.company(),input.salesperson_id,business_labels::LabelKind::Employee)?;
        let (supplier_state, supplier_gstin, supplier_name, supplier_address): (String, Option<String>, String, Option<String>) = p.tx.query_row(
            "SELECT state_code,gstin,legal_name,json_extract(address_json,'$.text') FROM companies WHERE id=?1",
            [p.company()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
        let taxpayer: String =
            p.tx.query_row(
                "SELECT taxpayer_type FROM taxpayer_registrations
             WHERE company_id=?1 AND effective_on<=?2 AND deleted_at IS NULL
             ORDER BY effective_on DESC LIMIT 1",
                params![p.company(), date],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(Error::Invalid(
                "No taxpayer status is recorded for this invoice date.",
            ))?;
        let interstate = supplier_state != input.place_of_supply;
        if taxpayer == "composition" && interstate {
            return Err(Error::Invalid(
                "A composition taxpayer cannot post an interstate outward sale.",
            ));
        }
        let taxable = input.lines.iter().any(|line| line.treatment.is_taxable());
        let table8 = input.lines.iter().any(|line| !line.treatment.is_taxable());
        let document_type = match taxpayer.as_str() {
            "regular" => {
                if supplier_gstin.is_none() {
                    return Err(Error::Invalid("A registered supplier must have a GSTIN."));
                }
                if taxable && table8 && customer.gstin.is_some() {
                    return Err(Error::Invalid(
                        "Post taxable and non-taxable lines on separate documents for registered customers.",
                    ));
                }
                match (taxable, table8) {
                    (false, _) => "bill_of_supply",
                    (true, true) => "invoice_cum_bill_of_supply",
                    (true, false) => "tax_invoice",
                }
            }
            "composition" => "bill_of_supply",
            _ => "sale_receipt",
        };

        let location = p.location(input.location_id)?;
        let source = Source {
            location: location.as_deref(),
            kind: "sales_invoice",
            id: &id,
            date: &date,
        };
        let mut lines = Vec::with_capacity(input.lines.len());
        let mut net = 0;
        let mut tax = Tax::default();
        let mut cost = 0;
        let mut order_quantities = HashMap::<Uuid,i64>::new();
        if quotation.is_none() && input.customer_pricing.unwrap_or(true) {
            for line in &input.lines {
                let quantity=order_quantities.entry(line.product_id).or_default();
                *quantity = add(*quantity,amount(i128::from(line.quantity_milli))?)?;
            }
        }
        for (index, line) in input.lines.iter().enumerate() {
            let quote_line = quotation.map(|quote| &quote.lines[index]);
            let priced = p.price_and_issue(
                &source,
                line,
                taxpayer == "regular",
                interstate,
                input.local_tax,
                quote_line.map(|line| line.unit_price_paise),
                input.expiry_picks.as_ref().map(|picks| picks[index].as_slice()),
                order_quantities.get(&line.product_id).and_then(|quantity| policy.price_rule(line.product_id,*quantity)),
            )?;
            if quote_line.is_some_and(|quoted| !quoted.matches(&priced)) {
                return Err(Error::Invalid("Tax or item details changed since the quotation. Duplicate and review the quotation before posting."));
            }
            net = add(net, priced.net_paise)?;
            tax.add(&priced.tax)?;
            cost = add(cost, priced.cost_paise)?;
            lines.push(priced);
        }
        let tax_total = tax
            .amounts()
            .into_iter()
            .try_fold(0, |sum, (_, value)| add(sum, value))?;
        let sale = PostedSale {
            id: input.request_id,
            invoice_number,
            invoice_date: input.invoice_date,
            net_paise: net,
            tax_paise: tax_total,
            total_paise: add(net, tax_total)?,
        };
        let mut snapshot = json!(sale);
        let paid = payment.as_ref().map_or(Ok(0),|receipt| add(amount(i128::from(receipt.cash_paise))?,amount(i128::from(receipt.bank_paise))?))?;
        let credit = policy.check_credit(p,&customer_id,(sale.total_paise-paid).max(0),input.credit_override_reason.as_deref())?;
        if let Some(record)=&credit { snapshot["creditLimit"]=record.clone(); }
        if let Some(term)=policy.term_snapshot() { snapshot["paymentTerm"]=term; }
        if quotation.is_none() && input.customer_pricing == Some(false) {
            snapshot["customerPricing"] = json!(false);
        }
        if let Some(branch)=branch {
            snapshot["branchName"]=json!(branch);
            snapshot["branchId"]=json!(input.branch_id);
        }
        if let Some(salesperson)=salesperson {
            snapshot["salespersonName"]=json!(salesperson);
            snapshot["salespersonId"]=json!(input.salesperson_id);
        }
        snapshot["customer"] = json!(customer);
        if let Some(due_date) = due_date {
            snapshot["dueDate"] = json!(due_date);
        }
        snapshot["customer"]["registered"] = json!(customer.gstin.is_some());
        if let Some(phone) = phone {
            snapshot["customer"]["phone"] = json!(phone);
        }
        snapshot["supplierGstin"] = json!(supplier_gstin);
        snapshot["supplierName"] = json!(supplier_name);
        snapshot["supplierAddress"] = json!(supplier_address);
        snapshot["supplierStateCode"] = json!(supplier_state);
        snapshot["documentType"] = json!(document_type);
        snapshot["taxpayerType"] = json!(taxpayer);
        snapshot["placeOfSupply"] = json!(input.place_of_supply);
        snapshot["locationId"] = json!(location);
        snapshot["tax"] = json!(tax);
        snapshot["lines"] = json!(lines);
        if let Some(quote) = quotation {
            snapshot["quotationReference"] = json!(quote.reference);
        }
        if let Some(order) = order {
            snapshot["salesOrderReference"] = json!(order.reference);
        }
        if let Some(payment) = &payment {
            snapshot["payment"] =
                json!({"cashPaise":payment.cash_paise,"bankPaise":payment.bank_paise});
        }
        p.tx.execute(
            "INSERT INTO sales_invoices (id, company_id, year_id, series_id, customer_id, invoice_number,
             invoice_date, request_json, snapshot_json, net_paise, tax_paise, total_paise,
             created_at, updated_at, device_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13, ?14)",
            params![id, p.company(), year, series, customer_id, sale.invoice_number, date, request,
                    snapshot.to_string(), net, tax_total, sale.total_paise, p.stamp, p.device],
        )?;
        if let Some(due_date) = due_date {
            p.tx.execute(
                "UPDATE sales_invoices SET due_date=?1 WHERE company_id=?2 AND id=?3",
                params![due_date.to_string(), p.company(), id],
            )?;
        }
        for (index, line) in lines.iter().enumerate() {
            p.tx.execute(
                "INSERT INTO sales_lines (id, company_id, invoice_id, product_id, position,
                 quantity_milli, snapshot_json, created_at, updated_at, device_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?9)",
                params![
                    line.id,
                    p.company(),
                    id,
                    line.product_id,
                    (index + 1) as i64,
                    line.quantity_milli,
                    json!(line).to_string(),
                    p.stamp,
                    p.device
                ],
            )?;
        }
        let mut journal = vec![
            (
                "trade_receivables",
                Some(JournalParty::Customer(&customer_id)),
                sale.total_paise,
                0,
            ),
            ("sales", None, 0, net),
            ("cost_of_goods_sold", None, cost, 0),
            ("inventory", None, 0, cost),
        ];
        journal.extend(
            tax.amounts()
                .into_iter()
                .map(|(account, value)| (account, None, 0, value)),
        );
        p.journal(&source, &journal)?;
        p.advance_series(&series)?;
        p.audit("sales_invoice", &id, snapshot)?;
        if let Some(overridden) = credit {
            if let Some(reason) = overridden["overrideReason"].as_str() {
                append_audit(&p.tx, &p.owner, &p.stamp, p.device, AuditChange {
                    action: "create", entity_type: "customer_credit_override", entity_id: &id,
                    old: None, new: Some(json!({"customerId": customer_id, "credit": overridden})),
                    reason: Some(reason),
                })?;
            }
        }
        if let Some(payment) = payment {
            Self::post_invoice_payment(
                &p,
                input.request_id,
                &customer_id,
                input.invoice_date,
                payment,
            )?;
        }
        Ok(sale)
    }

    pub fn sales_invoice(&self, id: Uuid) -> Result<Value> {
        let account = self.active_account()?;
        let (snapshot, customer, due_date, series): (String, String, Option<String>, String) = self
            .db
            .query_row(
                "SELECT CASE WHEN c.invoice_id IS NULL THEN s.snapshot_json
                    ELSE json_set(s.snapshot_json,'$.cancellation',json_object(
                      'date',c.cancellation_date,'reason',c.reason,'cancelledAt',c.created_at))
                  END,s.customer_id,s.due_date,s.series_id
                 FROM sales_invoices s LEFT JOIN sales_invoice_cancellations c
                   ON c.company_id=s.company_id AND c.invoice_id=s.id
                 WHERE s.company_id=?1 AND s.id=?2",
                params![account.company_id, id.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?
            .ok_or(Error::Invalid(
                "The sales invoice was not found in this company.",
            ))?;
        let mut snapshot: Value = serde_json::from_str(&snapshot)
            .map_err(|_| Error::Invalid("The saved invoice snapshot could not be read."))?;
        snapshot["customerId"] = json!(customer);
        snapshot["seriesId"] = json!(series);
        snapshot["dueDate"] = json!(due_date);
        corrections::document_links(&self.db, &account.company_id, "sale", id, &mut snapshot)?;
        Ok(snapshot)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PricedLine {
    id: String,
    product_id: String,
    product_name: String,
    hsn_sac: Option<String>,
    uqc: Option<String>,
    quantity_milli: i64,
    unit_price_paise: i64,
    discount_paise: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    manual_discount_paise: Option<i64>,
    gst_bps: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    category_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    special_price_savings_paise: Option<i64>,
    #[serde(skip_serializing_if = "SupplyTreatment::is_taxable")]
    treatment: SupplyTreatment,
    net_paise: i64,
    cost_paise: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    picked_lots: Vec<stock_picking::PickedLot>,
    tax: Tax,
}

impl Posting<'_> {
    fn price_and_issue(
        &self,
        source: &Source<'_>,
        line: &SaleLineInput,
        charge: bool,
        interstate: bool,
        local: LocalTax,
        quoted_price: Option<i64>,
        expiry_picks: Option<&[stock_picking::PickQuantity]>,
        customer_rule: Option<(Option<i64>,Option<i64>)>,
    ) -> Result<PricedLine> {
        let id = line.product_id.to_string();
        let quantity = amount(i128::from(line.quantity_milli))?;
        let discount = amount(i128::from(line.discount_paise))?;
        if quantity == 0 {
            return Err(Error::Invalid(
                "Invoice quantities must be greater than zero.",
            ));
        }
        let product = self
            .tx
            .query_row(
                "SELECT name, sale_price_paise, gst_bps, opening_date, filing_hsn, filing_uqc
             FROM products WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL",
                params![self.company(), id],
                |row| {
                    Ok(Product {
                        name: row.get(0)?,
                        price: row.get(1)?,
                        rate: row.get(2)?,
                        opening_date: row.get(3)?,
                        filing_hsn: row.get(4)?,
                        filing_uqc: row.get(5)?,
                    })
                },
            )
            .optional()?
            .ok_or(Error::Invalid(
                "An invoice product was not found in this company.",
            ))?;
        if product.opening_date.as_str() > source.date {
            return Err(Error::Invalid(
                "The invoice predates the opening stock for a product.",
            ));
        }
        let price = quoted_price.or(customer_rule.and_then(|rule| rule.0)).unwrap_or(product.price);
        let gross = scaled(quantity, price, 1_000)?;
        let discount = add(discount,scaled(gross,customer_rule.and_then(|rule| rule.1).unwrap_or(0),10000)?)?;
        let special_price_savings_paise = customer_rule.and_then(|rule| rule.0)
            .filter(|_| price < product.price).map(|_| scaled(quantity,product.price,1000).map(|standard| standard-gross)).transpose()?;
        let net = gross - discount;
        if net < 0 {
            return Err(Error::Invalid(
                "An invoice discount exceeds the line price.",
            ));
        }
        let rate = if charge && line.treatment.is_taxable() {
            product.rate
        } else {
            0
        };
        let tax = line_tax(net, rate, interstate, local)?;
        let line_id = Uuid::new_v4().to_string();
        let (cost, picked_lots) = if let Some(picks) = expiry_picks {
            self.issue_picked_stock(source, &id, Some(&line_id), quantity, None, picks)?
        } else {
            (self.issue_stock(source, &id, Some(&line_id), quantity)?, Vec::new())
        };
        Ok(PricedLine {
            id: line_id,
            product_id: id,
            product_name: product.name,
            hsn_sac: product.filing_hsn,
            uqc: product.filing_uqc,
            quantity_milli: quantity,
            unit_price_paise: price,
            discount_paise: discount,
            manual_discount_paise: customer_rule.and_then(|rule| rule.1).map(|_| line.discount_paise),
            gst_bps: rate,
            category_name: business_labels::category(&self.tx,self.company(), &line.product_id.to_string())?,
            special_price_savings_paise,
            treatment: line.treatment,
            net_paise: net,
            cost_paise: cost,
            picked_lots,
            tax,
        })
    }
}

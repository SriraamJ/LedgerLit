use std::path::Path;

use super::{
    json, params, sales, Account, Deserialize, Error, NaiveDate, OptionalExtension, Result, Store,
    Uuid, Value,
};
use sales::{
    quotations::{quotation_today, Quotation, QuoteInput, QuoteStatus},
    LocalTax, SaleInput, SaleLineInput, SupplyTreatment,
};

/// A service instance can open one migrated company. The caller must enforce
/// session authorization before forwarding any request except sign-in.
pub struct OnlineOwnerBooks {
    books: Store,
    authentication: Store,
    company: Uuid,
    owner: Uuid,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum OwnerRequest {
    SignIn {
        password: String,
    },
    Workspace,
    Document {
        id: Uuid,
        quotation: bool,
    },
    Create {
        document: OnlineDocumentInput,
    },
    QuotationStatus {
        id: Uuid,
        revision: i64,
        status: QuoteStatus,
    },
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "lowercase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum OnlineDocumentInput {
    Quotation {
        id: Uuid,
        customer_id: Uuid,
        lines: Vec<OnlineLine>,
    },
    Invoice {
        id: Uuid,
        series_id: Uuid,
        location_id: Option<Uuid>,
        customer_id: Option<Uuid>,
        quotation_id: Option<Uuid>,
        lines: Option<Vec<OnlineLine>>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OnlineLine {
    item_id: Uuid,
    quantity_milli: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QuoteFields {
    customer_id: Uuid,
    place_of_supply: String,
    local_tax: LocalTax,
    issued_on: NaiveDate,
    invoice_id: Option<Uuid>,
    invoice_date: Option<NaiveDate>,
    lines: Vec<SaleLineInput>,
}

impl OnlineOwnerBooks {
    pub fn open(path: &Path) -> Result<Self> {
        if !path.is_file() || path.is_symlink() {
            return Err(Error::Invalid(
                "Start the service with a staged company database.",
            ));
        }
        let books = Store::open(path)?;
        let companies = books.companies()?;
        let [company] = companies.as_slice() else {
            return Err(Error::Invalid("The workspace must have one company."));
        };
        let company =
            Uuid::parse_str(&company.id).map_err(|_| Error::Invalid("Invalid company."))?;
        let owners = books
            .accounts(company)?
            .into_iter()
            .filter(|account| account.role == "owner")
            .collect::<Vec<_>>();
        let [owner] = owners.as_slice() else {
            return Err(Error::Invalid("The workspace must have one active owner."));
        };
        let owner = Uuid::parse_str(&owner.user_id)
            .map_err(|_| Error::Invalid("Invalid owner account."))?;
        Ok(Self {
            books,
            authentication: Store::open(path)?,
            company,
            owner,
        })
    }

    pub fn handle(&mut self, request: OwnerRequest) -> Result<Value> {
        match request {
            OwnerRequest::SignIn { password } => self.sign_in(&password),
            OwnerRequest::Workspace => self.workspace(),
            OwnerRequest::Document { id, quotation } => {
                self.books.owner()?;
                if quotation {
                    quote_document(&self.books.quotation(id)?)
                } else {
                    invoice_document(&self.books.sales_invoice(id)?)
                }
            }
            OwnerRequest::Create { document } => self.create(document),
            OwnerRequest::QuotationStatus {
                id,
                revision,
                status,
            } => {
                if !matches!(status, QuoteStatus::Sent | QuoteStatus::Accepted) {
                    return Err(Error::Invalid("Choose a supported quotation action."));
                }
                self.books.set_quote_status(id, revision, status)?;
                quote_document(&self.books.quotation(id)?)
            }
        }
    }

    fn sign_in(&mut self, password: &str) -> Result<Value> {
        if !(12..=256).contains(&password.len()) {
            return Err(Error::InvalidCredential);
        }
        let account: Account = self
            .authentication
            .sign_in(self.company, self.owner, password)?;
        self.authentication.owner()?;
        self.authentication.sign_out();
        self.books.signed_in = Some(account);
        Ok(json!({"authenticated": true}))
    }

    fn workspace(&self) -> Result<Value> {
        let account = self.books.owner()?;
        let workspace = value(self.books.workspace()?)?;
        let customers: Vec<_> = array(&workspace, "parties")?.iter()
            .filter(|party| party["kind"] == "customer")
            .map(|party| json!({"id": party["id"], "name": party["name"], "stateCode": party["stateCode"]})).collect();
        let items: Vec<_> = array(&workspace, "products")?.iter().map(|product| json!({
            "id": product["id"], "name": product["name"], "pricePaise": product["pricePaise"], "gstBps": product["gstBps"],
            "stockMilli": product["availableMilli"], "onHandMilli": product["onHandMilli"], "stockValuePaise": product["stockValuePaise"]
        })).collect();
        let today = quotation_today();
        let date = today.to_string();
        let series: Vec<_> = array(&workspace, "series")?
            .iter()
            .filter(|entry| {
                entry["startsOn"]
                    .as_str()
                    .is_some_and(|start| start <= date.as_str())
                    && entry["endsBefore"]
                        .as_str()
                        .is_some_and(|end| date.as_str() < end)
            })
            .collect();
        let mut documents = Vec::new();
        let mut invoices = self.books.db.prepare(
            "SELECT id,invoice_number,invoice_date,snapshot_json,total_paise,tax_paise FROM sales_invoices
             WHERE company_id=?1 AND deleted_at IS NULL ORDER BY invoice_date DESC,created_at DESC,id DESC LIMIT 100",
        )?;
        let mut rows = invoices.query([&account.company_id])?;
        while let Some(row) = rows.next()? {
            let saved = parse(&row.get::<_, String>(3)?)?;
            documents.push(json!({
                "id": row.get::<_, String>(0)?, "kind": "invoice", "reference": row.get::<_, String>(1)?, "date": row.get::<_, String>(2)?,
                "customer": {"name": saved["customer"]["name"]},
                "totals": {"amountDuePaise": row.get::<_, i64>(4)?, "supplierTaxPaise": row.get::<_, i64>(5)?}
            }));
        }
        documents.extend(
            self.books
                .quotations()?
                .into_iter()
                .take(100)
                .map(|quote| {
                    let mut document = quote_document(&quote)?;
                    document
                        .as_object_mut()
                        .expect("quotation document is an object")
                        .remove("lines");
                    Ok(document)
                })
                .collect::<Result<Vec<_>>>()?,
        );
        let mut balances = self.books.db.prepare(
            "SELECT account_code,sum(debit_paise-credit_paise) FROM journal_lines WHERE company_id=?1 AND deleted_at IS NULL
             AND posting_date<=?2 GROUP BY account_code ORDER BY account_code",
        )?;
        let accounts = balances.query_map(params![account.company_id, date], |row| {
            Ok(json!({"accountCode": row.get::<_, String>(0)?, "netPaise": row.get::<_, i64>(1)?}))
        })?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(
            json!({"companyName": workspace["name"], "customers": customers, "items": items, "documents": documents,
            "series": series, "locations": workspace["locations"], "accounts": accounts}),
        )
    }

    fn create(&mut self, input: OnlineDocumentInput) -> Result<Value> {
        let account = self.books.owner()?;
        let today = quotation_today();
        match input {
            OnlineDocumentInput::Quotation {
                id,
                customer_id,
                lines,
            } => {
                let (state, tax) = self.customer_state(&account, customer_id)?;
                if self
                    .books
                    .db
                    .query_row(
                        "SELECT 1 FROM quotations WHERE company_id=?1 AND id=?2",
                        params![account.company_id, id.to_string()],
                        |_| Ok(()),
                    )
                    .optional()?
                    .is_some()
                {
                    let old = self.books.quotation(id)?;
                    let fields = quote_fields(&old)?;
                    if fields.customer_id != customer_id
                        || fields.lines.len() != lines.len()
                        || fields.lines.iter().zip(&lines).any(|(old, new)| {
                            old.product_id != new.item_id
                                || old.quantity_milli != new.quantity_milli
                        })
                    {
                        return Err(Error::Invalid("This quotation request was already used."));
                    }
                    return quote_document(&old);
                }
                let price = self.priced_lines(&account, lines)?;
                let quote_lines: Vec<_> = price.into_iter().map(|(line, price)| json!({
                    "productId": line.product_id, "quantityMilli": line.quantity_milli, "unitPricePaise": price,
                    "discountPaise": line.discount_paise, "treatment": line.treatment
                })).collect();
                let valid_until = today
                    .checked_add_days(chrono::Days::new(30))
                    .ok_or(Error::Invalid("Invalid quotation date."))?;
                let input: QuoteInput = serde_json::from_value(
                    json!({"customerId": customer_id, "placeOfSupply": state, "localTax": tax,
                    "validUntil": valid_until, "terms": "", "lines": quote_lines}),
                )
                .map_err(|_| Error::Invalid("Invalid quotation."))?;
                quote_document(&self.books.create_quotation_with_id(id, input)?)
            }
            OnlineDocumentInput::Invoice {
                id,
                series_id,
                location_id,
                customer_id,
                quotation_id,
                lines,
            } => {
                let (customer_id, place_of_supply, local_tax, lines, date) =
                    match (quotation_id, customer_id, lines) {
                        (Some(quote), None, None) => {
                            let quote = self.books.quotation(quote)?;
                            let fields = quote_fields(&quote)?;
                            let date = if fields.invoice_id == Some(id) {
                                fields.invoice_date.unwrap_or(today)
                            } else {
                                today
                            };
                            if date < fields.issued_on {
                                return Err(Error::Invalid("Invoice date precedes the quotation."));
                            }
                            (
                                fields.customer_id,
                                fields.place_of_supply,
                                fields.local_tax,
                                fields.lines,
                                date,
                            )
                        }
                        (None, Some(customer), Some(lines)) => {
                            let (state, tax) = self.customer_state(&account, customer)?;
                            let lines = self
                                .priced_lines(&account, lines)?
                                .into_iter()
                                .map(|(line, _)| line)
                                .collect();
                            let old_date: Option<String> = self.books.db.query_row(
                            "SELECT invoice_date FROM sales_invoices WHERE company_id=?1 AND id=?2",
                            params![account.company_id, id.to_string()], |row| row.get(0),
                        ).optional()?;
                            (
                                customer,
                                state,
                                tax,
                                lines,
                                old_date.and_then(|date| date.parse().ok()).unwrap_or(today),
                            )
                        }
                        _ => {
                            return Err(Error::Invalid(
                                "Choose a customer and products or an accepted quotation.",
                            ))
                        }
                    };
                let phone: Option<String> = self.books.db.query_row(
                    "SELECT phone FROM customers WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL",
                    params![account.company_id, customer_id.to_string()], |row| row.get(0),
                ).optional()?.flatten();
                let phone =
                    phone
                        .filter(|phone| !phone.trim().is_empty())
                        .ok_or(Error::Invalid(
                            "Add a phone number for this customer before posting an invoice.",
                        ))?;
                let sale = SaleInput {
                    request_id: id,
                    customer_id,
                    new_customer: None,
                    customer_phone: Some(phone),
                    series_id,
                    invoice_date: date,
                    due_date: None,
                    place_of_supply,
                    local_tax,
                    location_id,
                    lines,
                    expiry_picks: None,
                    customer_pricing: None,
                    billing_policy_revision: None,
                    credit_override_reason: None,
                    branch_id: None,
                    salesperson_id: None,
                };
                let posted = match quotation_id {
                    Some(quote) => self.books.invoice_from_quotation(quote, sale, None, None)?,
                    None => self.books.post_sale(sale)?,
                };
                invoice_document(&self.books.sales_invoice(posted.id)?)
            }
        }
    }

    fn customer_state(&self, account: &Account, id: Uuid) -> Result<(String, LocalTax)> {
        let state: String = self.books.db.query_row(
            "SELECT state_code FROM customers WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL",
            params![account.company_id, id.to_string()], |row| row.get(0),
        ).optional()?.ok_or(Error::Invalid("Choose an active customer from this company."))?;
        let tax = if ["04", "25", "26", "31", "35", "38", "97"].contains(&state.as_str()) {
            LocalTax::Utgst
        } else {
            LocalTax::Sgst
        };
        Ok((state, tax))
    }

    fn priced_lines(
        &self,
        account: &Account,
        lines: Vec<OnlineLine>,
    ) -> Result<Vec<(SaleLineInput, i64)>> {
        if lines.is_empty() || lines.len() > 40 {
            return Err(Error::Invalid("Choose between 1 and 40 products."));
        }
        lines.into_iter().map(|line| {
            let (price, rate): (i64, i64) = self.books.db.query_row(
                "SELECT sale_price_paise,gst_bps FROM products WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL",
                params![account.company_id, line.item_id.to_string()], |row| Ok((row.get(0)?, row.get(1)?)),
            ).optional()?.ok_or(Error::Invalid("Choose an active product from this company."))?;
            if line.quantity_milli <= 0 || rate == 0 {
                return Err(Error::Invalid("Enter a positive quantity and choose a product with a configured nonzero GST rate."));
            }
            Ok((SaleLineInput { product_id: line.item_id, quantity_milli: line.quantity_milli, discount_paise: 0, treatment: SupplyTreatment::Taxable }, price))
        }).collect()
    }
}

fn value(data: impl serde::Serialize) -> Result<Value> {
    serde_json::to_value(data).map_err(|_| Error::Invalid("Could not read the company books."))
}

fn parse(data: &str) -> Result<Value> {
    serde_json::from_str(data).map_err(|_| Error::Invalid("Could not read a saved document."))
}

fn array<'a>(data: &'a Value, name: &str) -> Result<&'a [Value]> {
    data[name]
        .as_array()
        .map(Vec::as_slice)
        .ok_or(Error::Invalid("Could not read the company books."))
}

fn quote_fields(quote: &Quotation) -> Result<QuoteFields> {
    let mut raw = value(quote)?;
    raw["lines"] = json!(array(&raw, "lines")?.iter().map(|line| json!({"productId":line["productId"],
        "quantityMilli":line["quantityMilli"], "discountPaise":line["discountPaise"], "treatment":line["treatment"]})).collect::<Vec<_>>());
    serde_json::from_value(raw)
        .map_err(|_| Error::Invalid("Could not read the quotation for posting."))
}

fn quote_document(quote: &Quotation) -> Result<Value> {
    let quote = value(quote)?;
    Ok(
        json!({"id": quote["id"], "kind": "quotation", "reference": quote["reference"], "date": quote["issuedOn"],
        "customer": {"name": quote["customerName"]}, "lines": document_lines(&quote)?, "status": quote["status"],
        "revision": quote["revision"], "convertedTo": quote["invoiceNumber"],
        "totals": {"amountDuePaise": quote["totalPaise"], "supplierTaxPaise": quote["gstPaise"]}}),
    )
}

fn invoice_document(invoice: &Value) -> Result<Value> {
    Ok(
        json!({"id": invoice["id"], "kind": "invoice", "reference": invoice["invoiceNumber"], "date": invoice["invoiceDate"],
        "customer": {"name": invoice["customer"]["name"]}, "lines": document_lines(invoice)?, "cancelled": !invoice["cancellation"].is_null(),
        "totals": {"amountDuePaise": invoice["totalPaise"], "supplierTaxPaise": invoice["taxPaise"]}}),
    )
}

fn document_lines(data: &Value) -> Result<Vec<Value>> {
    Ok(array(data, "lines")?.iter().map(|line| json!({"itemId":line["productId"], "name":line["productName"],
        "quantityMilli":line["quantityMilli"], "unitPricePaise":line["unitPricePaise"], "netPaise":line["netPaise"]})).collect())
}

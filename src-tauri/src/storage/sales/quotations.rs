use super::*;

pub(in crate::storage) fn quotation_today() -> NaiveDate {
    let india = chrono::FixedOffset::east_opt(5 * 3600 + 30 * 60).expect("valid IST offset");
    chrono::Utc::now().with_timezone(&india).date_naive()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QuoteInput {
    customer_id: Uuid,
    place_of_supply: String,
    local_tax: LocalTax,
    valid_until: NaiveDate,
    terms: String,
    lines: Vec<QuoteLineInput>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct QuoteLineInput {
    product_id: Uuid,
    quantity_milli: i64,
    unit_price_paise: i64,
    discount_paise: i64,
    treatment: SupplyTreatment,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum QuoteStatus {
    Draft,
    Sent,
    Accepted,
    Rejected,
    Cancelled,
    Expired,
}

impl QuoteStatus {
    fn code(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Sent => "sent",
            Self::Accepted => "accepted",
            Self::Rejected => "rejected",
            Self::Cancelled => "cancelled",
            Self::Expired => "expired",
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct QuoteLine {
    pub(super) product_id: Uuid,
    product_name: String,
    hsn_sac: Option<String>,
    uqc: Option<String>,
    pub(super) quantity_milli: i64,
    pub(super) unit_price_paise: i64,
    discount_paise: i64,
    treatment: SupplyTreatment,
    gst_bps: i64,
    net_paise: i64,
    gst_paise: i64,
}

impl QuoteLine {
    pub(super) fn matches(&self, invoice: &PricedLine) -> bool {
        self.gst_bps == invoice.gst_bps
            && self.net_paise == invoice.net_paise
            && self.gst_paise
                == invoice
                    .tax
                    .amounts()
                    .iter()
                    .map(|(_, amount)| amount)
                    .sum::<i64>()
            && self.hsn_sac == invoice.hsn_sac
            && self.uqc == invoice.uqc
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Quotation {
    pub(super) id: Uuid,
    pub(crate) reference: String,
    pub(crate) revision: i64,
    status: QuoteStatus,
    customer_id: Uuid,
    customer_name: String,
    #[serde(default)]
    customer_address: Option<String>,
    #[serde(default)]
    customer_gstin: Option<String>,
    place_of_supply: String,
    local_tax: LocalTax,
    issued_on: NaiveDate,
    valid_until: NaiveDate,
    terms: String,
    pub(super) lines: Vec<QuoteLine>,
    net_paise: i64,
    gst_paise: i64,
    total_paise: i64,
    pub(super) invoice_id: Option<Uuid>,
    invoice_number: Option<String>,
    #[serde(default)]
    invoice_date: Option<NaiveDate>,
    #[serde(default)]
    follow_up_on: Option<NaiveDate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active_sales_order_id: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuoteHistory {
    recorded_at: String,
    quotation: Quotation,
}

fn read(raw: String) -> Result<Quotation> {
    serde_json::from_str(&raw).map_err(|_| Error::Invalid("The quotation could not be read."))
}

pub(super) fn find(db: &Connection, company: &str, id: Uuid) -> Result<Quotation> {
    read(
        db.query_row(
            "SELECT snapshot FROM quotations WHERE company_id=?1 AND id=?2",
            params![company, id.to_string()],
            |row| row.get(0),
        )
        .optional()?
        .ok_or(Error::Invalid("Select a quotation from this company."))?,
    )
}

impl Quotation {
    pub(super) fn effective_status(&self, today: NaiveDate) -> QuoteStatus {
        if self.invoice_id.is_none()
            && self.valid_until < today
            && matches!(
                self.status,
                QuoteStatus::Draft | QuoteStatus::Sent | QuoteStatus::Accepted
            )
        {
            QuoteStatus::Expired
        } else {
            self.status
        }
    }

    fn record(&self, p: &Posting<'_>, number: Option<i64>) -> Result<()> {
        let id = self.id.to_string();
        let snapshot = serde_json::to_string(self).expect("quotation serializes");
        let customer = self.customer_id.to_string();
        if let Some(number) = number {
            p.tx.execute(
                "INSERT INTO quotations(company_id,id,number,customer_id,revision,status,snapshot)
                 VALUES(?1,?2,?3,?4,?5,?6,?7)",
                params![
                    p.company(),
                    id,
                    number,
                    customer,
                    self.revision,
                    self.status.code(),
                    snapshot
                ],
            )?;
        } else {
            p.tx.execute(
                "UPDATE quotations SET customer_id=?1,revision=?2,status=?3,snapshot=?4,invoice_id=?5 WHERE company_id=?6 AND id=?7",
                params![customer,self.revision,self.status.code(),snapshot,self.invoice_id.map(|uuid| uuid.to_string()),p.company(),id],
            )?;
        }
        p.tx.execute(
            "INSERT INTO quotation_history(company_id,quotation_id,revision,recorded_at,snapshot) VALUES(?1,?2,?3,?4,?5)",
            params![p.company(),id,self.revision,p.stamp,snapshot],
        )?;
        p.audit(
            "quotation",
            &id,
            json!({"reference":self.reference,"revision":self.revision,"status":self.status,
            "totalPaise":self.total_paise,"invoiceId":self.invoice_id,"followUpOn":self.follow_up_on}),
        )?;
        Ok(())
    }
}

impl Store {
    pub fn due_quotation_follow_ups(&self) -> Result<i64> {
        let account = self.active_account()?;
        let today = quotation_today().to_string();
        Ok(self.db.query_row(
            "SELECT count(*) FROM quotations WHERE company_id=?1 AND invoice_id IS NULL
             AND status IN ('draft','sent','accepted') AND json_extract(snapshot,'$.followUpOn')<=?2",
            params![account.company_id,today], |row| row.get(0),
        )?)
    }

    pub fn quotation(&self, id: Uuid) -> Result<Quotation> {
        find(&self.db, &self.active_account()?.company_id, id)
    }

    pub fn quotation_share_phone(&self, id: Uuid) -> Result<Option<String>> {
        self.owner()?;
        self.customer_reminder_phone(self.quotation(id)?.customer_id)
    }

    pub fn set_quotation_follow_up(
        &mut self,
        id: Uuid,
        revision: i64,
        date: Option<NaiveDate>,
    ) -> Result<()> {
        let p = self.begin_posting()?;
        let mut quote = find(&p.tx, p.company(), id)?;
        let today = quotation_today();
        if quote.revision != revision
            || quote.invoice_id.is_some()
            || matches!(quote.status, QuoteStatus::Cancelled | QuoteStatus::Rejected)
        {
            return Err(Error::Invalid(
                "This quotation changed or its follow-up is closed.",
            ));
        }
        if date.is_some_and(|date| date < today) {
            return Err(Error::Invalid(
                "Choose today or a later date for the follow-up.",
            ));
        }
        if quote.follow_up_on == date {
            return Ok(());
        }
        quote.follow_up_on = date;
        quote.revision += 1;
        quote.record(&p, None)?;
        p.tx.commit()?;
        Ok(())
    }

    pub fn quotations(&self) -> Result<Vec<Quotation>> {
        let account = self.active_account()?;
        let today = quotation_today();
        let mut query = self.db.prepare(
            "SELECT q.snapshot,i.invoice_date,o.id FROM quotations q
                LEFT JOIN sales_invoices i ON i.company_id=q.company_id AND i.id=q.invoice_id
                LEFT JOIN sales_orders o ON o.company_id=q.company_id AND o.quotation_id=q.id AND o.status='confirmed' AND o.expires_on>=?2
                WHERE q.company_id=?1 ORDER BY q.number DESC",
        )?;
        let rows = query.query_map(params![account.company_id, today.to_string()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?;
        rows.map(|row| {
            let (snapshot, invoice_date, active_order_id) = row?;
            let mut quote = read(snapshot)?;
            quote.status = quote.effective_status(today);
            quote.active_sales_order_id = active_order_id;
            quote.invoice_date = invoice_date
                .map(|date| {
                    date.parse().map_err(|_| {
                        Error::Invalid("The quotation's invoice date could not be read.")
                    })
                })
                .transpose()?;
            Ok(quote)
        })
        .collect()
    }

    pub fn quotation_history(&self, id: Uuid) -> Result<Vec<QuoteHistory>> {
        let account = self.active_account()?;
        let mut query = self.db.prepare(
            "SELECT recorded_at,snapshot FROM quotation_history WHERE company_id=?1 AND quotation_id=?2 ORDER BY revision DESC",
        )?;
        let rows = query.query_map(params![account.company_id, id.to_string()], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
        rows.map(|row| {
            let (recorded_at, snapshot) = row?;
            Ok(QuoteHistory {
                recorded_at,
                quotation: read(snapshot)?,
            })
        })
        .collect()
    }

    pub fn save_quotation(
        &mut self,
        id: Option<Uuid>,
        expected: Option<i64>,
        input: QuoteInput,
    ) -> Result<Quotation> {
        self.write_quotation(id, expected, input, None)
    }

    pub(crate) fn create_quotation_with_id(&mut self, request_id: Uuid, input: QuoteInput) -> Result<Quotation> {
        self.write_quotation(None, None, input, Some(request_id))
    }

    fn write_quotation(
        &mut self,
        id: Option<Uuid>,
        expected: Option<i64>,
        input: QuoteInput,
        request_id: Option<Uuid>,
    ) -> Result<Quotation> {
        let p = self.begin_posting()?;
        let today = quotation_today();
        let previous = id.map(|id| find(&p.tx, p.company(), id)).transpose()?;
        if let Some(quote) = &previous {
            if super::orders::active_order(&p.tx, p.company(), quote.id, today)?.is_some() {
                return Err(Error::Invalid(
                    "Cancel the active sales order before editing this quotation.",
                ));
            }
            if expected != Some(quote.revision)
                || quote.invoice_id.is_some()
                || matches!(
                    quote.effective_status(today),
                    QuoteStatus::Accepted | QuoteStatus::Cancelled
                )
            {
                return Err(Error::Invalid("This quotation changed or can no longer be edited. Reopen it or create a copy."));
            }
        }
        if input.valid_until < today
            || input.lines.is_empty()
            || input.lines.len() > 200
            || input.terms.len() > 4000
        {
            return Err(Error::Invalid(
                "Choose a current validity date, 1–200 items and terms of up to 4,000 bytes.",
            ));
        }
        state_code(&input.place_of_supply)?;
        let (customer_name, customer_gstin, customer_address): (String, Option<String>, String) = p.tx.query_row(
            "SELECT name,gstin,billing_address FROM customers WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL",
            params![p.company(),input.customer_id.to_string()], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?)),
        ).optional()?.ok_or(Error::Invalid("Select a customer from this company."))?;
        let (state, taxpayer): (String, String) = p.tx.query_row(
            "SELECT c.state_code,t.taxpayer_type FROM companies c JOIN taxpayer_registrations t ON t.company_id=c.id
             WHERE c.id=?1 AND t.effective_on<=?2 AND t.deleted_at IS NULL ORDER BY t.effective_on DESC LIMIT 1",
            params![p.company(),today.to_string()], |row| Ok((row.get(0)?,row.get(1)?)),
        ).optional()?.ok_or(Error::Invalid("No taxpayer status is recorded for the quotation date."))?;
        let interstate = state != input.place_of_supply;
        if taxpayer == "composition" && interstate {
            return Err(Error::Invalid(
                "Choose a place of supply in the company's state for this quotation.",
            ));
        }
        let charge_tax = taxpayer == "regular";
        if charge_tax
            && customer_gstin.is_some()
            && input.lines.iter().any(|line| line.treatment.is_taxable())
            && input.lines.iter().any(|line| !line.treatment.is_taxable())
        {
            return Err(Error::Invalid("Use separate quotations for taxable and non-taxable items for this registered customer."));
        }
        let mut lines = Vec::new();
        let mut net = 0;
        let mut gst = 0;
        for line in input.lines {
            let (name, rate, hsn_sac, uqc): (String,i64,Option<String>,Option<String>) = p.tx.query_row(
                "SELECT name,gst_bps,filing_hsn,filing_uqc FROM products WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL",
                params![p.company(),line.product_id.to_string()], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)),
            ).optional()?.ok_or(Error::Invalid("Select quotation items from this company."))?;
            amount(i128::from(line.unit_price_paise))?;
            amount(i128::from(line.discount_paise))?;
            if amount(i128::from(line.quantity_milli))? == 0 {
                return Err(Error::Invalid("Quotation quantities must be positive."));
            }
            let line_net =
                scaled(line.quantity_milli, line.unit_price_paise, 1000)? - line.discount_paise;
            if line_net < 0 {
                return Err(Error::Invalid(
                    "A quotation discount exceeds its line price.",
                ));
            }
            let gst_bps = if charge_tax && line.treatment.is_taxable() {
                if rate == 0 {
                    return Err(Error::Invalid(
                        "Choose a non-taxable treatment for an item with a zero GST rate.",
                    ));
                }
                rate
            } else {
                0
            };
            let line_gst = line_tax(line_net, gst_bps, interstate, input.local_tax)?
                .amounts()
                .into_iter()
                .try_fold(0, |sum, (_, value)| add(sum, value))?;
            net = add(net, line_net)?;
            gst = add(gst, line_gst)?;
            lines.push(QuoteLine {
                product_id: line.product_id,
                product_name: name,
                hsn_sac,
                uqc,
                quantity_milli: line.quantity_milli,
                unit_price_paise: line.unit_price_paise,
                discount_paise: line.discount_paise,
                treatment: line.treatment,
                gst_bps,
                net_paise: line_net,
                gst_paise: line_gst,
            });
        }
        let follow_up_on = previous.as_ref().and_then(|quote| quote.follow_up_on);
        let (id, number, reference, revision, issued_on) = if let Some(previous) = previous {
            (
                previous.id,
                None,
                previous.reference,
                previous.revision + 1,
                previous.issued_on,
            )
        } else {
            let number: i64 = p.tx.query_row(
                "SELECT coalesce(max(number),0)+1 FROM quotations WHERE company_id=?1",
                [p.company()],
                |row| row.get(0),
            )?;
            (
                request_id.unwrap_or_else(Uuid::new_v4),
                Some(number),
                format!("QT/{number:06}"),
                1,
                today,
            )
        };
        let quote = Quotation {
            id,
            reference,
            revision,
            status: QuoteStatus::Draft,
            customer_id: input.customer_id,
            customer_name,
            customer_address: Some(customer_address),
            customer_gstin,
            place_of_supply: input.place_of_supply,
            local_tax: input.local_tax,
            issued_on,
            valid_until: input.valid_until,
            terms: input.terms.trim().into(),
            lines,
            net_paise: net,
            gst_paise: gst,
            total_paise: add(net, gst)?,
            invoice_id: None,
            invoice_number: None,
            invoice_date: None,
            follow_up_on,
            active_sales_order_id: None,
        };
        quote.record(&p, number)?;
        p.tx.commit()?;
        Ok(quote)
    }

    pub fn set_quote_status(&mut self, id: Uuid, revision: i64, target: QuoteStatus) -> Result<()> {
        let p = self.begin_posting()?;
        let mut quote = find(&p.tx, p.company(), id)?;
        let status = quote.effective_status(quotation_today());
        if target == QuoteStatus::Cancelled
            && super::orders::active_order(&p.tx, p.company(), id, quotation_today())?.is_some()
        {
            return Err(Error::Invalid(
                "Cancel the active sales order before cancelling this quotation.",
            ));
        }
        if quote.revision != revision
            || quote.invoice_id.is_some()
            || !matches!(
                (status, target),
                (
                    QuoteStatus::Draft,
                    QuoteStatus::Sent | QuoteStatus::Cancelled
                ) | (
                    QuoteStatus::Sent,
                    QuoteStatus::Accepted | QuoteStatus::Rejected | QuoteStatus::Cancelled
                ) | (
                    QuoteStatus::Accepted | QuoteStatus::Rejected | QuoteStatus::Expired,
                    QuoteStatus::Cancelled
                )
            )
        {
            return Err(Error::Invalid(
                "This quotation changed or the selected status is unavailable.",
            ));
        }
        quote.status = target;
        if matches!(target, QuoteStatus::Cancelled | QuoteStatus::Rejected) {
            quote.follow_up_on = None;
        }
        quote.revision += 1;
        quote.record(&p, None)?;
        p.tx.commit()?;
        Ok(())
    }

    pub fn invoice_from_quotation(
        &mut self,
        id: Uuid,
        input: SaleInput,
        payment: Option<SalePayment>,
        revision: Option<i64>,
    ) -> Result<PostedSale> {
        let p = self.begin_posting()?;
        let sale = Self::post_quotation_sale(&p, id, input, payment, revision, None)?;
        p.tx.commit()?;
        Ok(sale)
    }

    pub(super) fn post_quotation_sale(
        p: &Posting<'_>,
        id: Uuid,
        input: SaleInput,
        payment: Option<SalePayment>,
        revision: Option<i64>,
        order: Option<&super::orders::SalesOrder>,
    ) -> Result<PostedSale> {
        let mut quote = find(&p.tx, p.company(), id)?;
        let retry = quote.invoice_id == Some(input.request_id);
        if !retry && quote.invoice_id.is_some() {
            return Err(Error::Invalid("This quotation has already been invoiced."));
        }
        if !retry
            && order.is_none()
            && (quote.effective_status(quotation_today()) != QuoteStatus::Accepted
                || input.invoice_date > quote.valid_until
                || input.invoice_date < quote.issued_on)
        {
            return Err(Error::Invalid(
                "Select an unexpired accepted quotation and an invoice date within its validity.",
            ));
        }
        if order.is_none()
            && super::orders::active_order(&p.tx, p.company(), id, quotation_today())?.is_some()
        {
            return Err(Error::Invalid(
                "Create the invoice from the sales order to use its reserved stock.",
            ));
        }
        if input.new_customer.is_some()
            || input.customer_id != quote.customer_id
            || input.place_of_supply != quote.place_of_supply
            || input.local_tax != quote.local_tax
            || input.lines.len() != quote.lines.len()
            || input.lines.iter().zip(&quote.lines).any(|(input, quote)| {
                input.product_id != quote.product_id
                    || input.quantity_milli != quote.quantity_milli
                    || input.discount_paise != quote.discount_paise
                    || input.treatment != quote.treatment
            })
        {
            return Err(Error::Invalid(
                "The invoice items or customer differ from the accepted quotation.",
            ));
        }
        let sale = Self::post_sale_in(p, input, payment, revision, Some(&quote), order)?;
        if !retry {
            quote.invoice_id = Some(sale.id);
            quote.invoice_number = Some(sale.invoice_number.clone());
            quote.invoice_date = Some(sale.invoice_date);
            quote.follow_up_on = None;
            quote.revision += 1;
            quote.record(&p, None)?;
        }
        Ok(sale)
    }
}

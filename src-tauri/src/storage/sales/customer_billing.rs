use super::{quotations::quotation_today, *};
use chrono::Days;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PaymentTerm {
    #[default]
    Manual,
    Advance,
    Immediate,
    Net,
}

impl PaymentTerm {
    fn code(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Advance => "advance",
            Self::Immediate => "immediate",
            Self::Net => "net",
        }
    }
    fn from_code(value: &str) -> Self {
        match value {
            "advance" => Self::Advance,
            "immediate" => Self::Immediate,
            "net" => Self::Net,
            _ => Self::Manual,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PriceRule {
    product_id: Option<Uuid>,
    minimum_milli: i64,
    unit_price_paise: Option<i64>,
    discount_bps: Option<i64>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CustomerPolicy {
    pub(super) revision: i64,
    credit_limit_paise: Option<i64>,
    enforce_limit: bool,
    payment_term: PaymentTerm,
    term_days: Option<u32>,
    pricing: Vec<PriceRule>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomerBilling {
    #[serde(flatten)]
    policy: CustomerPolicy,
    used_credit_paise: i64,
    advance_available_paise: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomerPurchaseLine {
    id: String,
    document_id: String,
    date: String,
    reference: String,
    product_id: String,
    product_name: String,
    quantity_milli: i64,
    unit_price_paise: i64,
    discount_paise: i64,
    net_paise: i64,
    cancelled: bool,
}

pub(super) fn policy(db: &Connection, company: &str, customer: &str) -> Result<CustomerPolicy> {
    let data = db
        .query_row(
            "SELECT revision,credit_limit_paise,enforce_limit,payment_term,term_days,pricing_json
         FROM customer_billing_policies WHERE company_id=?1 AND customer_id=?2",
            params![company, customer],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get::<_, String>(3)?,
                    r.get(4)?,
                    r.get::<_, String>(5)?,
                ))
            },
        )
        .optional()?;
    let Some((revision, credit_limit_paise, enforce_limit, term, term_days, pricing)) = data else {
        return Ok(CustomerPolicy::default());
    };
    Ok(CustomerPolicy {
        revision,
        credit_limit_paise,
        enforce_limit,
        payment_term: PaymentTerm::from_code(&term),
        term_days,
        pricing: serde_json::from_str(&pricing)
            .map_err(|_| Error::Invalid("The saved customer pricing could not be read."))?,
    })
}

pub(super) fn customer_exists(db: &Connection, company: &str, customer: &str) -> Result<()> {
    let exists: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM customers WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL)",
        params![company,customer], |r| r.get(0))?;
    if !exists {
        return Err(Error::Invalid(
            "Choose an active customer from this company.",
        ));
    }
    Ok(())
}

fn credit_used(db: &Connection, company: &str, customer: &str, day: &str) -> Result<i64> {
    let amount: i64 = db.query_row("SELECT coalesce(sum(debit_paise-credit_paise),0) FROM journal_lines WHERE company_id=?1
        AND party_id=?2 AND account_code='trade_receivables' AND posting_date<=?3 AND deleted_at IS NULL",
        params![company,customer,day], |r| r.get(0))?;
    Ok(amount.max(0))
}

impl CustomerPolicy {
    pub(super) fn due_date(
        &self,
        date: NaiveDate,
        manual: Option<NaiveDate>,
    ) -> Result<Option<NaiveDate>> {
        if manual.is_some() {
            return Ok(manual);
        }
        match self.payment_term {
            PaymentTerm::Manual => Ok(None),
            PaymentTerm::Advance | PaymentTerm::Immediate => Ok(Some(date)),
            PaymentTerm::Net => date
                .checked_add_days(Days::new(u64::from(self.term_days.unwrap_or(0))))
                .filter(|value| value.year() <= 9999)
                .map(Some)
                .ok_or(Error::Invalid(
                    "The payment term exceeds the supported date range.",
                )),
        }
    }

    pub(super) fn term_snapshot(&self) -> Option<Value> {
        (self.payment_term != PaymentTerm::Manual)
            .then(|| json!({"kind":self.payment_term,"days":self.term_days}))
    }

    pub(super) fn price_rule(
        &self,
        product: Uuid,
        quantity: i64,
    ) -> Option<(Option<i64>, Option<i64>)> {
        self.pricing
            .iter()
            .filter(|rule| {
                rule.minimum_milli <= quantity && rule.product_id.is_none_or(|id| id == product)
            })
            .max_by_key(|rule| (rule.product_id.is_some(), rule.minimum_milli))
            .map(|rule| (rule.unit_price_paise, rule.discount_bps))
    }

    pub(super) fn check_credit(
        &self,
        p: &Posting<'_>,
        customer: &str,
        amount_due: i64,
        reason: Option<&str>,
    ) -> Result<Option<Value>> {
        let Some(limit) = self.credit_limit_paise else {
            return Ok(None);
        };
        let used = credit_used(&p.tx, p.company(), customer, &quotation_today().to_string())?;
        let projected = i128::from(used) + i128::from(amount_due);
        if amount_due <= 0 || projected <= i128::from(limit) {
            return Ok(None);
        }
        let reason = reason.map(str::trim).filter(|value| !value.is_empty());
        if self.enforce_limit && reason.is_none() {
            return Err(Error::Invalid("This invoice exceeds the customer's credit limit. Record payment or enter an owner override reason."));
        }
        if let Some(reason) = reason {
            required(
                reason,
                1000,
                "Use up to 1,000 bytes for the credit override reason.",
            )?;
        }
        Ok(Some(
            json!({"limitPaise":limit,"usedBeforePaise":used,"projectedPaise":amount(projected)?,"overrideReason":reason}),
        ))
    }
}

impl Store {
    pub fn customer_purchase_history(
        &self,
        id: Uuid,
        from: NaiveDate,
        through: NaiveDate,
    ) -> Result<Vec<CustomerPurchaseLine>> {
        let account = self.active_account()?;
        let customer = id.to_string();
        customer_exists(&self.db, &account.company_id, &customer)?;
        if from > through || through > quotation_today() {
            return Err(Error::Invalid(
                "Choose a start date on or before the end date, through today.",
            ));
        }
        let mut query=self.db.prepare(
            "SELECT l.id,i.id,i.invoice_date,i.invoice_number,l.product_id,coalesce(json_extract(l.snapshot_json,'$.productName'),p.name),
                    l.quantity_milli,json_extract(l.snapshot_json,'$.unitPricePaise'),
                    coalesce(json_extract(l.snapshot_json,'$.discountPaise'),0),json_extract(l.snapshot_json,'$.netPaise'),
                    EXISTS(SELECT 1 FROM sales_invoice_cancellations c WHERE c.company_id=i.company_id AND c.invoice_id=i.id)
             FROM sales_invoices i JOIN sales_lines l ON l.company_id=i.company_id AND l.invoice_id=i.id
             JOIN products p ON p.company_id=l.company_id AND p.id=l.product_id
             WHERE i.company_id=?1 AND i.customer_id=?2 AND i.invoice_date BETWEEN ?3 AND ?4
               AND i.deleted_at IS NULL AND l.deleted_at IS NULL
             ORDER BY i.invoice_date DESC,i.created_at DESC,i.id,l.position"
        )?;
        let rows = query.query_map(
            params![
                account.company_id,
                customer,
                from.to_string(),
                through.to_string()
            ],
            |r| {
                Ok(CustomerPurchaseLine {
                    id: r.get(0)?,
                    document_id: r.get(1)?,
                    date: r.get(2)?,
                    reference: r.get(3)?,
                    product_id: r.get(4)?,
                    product_name: r.get(5)?,
                    quantity_milli: r.get(6)?,
                    unit_price_paise: r.get(7)?,
                    discount_paise: r.get(8)?,
                    net_paise: r.get(9)?,
                    cancelled: r.get(10)?,
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn customer_billing(&self, id: Uuid) -> Result<CustomerBilling> {
        let account = self.active_account()?;
        let customer = id.to_string();
        let company = &account.company_id;
        customer_exists(&self.db, company, &customer)?;
        let today = quotation_today().to_string();
        Ok(CustomerBilling {
            policy:policy(&self.db,company,&customer)?,
            used_credit_paise:credit_used(&self.db,company,&customer,&today)?,
            advance_available_paise:self.db.query_row("SELECT coalesce(sum(credit_paise-debit_paise),0) FROM journal_lines WHERE company_id=?1
                AND party_id=?2 AND account_code='customer_advances' AND posting_date<=?3 AND deleted_at IS NULL",
                params![company,customer,today], |r| r.get(0))?,
        })
    }

    pub fn save_customer_billing(&mut self, id: Uuid, input: CustomerPolicy) -> Result<()> {
        let p = self.begin_posting()?;
        let customer = id.to_string();
        customer_exists(&p.tx, p.company(), &customer)?;
        let old = policy(&p.tx, p.company(), &customer)?;
        if old.revision != input.revision {
            return Err(Error::Invalid(
                "These customer settings changed. Reopen them before saving.",
            ));
        }
        if let Some(limit) = input.credit_limit_paise {
            amount(i128::from(limit))?;
        }
        if input.enforce_limit && input.credit_limit_paise.is_none() {
            return Err(Error::Invalid(
                "Enter a credit limit before restricting billing.",
            ));
        }
        if (input.payment_term == PaymentTerm::Net) != input.term_days.is_some()
            || input
                .term_days
                .is_some_and(|days| !(1..=365).contains(&days))
        {
            return Err(Error::Invalid("Enter payment terms from 1 to 365 days."));
        }
        if input.pricing.len() > 500 {
            return Err(Error::Invalid(
                "A customer can have up to 500 pricing rules.",
            ));
        }
        let mut keys = BTreeSet::new();
        for rule in &input.pricing {
            amount(i128::from(rule.minimum_milli))?;
            if !keys.insert((rule.product_id, rule.minimum_milli))
                || rule.unit_price_paise.is_some() == rule.discount_bps.is_some()
                || rule
                    .discount_bps
                    .is_some_and(|discount| !(0..=10_000).contains(&discount))
            {
                return Err(Error::Invalid(
                    "Use one price or discount per item and quantity threshold.",
                ));
            }
            if let Some(price) = rule.unit_price_paise {
                amount(i128::from(price))?;
                if rule.product_id.is_none() {
                    return Err(Error::Invalid("Choose a product for a special unit price."));
                }
            }
            if let Some(product) = rule.product_id {
                let active:bool=p.tx.query_row("SELECT EXISTS(SELECT 1 FROM products WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL)",
                    params![p.company(),product.to_string()], |r| r.get(0))?;
                if !active {
                    return Err(Error::Invalid(
                        "Choose a product from this company for each pricing rule.",
                    ));
                }
            }
        }
        p.tx.execute("INSERT INTO customer_billing_policies(company_id,customer_id,credit_limit_paise,enforce_limit,payment_term,term_days,pricing_json,revision)
            VALUES(?1,?2,?3,?4,?5,?6,?7,1) ON CONFLICT(company_id,customer_id) DO UPDATE SET credit_limit_paise=excluded.credit_limit_paise,
            enforce_limit=excluded.enforce_limit,payment_term=excluded.payment_term,term_days=excluded.term_days,
            pricing_json=excluded.pricing_json,revision=customer_billing_policies.revision+1",
            params![p.company(),customer,input.credit_limit_paise,input.enforce_limit,input.payment_term.code(),input.term_days,json!(input.pricing).to_string()])?;
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "update",
                entity_type: "customer_billing_policy",
                entity_id: &customer,
                old: Some(json!(old)),
                new: Some(json!(policy(&p.tx, p.company(), &customer)?)),
                reason: None,
            },
        )?;
        p.tx.commit()?;
        Ok(())
    }
}

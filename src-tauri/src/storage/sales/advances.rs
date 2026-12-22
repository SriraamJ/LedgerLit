use super::{
    payments::{AllocationInput, PaymentDirection, PaymentMode},
    *,
};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReceiveAdvance {
    pub request_id: Uuid,
    pub customer_id: Uuid,
    pub date: NaiveDate,
    pub mode: PaymentMode,
    pub amount_paise: i64,
    pub reference: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApplyAdvance {
    pub request_id: Uuid,
    pub advance_id: Uuid,
    pub invoice_id: Uuid,
    pub date: NaiveDate,
    pub amount_paise: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvailableAdvance {
    id: String,
    date: String,
    reference: Option<String>,
    available_paise: i64,
}

fn positive(value: i64) -> Result<()> {
    if amount(i128::from(value))? == 0 {
        return Err(Error::Invalid("Enter a positive advance amount."));
    }
    Ok(())
}

fn retry(previous: String, request: &str) -> Result<()> {
    if previous != request {
        return Err(Error::Invalid(
            "This request ID was already used for a different advance transaction.",
        ));
    }
    Ok(())
}

impl Store {
    pub fn receive_customer_advance(&mut self, input: ReceiveAdvance) -> Result<()> {
        let p = self.begin_posting()?;
        let id = input.request_id.to_string();
        let customer = input.customer_id.to_string();
        let date = input.date.to_string();
        let request = json!(input).to_string();
        if let Some(previous) =
            p.tx.query_row(
                "SELECT request_json FROM customer_advances WHERE company_id=?1 AND id=?2",
                params![p.company(), id],
                |row| row.get::<_, String>(0),
            )
            .optional()?
        {
            return retry(previous, &request);
        }
        open_year(&p.tx, p.company(), input.date)?;
        positive(input.amount_paise)?;
        let reference = input
            .reference
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if reference.is_some_and(|value| value.len() > 120 || value.chars().any(char::is_control)) {
            return Err(Error::Invalid(
                "Enter a receipt reference of up to 120 bytes.",
            ));
        }
        let customer_exists: bool = p.tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM customers WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL)",
            params![p.company(),customer], |row| row.get(0),
        )?;
        if !customer_exists {
            return Err(Error::Invalid("Select a customer from this company."));
        }
        p.tx.execute(
            "INSERT INTO customer_advances (id,company_id,customer_id,receipt_date,mode,amount_paise,reference,request_json,created_at,device_id)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![id,p.company(),customer,date,input.mode.account(),input.amount_paise,reference,request,p.stamp,p.device],
        )?;
        let source = Source {
            location: None,
            kind: "customer_advance",
            id: &id,
            date: &date,
        };
        p.journal(
            &source,
            &[
                (input.mode.account(), None, input.amount_paise, 0),
                (
                    "customer_advances",
                    Some(JournalParty::Customer(&customer)),
                    0,
                    input.amount_paise,
                ),
            ],
        )?;
        p.audit("customer_advance", &id, json!(input))?;
        p.tx.commit()?;
        Ok(())
    }

    pub fn apply_customer_advance(&mut self, input: ApplyAdvance) -> Result<()> {
        let p = self.begin_posting()?;
        let id = input.request_id.to_string();
        let advance = input.advance_id.to_string();
        let invoice = input.invoice_id.to_string();
        let date = input.date.to_string();
        let request = json!(input).to_string();
        if let Some(previous) = p.tx.query_row(
            "SELECT request_json FROM customer_advance_applications WHERE company_id=?1 AND id=?2",
            params![p.company(),id], |row| row.get::<_, String>(0),
        ).optional()? {
            return retry(previous, &request);
        }
        open_year(&p.tx, p.company(), input.date)?;
        positive(input.amount_paise)?;
        let (customer, received, available): (String, String, i64) =
            p.tx.query_row(
                "SELECT a.customer_id,a.receipt_date,a.amount_paise-
                 (SELECT coalesce(sum(x.amount_paise),0) FROM customer_advance_applications x
                  WHERE x.company_id=a.company_id AND x.advance_id=a.id)
             FROM customer_advances a WHERE a.company_id=?1 AND a.id=?2",
                params![p.company(), advance],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
            .ok_or(Error::Invalid("Select an advance from this company."))?;
        if date < received {
            return Err(Error::Invalid(
                "The application date cannot be earlier than the advance receipt.",
            ));
        }
        if input.amount_paise > available {
            return Err(Error::Invalid(
                "The amount exceeds the available advance balance.",
            ));
        }
        p.validate_allocations(
            PaymentDirection::CustomerReceipt,
            &[AllocationInput {
                document_id: input.invoice_id,
                amount_paise: input.amount_paise,
            }],
            &customer,
            &date,
            false,
        )?;
        p.tx.execute(
            "INSERT INTO customer_advance_applications (id,company_id,advance_id,invoice_id,application_date,amount_paise,request_json,created_at,device_id)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![id,p.company(),advance,invoice,date,input.amount_paise,request,p.stamp,p.device],
        )?;
        let source = Source {
            location: None,
            kind: "customer_advance_application",
            id: &id,
            date: &date,
        };
        let party = Some(JournalParty::Customer(&customer));
        p.journal(
            &source,
            &[
                ("customer_advances", party, input.amount_paise, 0),
                ("trade_receivables", party, 0, input.amount_paise),
            ],
        )?;
        p.audit(
            "customer_advance_application",
            &id,
            json!({"application":input,"availablePaise":available-input.amount_paise}),
        )?;
        p.tx.commit()?;
        Ok(())
    }

    pub fn available_customer_advances(
        &self,
        customer: Uuid,
        as_of: NaiveDate,
    ) -> Result<Vec<AvailableAdvance>> {
        let account = self.active_account()?;
        let mut query = self.db.prepare(
            "WITH balances AS (
               SELECT a.id,a.receipt_date,a.reference,a.amount_paise-coalesce(sum(x.amount_paise),0) AS available
               FROM customer_advances a LEFT JOIN customer_advance_applications x ON x.company_id=a.company_id AND x.advance_id=a.id
               WHERE a.company_id=?1 AND a.customer_id=?2 AND a.receipt_date<=?3
               GROUP BY a.id
             ) SELECT id,receipt_date,reference,available FROM balances WHERE available>0 ORDER BY receipt_date,id",
        )?;
        let rows = query.query_map(
            params![account.company_id, customer.to_string(), as_of.to_string()],
            |row| {
                Ok(AvailableAdvance {
                    id: row.get(0)?,
                    date: row.get(1)?,
                    reference: row.get(2)?,
                    available_paise: row.get(3)?,
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

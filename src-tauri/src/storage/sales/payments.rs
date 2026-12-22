use std::collections::HashSet;

use super::*;

mod history;
mod receipts;
pub use history::BillPaymentHistoryRow;
mod reversals;
pub use receipts::CustomerPaymentReceipt;
pub use reversals::{PaymentReversal, ReversePaymentInput};

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaymentDirection {
    CustomerReceipt,
    SupplierPayment,
}

struct DocumentTable {
    table: &'static str,
    party_table: &'static str,
    party_column: &'static str,
    date_column: &'static str,
    total_column: &'static str,
    reference_sql: &'static str,
    allocation_column: &'static str,
    credited_sql: &'static str,
}

impl PaymentDirection {
    fn document(self) -> DocumentTable {
        match self {
            Self::CustomerReceipt => DocumentTable {
                table: "sales_invoices",
                party_table: "customers",
                party_column: "customer_id",
                date_column: "invoice_date",
                total_column: "total_paise",
                reference_sql: "d.invoice_number",
                allocation_column: "sales_invoice_id",
                credited_sql:
                    "(SELECT coalesce(sum(n.receivable_credit_paise),0) FROM sales_credit_notes n
                  WHERE n.company_id=d.company_id AND n.invoice_id=d.id AND n.deleted_at IS NULL
                  AND (?2 IS NULL OR n.note_date<=?2))",
            },
            Self::SupplierPayment => DocumentTable {
                table: "purchase_bills",
                party_table: "suppliers",
                party_column: "supplier_id",
                date_column: "bill_date",
                total_column: "payable_paise",
                reference_sql: "json_extract(d.snapshot_json,'$.supplierReference')",
                allocation_column: "purchase_bill_id",
                credited_sql: "((SELECT coalesce(sum(n.total_paise-n.receivable_paise),0) FROM purchase_credit_notes n
                     WHERE n.company_id=d.company_id AND n.bill_id=d.id AND (?2 IS NULL OR n.note_date<=?2))
                    +(SELECT coalesce(sum(s.amount_paise),0) FROM supplier_credit_settlements s
                      WHERE s.company_id=d.company_id AND s.target_bill_id=d.id AND (?2 IS NULL OR s.settled_on<=?2)))",
            },
        }
    }
}

impl DocumentTable {
    fn opening_paid_sql() -> &'static str {
        "(SELECT coalesce(sum(a.amount_paise),0) FROM opening_balance_allocations a
          JOIN payments p ON p.company_id=a.company_id AND p.id=a.payment_id
          WHERE a.company_id=o.company_id AND a.balance_id=o.id AND p.deleted_at IS NULL
          AND (?2 IS NULL OR p.payment_date<=?2)
          AND NOT EXISTS(SELECT 1 FROM payment_reversals r WHERE r.company_id=p.company_id AND r.payment_id=p.id AND (?2 IS NULL OR r.reversal_date<=?2)))"
    }

    fn active_document_sql(&self) -> &'static str {
        if self.table == "sales_invoices" {
            "AND NOT EXISTS(SELECT 1 FROM sales_invoice_cancellations c
                WHERE c.company_id=d.company_id AND c.invoice_id=d.id
                  AND (?2 IS NULL OR c.cancellation_date<=?2))"
        } else {
            "AND NOT EXISTS(SELECT 1 FROM purchase_bill_cancellations c WHERE c.company_id=d.company_id
              AND c.bill_id=d.id AND (?2 IS NULL OR c.cancellation_date<=?2))"
        }
    }

    // Callers bind the company, dates and IDs. These identifiers come solely from PaymentDirection.
    fn paid_amount_sql(&self) -> String {
        let cash = format!(
            "(SELECT coalesce(sum(a.amount_paise),0) FROM payment_allocations a
              JOIN payments p ON p.company_id=a.company_id AND p.id=a.payment_id
              WHERE a.company_id=d.company_id AND a.{}=d.id
              AND a.deleted_at IS NULL AND p.deleted_at IS NULL
              AND (?2 IS NULL OR p.payment_date<=?2)
              AND NOT EXISTS(SELECT 1 FROM payment_reversals r WHERE r.company_id=p.company_id AND r.payment_id=p.id AND (?2 IS NULL OR r.reversal_date<=?2)))",
            self.allocation_column
        );
        if self.table == "sales_invoices" {
            format!("({cash} + (SELECT coalesce(sum(a.amount_paise),0) FROM customer_advance_applications a
              WHERE a.company_id=d.company_id AND a.invoice_id=d.id AND (?2 IS NULL OR a.application_date<=?2)))")
        } else {
            cash
        }
    }

    fn balances_sql(&self) -> String {
        format!(
            "WITH balances AS (
                SELECT d.id,t.id AS party_id,t.name AS party_name,
                 d.{date} AS document_date,{reference} AS document_reference,
                 d.{total} AS total,{paid} AS paid,{credited} AS credited,0 AS opening,d.due_date AS due_date
                FROM {table} d JOIN {party_table} t ON t.company_id=d.company_id AND t.id=d.{party}
                WHERE d.company_id=?1 AND d.{date}<=?2 AND (?3 IS NULL OR t.id=?3)
                  AND d.deleted_at IS NULL {active}
                UNION ALL
                SELECT o.id,t.id,t.name,o.opening_date,'Opening balance · ' || o.reference,
                       o.amount_paise,{opening_paid},0,1,NULL
                FROM party_opening_balances o JOIN {party_table} t ON t.company_id=o.company_id AND t.id=o.{party}
                WHERE o.company_id=?1 AND o.opening_date<=?2 AND (?3 IS NULL OR t.id=?3)
            )",
            date = self.date_column,
            reference = self.reference_sql,
            total = self.total_column,
            paid = self.paid_amount_sql(),
            credited = self.credited_sql,
            table = self.table,
            party_table = self.party_table,
            party = self.party_column,
            active = self.active_document_sql(),
            opening_paid = Self::opening_paid_sql(),
        )
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaymentMode {
    Cash,
    Bank,
}

impl PaymentMode {
    pub(super) fn account(self) -> &'static str {
        match self {
            Self::Cash => "cash",
            Self::Bank => "bank",
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AllocationInput {
    pub document_id: Uuid,
    pub amount_paise: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PaymentInput {
    pub request_id: Uuid,
    pub direction: PaymentDirection,
    pub party_id: Uuid,
    pub payment_date: NaiveDate,
    pub mode: PaymentMode,
    pub reference: Option<String>,
    pub allocations: Vec<AllocationInput>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MixedPaymentInput {
    cash_request_id: Uuid,
    bank_request_id: Uuid,
    direction: PaymentDirection,
    party_id: Uuid,
    document_id: Option<Uuid>,
    allocations: Option<Vec<AllocationInput>>,
    payment_date: NaiveDate,
    cash_paise: i64,
    bank_paise: i64,
    reference: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostedPayment {
    pub id: Uuid,
    pub payment_date: NaiveDate,
    pub total_paise: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutstandingDocument {
    pub document_id: String,
    pub party_id: String,
    pub party_name: String,
    pub document_date: String,
    pub document_reference: String,
    pub total_paise: i64,
    pub paid_paise: i64,
    pub credited_paise: i64,
    pub outstanding_paise: i64,
    pub opening_balance: bool,
    pub due_date: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutstandingParty {
    pub party_id: String,
    pub party_name: String,
    pub open_documents: i64,
    pub outstanding_paise: i64,
}

fn validate_outstanding_query(as_of: NaiveDate, limit: u32) -> Result<()> {
    if !(1..=200).contains(&limit) {
        return Err(Error::Invalid("Request between 1 and 200 rows at a time."));
    }
    period_month(as_of.with_day(1).expect("every month has a first day"))
}

impl Store {
    pub fn post_payment(&mut self, input: PaymentInput) -> Result<PostedPayment> {
        let p = self.begin_posting()?;
        let result = Self::post_payment_in(&p, input)?;
        p.tx.commit()?;
        Ok(result)
    }

    pub fn post_mixed_payment(&mut self, input: MixedPaymentInput) -> Result<()> {
        if input.cash_paise <= 0
            || input.bank_paise <= 0
            || input.cash_request_id == input.bank_request_id
        {
            return Err(Error::Invalid("Enter positive cash and bank amounts."));
        }
        let total = add(input.cash_paise, input.bank_paise)?;
        let allocations = match (input.document_id, input.allocations) {
            (Some(document_id), None) => vec![AllocationInput {
                document_id,
                amount_paise: total,
            }],
            (None, Some(rows)) if (1..=500).contains(&rows.len()) => rows,
            _ => {
                return Err(Error::Invalid(
                    "Choose the documents to allocate this payment to.",
                ))
            }
        };
        let single_document = (allocations.len() == 1).then(|| allocations[0].document_id);
        let mut seen = HashSet::new();
        let mut cash = Vec::new();
        let mut bank = Vec::new();
        let mut remaining_cash = input.cash_paise;
        let mut allocated = 0;
        for row in allocations {
            if row.amount_paise <= 0 || !seen.insert(row.document_id) {
                return Err(Error::Invalid(
                    "Allocate a positive amount once per document.",
                ));
            }
            allocated = add(allocated, row.amount_paise)?;
            let cash_amount = remaining_cash.min(row.amount_paise);
            let bank_amount = row.amount_paise - cash_amount;
            remaining_cash -= cash_amount;
            if cash_amount > 0 {
                cash.push(AllocationInput {
                    document_id: row.document_id,
                    amount_paise: cash_amount,
                });
            }
            if bank_amount > 0 {
                bank.push(AllocationInput {
                    document_id: row.document_id,
                    amount_paise: bank_amount,
                });
            }
        }
        if allocated != total {
            return Err(Error::Invalid(
                "The allocations must equal the cash and bank amounts.",
            ));
        }
        let p = self.begin_posting()?;
        for (request_id, mode, allocations) in [
            (input.cash_request_id, PaymentMode::Cash, cash),
            (input.bank_request_id, PaymentMode::Bank, bank),
        ] {
            Self::post_payment_in(
                &p,
                PaymentInput {
                    request_id,
                    direction: input.direction,
                    party_id: input.party_id,
                    payment_date: input.payment_date,
                    mode,
                    reference: input.reference.clone(),
                    allocations,
                },
            )?;
        }
        Self::link_mixed_payment(
            &p,
            input.cash_request_id,
            input.bank_request_id,
            input.cash_paise,
            input.bank_paise,
            single_document,
        )?;
        p.tx.commit()?;
        Ok(())
    }

    fn link_mixed_payment(
        p: &Posting<'_>,
        cash_id: Uuid,
        bank_id: Uuid,
        cash_paise: i64,
        bank_paise: i64,
        document_id: Option<Uuid>,
    ) -> Result<()> {
        let id = cash_id.to_string();
        let linked: Option<String> =
            p.tx.query_row(
                "SELECT json_extract(new_values_json,'$.bankPaymentId') FROM audit_events
             WHERE company_id=?1 AND entity_type='mixed_payment' AND entity_id=?2",
                params![p.company(), id],
                |row| row.get(0),
            )
            .optional()?;
        let bank_id = bank_id.to_string();
        if let Some(linked) = linked {
            if linked != bank_id {
                return Err(Error::Invalid(
                    "This cash payment already belongs to a different split.",
                ));
            }
        } else {
            let used: bool = p.tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM audit_events WHERE company_id=?1 AND entity_type='mixed_payment'
                 AND json_extract(new_values_json,'$.bankPaymentId')=?2)", params![p.company(),bank_id], |row| row.get(0),
            )?;
            if used {
                return Err(Error::Invalid(
                    "This bank payment already belongs to a different split.",
                ));
            }
            p.audit(
                "mixed_payment",
                &id,
                json!({"cashPaymentId":id,"bankPaymentId":bank_id,
                "cashPaise":cash_paise,"bankPaise":bank_paise,"documentId":document_id}),
            )?;
        }
        Ok(())
    }

    pub(super) fn post_invoice_payment(
        p: &Posting<'_>,
        document_id: Uuid,
        party_id: &str,
        payment_date: NaiveDate,
        split: SalePayment,
    ) -> Result<()> {
        if split.cash_paise < 0
            || split.bank_paise < 0
            || split.cash_request_id == split.bank_request_id
        {
            return Err(Error::Invalid("Enter valid payment amounts."));
        }
        if add(split.cash_paise, split.bank_paise)? == 0 {
            return Err(Error::Invalid("Enter a positive payment amount."));
        }
        let party_id =
            Uuid::parse_str(party_id).map_err(|_| Error::Invalid("Invalid customer."))?;
        for (request_id, mode, amount_paise) in [
            (split.cash_request_id, PaymentMode::Cash, split.cash_paise),
            (split.bank_request_id, PaymentMode::Bank, split.bank_paise),
        ] {
            if amount_paise > 0 {
                Self::post_payment_in(
                    p,
                    PaymentInput {
                        request_id,
                        mode,
                        party_id,
                        payment_date,
                        direction: PaymentDirection::CustomerReceipt,
                        reference: None,
                        allocations: vec![AllocationInput {
                            document_id,
                            amount_paise,
                        }],
                    },
                )?;
            }
        }
        if split.cash_paise > 0 && split.bank_paise > 0 {
            Self::link_mixed_payment(
                p,
                split.cash_request_id,
                split.bank_request_id,
                split.cash_paise,
                split.bank_paise,
                Some(document_id),
            )?;
        }
        Ok(())
    }

    fn post_payment_in(p: &Posting<'_>, input: PaymentInput) -> Result<PostedPayment> {
        if input.allocations.is_empty() || input.allocations.len() > 500 {
            return Err(Error::Invalid(
                "Enter between 1 and 500 payment allocations.",
            ));
        }
        let reference = input
            .reference
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if reference.is_some_and(|value| value.len() > 120) {
            return Err(Error::Invalid(
                "Enter a payment reference of up to 120 bytes.",
            ));
        }
        let id = input.request_id.to_string();
        let request = serde_json::to_string(&input).expect("payment input serializes");
        if let Some((previous, snapshot)) =
            p.tx.query_row(
                "SELECT request_json,snapshot_json FROM payments WHERE company_id=?1 AND id=?2",
                params![p.company(), id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()?
        {
            if previous != request {
                return Err(Error::Invalid(
                    "This request ID was already used for a different payment.",
                ));
            }
            return serde_json::from_str(&snapshot)
                .map_err(|_| Error::Invalid("The saved payment snapshot could not be read."));
        }

        open_year(&p.tx, p.company(), input.payment_date)?;
        let date = input.payment_date.to_string();
        let party = input.party_id.to_string();
        let document = input.direction.document();
        let party_name: String =
            p.tx.query_row(
                &format!(
                    "SELECT name FROM {} WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL",
                    document.party_table
                ),
                params![p.company(), party],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(Error::Invalid(
                "Select a customer or supplier from this company.",
            ))?;

        let total_paise =
            p.validate_allocations(input.direction, &input.allocations, &party, &date, true)?;
        let result = PostedPayment {
            id: input.request_id,
            payment_date: input.payment_date,
            total_paise,
        };
        let mut snapshot = json!(result);
        snapshot["direction"] = json!(input.direction);
        snapshot["mode"] = json!(input.mode);
        snapshot["reference"] = json!(reference);
        snapshot["partyId"] = json!(input.party_id);
        snapshot["partyName"] = json!(party_name);
        snapshot["allocations"] = json!(input.allocations);

        let (customer_id, supplier_id, journal) = match input.direction {
            PaymentDirection::CustomerReceipt => (
                Some(party.as_str()),
                None,
                [
                    (input.mode.account(), None, total_paise, 0),
                    (
                        "trade_receivables",
                        Some(JournalParty::Customer(&party)),
                        0,
                        total_paise,
                    ),
                ],
            ),
            PaymentDirection::SupplierPayment => (
                None,
                Some(party.as_str()),
                [
                    (
                        "trade_payables",
                        Some(JournalParty::Supplier(&party)),
                        total_paise,
                        0,
                    ),
                    (input.mode.account(), None, 0, total_paise),
                ],
            ),
        };
        p.tx.execute(
            "INSERT INTO payments (id,company_id,customer_id,supplier_id,payment_date,mode,reference,
             total_paise,request_json,snapshot_json,created_at,updated_at,device_id)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?11,?12)",
            params![id, p.company(), customer_id, supplier_id, date, input.mode.account(), reference,
                total_paise, request, snapshot.to_string(), p.stamp, p.device],
        )?;
        {
            let mut insert = p.tx.prepare(&format!(
                "INSERT INTO payment_allocations (id,company_id,payment_id,{},amount_paise,
                 created_at,updated_at,device_id) VALUES (?1,?2,?3,?4,?5,?6,?6,?7)",
                document.allocation_column
            ))?;
            for allocation in &input.allocations {
                let document_id = allocation.document_id.to_string();
                let is_opening = p.tx.execute(
                    "INSERT INTO opening_balance_allocations(company_id,payment_id,balance_id,amount_paise)
                     SELECT company_id,?1,id,?2 FROM party_opening_balances WHERE company_id=?3 AND id=?4",
                    params![id,allocation.amount_paise,p.company(),document_id],
                )?;
                if is_opening > 0 {
                    continue;
                }
                insert.execute(params![
                    Uuid::new_v4().to_string(),
                    p.company(),
                    id,
                    document_id,
                    allocation.amount_paise,
                    p.stamp,
                    p.device
                ])?;
            }
        }
        let source = Source {
            location: None,
            kind: "payment",
            id: &id,
            date: &date,
        };
        p.journal(&source, &journal)?;
        p.audit("payment", &id, snapshot)?;
        Ok(result)
    }

    pub fn payment(&self, id: Uuid) -> Result<Value> {
        let account = self.active_account()?;
        let snapshot: String = self.db.query_row(
            "SELECT CASE WHEN r.payment_id IS NULL THEN p.snapshot_json ELSE json_set(p.snapshot_json,'$.reversal',json_object('date',r.reversal_date,'reason',r.reason,'reversedAt',r.created_at)) END
             FROM payments p LEFT JOIN payment_reversals r ON r.company_id=p.company_id AND r.payment_id=p.id
             WHERE p.company_id=?1 AND p.id=?2 AND p.deleted_at IS NULL",
            params![account.company_id, id.to_string()], |row| row.get(0),
        ).optional()?.ok_or(Error::Invalid("The payment was not found in this company."))?;
        serde_json::from_str(&snapshot)
            .map_err(|_| Error::Invalid("The saved payment snapshot could not be read."))
    }

    pub fn outstanding_documents(
        &self,
        direction: PaymentDirection,
        as_of: NaiveDate,
        party_id: Option<Uuid>,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<OutstandingDocument>> {
        validate_outstanding_query(as_of, limit)?;
        self.query_outstanding_documents(direction, as_of, party_id, i64::from(limit), offset, None)
    }

    pub fn outstanding_documents_export(
        &self,
        direction: PaymentDirection,
        as_of: NaiveDate,
        party_id: Option<Uuid>,
    ) -> Result<Vec<OutstandingDocument>> {
        validate_outstanding_query(as_of, 1)?;
        self.query_outstanding_documents(direction, as_of, party_id, -1, 0, None)
    }

    pub fn outstanding_document(
        &self,
        direction: PaymentDirection,
        as_of: NaiveDate,
        document_id: Uuid,
    ) -> Result<Option<OutstandingDocument>> {
        validate_outstanding_query(as_of, 1)?;
        Ok(self
            .query_outstanding_documents(direction, as_of, None, 1, 0, Some(document_id))?
            .into_iter()
            .next())
    }

    fn query_outstanding_documents(
        &self,
        direction: PaymentDirection,
        as_of: NaiveDate,
        party_id: Option<Uuid>,
        limit: i64,
        offset: u32,
        document_id: Option<Uuid>,
    ) -> Result<Vec<OutstandingDocument>> {
        let account = self.active_account()?;
        let mut query = self.db.prepare(&format!(
            "{}
            SELECT id,party_id,party_name,document_date,document_reference,total,paid,credited,total-paid-credited,opening,due_date
            FROM balances WHERE total>paid+credited AND (?6 IS NULL OR id=?6) ORDER BY document_date,id LIMIT ?4 OFFSET ?5",
            direction.document().balances_sql()
        ))?;
        let rows = query.query_map(
            params![
                account.company_id,
                as_of.to_string(),
                party_id.map(|id| id.to_string()),
                limit,
                offset,
                document_id.map(|id| id.to_string())
            ],
            |row| {
                Ok(OutstandingDocument {
                    document_id: row.get(0)?,
                    party_id: row.get(1)?,
                    party_name: row.get(2)?,
                    document_date: row.get(3)?,
                    document_reference: row.get(4)?,
                    total_paise: row.get(5)?,
                    paid_paise: row.get(6)?,
                    credited_paise: row.get(7)?,
                    outstanding_paise: row.get(8)?,
                    opening_balance: row.get(9)?,
                    due_date: row.get(10)?,
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn outstanding_parties(
        &self,
        direction: PaymentDirection,
        as_of: NaiveDate,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<OutstandingParty>> {
        let account = self.active_account()?;
        validate_outstanding_query(as_of, limit)?;
        let mut query = self.db.prepare(&format!(
            "{}
             SELECT party_id,party_name,count(*),sum(total-paid-credited) FROM balances
             WHERE total>paid+credited GROUP BY party_id,party_name ORDER BY party_name,party_id LIMIT ?4 OFFSET ?5",
            direction.document().balances_sql()
        ))?;
        let mut rows = query.query(params![
            account.company_id,
            as_of.to_string(),
            Option::<&str>::None,
            limit,
            offset
        ])?;
        let mut parties = Vec::new();
        while let Some(row) = rows.next()? {
            parties.push(OutstandingParty {
                party_id: row.get(0)?,
                party_name: row.get(1)?,
                open_documents: row.get(2)?,
                outstanding_paise: amount(i128::from(row.get::<_, i64>(3)?))?,
            });
        }
        Ok(parties)
    }
}

impl Posting<'_> {
    pub(super) fn supplier_bill_balance(
        &self,
        bill: &str,
        supplier: &str,
        date: &str,
    ) -> Result<i64> {
        let doc = PaymentDirection::SupplierPayment.document();
        let paid = doc.paid_amount_sql();
        let credited = doc.credited_sql;
        let sql = format!("SELECT d.payable_paise-{paid}-{credited},
            (SELECT EXISTS(SELECT 1 FROM payment_allocations a JOIN payments p ON p.company_id=a.company_id AND p.id=a.payment_id
              WHERE a.company_id=d.company_id AND a.purchase_bill_id=d.id AND a.deleted_at IS NULL AND p.deleted_at IS NULL
                AND (p.payment_date>?2 OR EXISTS(SELECT 1 FROM payment_reversals r WHERE r.company_id=p.company_id AND r.payment_id=p.id AND r.reversal_date>?2))
             UNION ALL SELECT 1 FROM purchase_credit_notes n WHERE n.company_id=d.company_id AND n.bill_id=d.id AND n.note_date>?2
             UNION ALL SELECT 1 FROM supplier_credit_settlements s WHERE s.company_id=d.company_id AND s.target_bill_id=d.id AND s.settled_on>?2))
            FROM purchase_bills d WHERE d.company_id=?1 AND d.supplier_id=?3 AND d.id=?4
            AND d.bill_date<=?2 AND d.deleted_at IS NULL AND NOT EXISTS(
              SELECT 1 FROM purchase_bill_cancellations c WHERE c.company_id=d.company_id AND c.bill_id=d.id)");
        let (balance, later): (i64, bool) = self
            .tx
            .query_row(&sql, params![self.company(), date, supplier, bill], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?
            .ok_or(Error::Invalid(
                "Select a bill from this supplier dated on or before the credit.",
            ))?;
        if later {
            return Err(Error::Invalid(
                "This date precedes a recorded payment or credit on the bill.",
            ));
        }
        Ok(balance)
    }

    pub(super) fn validate_allocations(
        &self,
        direction: PaymentDirection,
        allocations: &[AllocationInput],
        party: &str,
        payment_date: &str,
        include_opening: bool,
    ) -> Result<i64> {
        let doc = direction.document();
        let mut seen = HashSet::new();
        let mut total_paise = 0;
        let opening = if include_opening {
            format!(
                " UNION ALL SELECT o.opening_date,o.amount_paise-{} FROM party_opening_balances o
             WHERE o.company_id=?1 AND o.{}=?3 AND o.id=?4",
                DocumentTable::opening_paid_sql(),
                doc.party_column
            )
        } else {
            String::new()
        };
        let mut lookup = self.tx.prepare(&format!(
            "SELECT d.{date},d.{total}-{paid}-{credited} FROM {table} d
             WHERE d.company_id=?1 AND d.{party}=?3 AND d.id=?4 AND d.deleted_at IS NULL {active}{opening}",
            date = doc.date_column,
            total = doc.total_column,
            paid = doc.paid_amount_sql(),
            credited = doc.credited_sql,
            table = doc.table,
            party = doc.party_column,
            active = doc.active_document_sql(),
        ))?;
        for allocation in allocations {
            if allocation.amount_paise <= 0 || !seen.insert(allocation.document_id) {
                return Err(Error::Invalid(
                    "Allocate a positive amount once per document.",
                ));
            }
            let (document_date, outstanding): (String, i64) = lookup
                .query_row(
                    params![
                        self.company(),
                        Option::<&str>::None,
                        party,
                        allocation.document_id.to_string()
                    ],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?
                .ok_or(Error::Invalid(
                    "An allocated document was not found for this party.",
                ))?;
            let later_reversal: bool = self.tx.query_row(&format!(
                "SELECT EXISTS(SELECT 1 FROM payment_allocations a JOIN payment_reversals r ON r.company_id=a.company_id AND r.payment_id=a.payment_id
                  WHERE a.company_id=?1 AND a.{}=?2 AND a.deleted_at IS NULL AND r.reversal_date>?3
                  UNION ALL SELECT 1 FROM opening_balance_allocations a JOIN payment_reversals r ON r.company_id=a.company_id AND r.payment_id=a.payment_id
                  WHERE a.company_id=?1 AND a.balance_id=?2 AND r.reversal_date>?3)",doc.allocation_column),
                params![self.company(),allocation.document_id.to_string(),payment_date], |row| row.get(0))?;
            if later_reversal {
                return Err(Error::Invalid(
                    "Choose a payment date on or after the recorded reversal for this bill.",
                ));
            }
            if document_date.as_str() > payment_date {
                return Err(Error::Invalid(
                    "The payment date cannot be earlier than an allocated document.",
                ));
            }
            if allocation.amount_paise > outstanding {
                return Err(Error::Invalid(
                    "An allocation exceeds the document's outstanding balance.",
                ));
            }
            total_paise = add(total_paise, allocation.amount_paise)?;
        }
        Ok(total_paise)
    }
}

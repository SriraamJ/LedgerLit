use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReversePaymentInput {
    pub payment_id: Uuid,
    pub date: NaiveDate,
    pub reason: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentReversal {
    pub date: NaiveDate,
    pub reason: String,
    pub total_paise: i64,
    pub payment_count: usize,
}

struct PaymentLeg {
    id: String,
    date: String,
    customer: Option<String>,
    supplier: Option<String>,
    amount: i64,
}

pub(super) fn mixed_payment_pair(
    db: &Connection,
    company: &str,
    id: &str,
    date: &str,
) -> Result<Option<(String, String)>> {
    Ok(db
        .query_row(
            "SELECT cash_id,bank_id FROM (
            SELECT json_extract(new_values_json,'$.cashPaymentId') cash_id,
                   json_extract(new_values_json,'$.bankPaymentId') bank_id
            FROM audit_events WHERE company_id=?1 AND entity_type='mixed_payment'
            UNION ALL
            SELECT json_extract(request_json,'$.payment.cashRequestId'),
                   json_extract(request_json,'$.payment.bankRequestId')
            FROM sales_invoices WHERE company_id=?1 AND invoice_date=?3
              AND json_extract(request_json,'$.payment.cashPaise')>0
              AND json_extract(request_json,'$.payment.bankPaise')>0
         ) WHERE cash_id=?2 OR bank_id=?2 LIMIT 1",
            params![company, id, date],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

fn payment_leg(tx: &Transaction<'_>, company: &str, id: String) -> Result<PaymentLeg> {
    Ok(tx
        .query_row(
            "SELECT payment_date,customer_id,supplier_id,total_paise FROM payments
         WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL",
            params![company, id],
            |row| {
                Ok(PaymentLeg {
                    id: id.clone(),
                    date: row.get(0)?,
                    customer: row.get(1)?,
                    supplier: row.get(2)?,
                    amount: row.get(3)?,
                })
            },
        )
        .optional()?
        .ok_or(Error::Invalid(
            "The original payment was not found in this company.",
        ))?)
}

impl Store {
    pub fn reverse_payment(
        &mut self,
        input: ReversePaymentInput,
        preview: bool,
    ) -> Result<PaymentReversal> {
        let p = self.begin_posting()?;
        let reason = required(
            &input.reason,
            1000,
            "Enter a reason for reversing the payment.",
        )?;
        let date = input.date.to_string();
        let original = payment_leg(&p.tx, p.company(), input.payment_id.to_string())?;
        let mut legs = vec![original];
        if let Some((cash, bank)) =
            mixed_payment_pair(&p.tx, p.company(), &legs[0].id, &legs[0].date)?
        {
            let other = if cash == legs[0].id { bank } else { cash };
            let second = payment_leg(&p.tx, p.company(), other)?;
            if second.date != legs[0].date
                || second.customer != legs[0].customer
                || second.supplier != legs[0].supplier
            {
                return Err(Error::Invalid(
                    "The two parts of the mixed payment could not be matched.",
                ));
            }
            legs.push(second);
        }
        let total_paise = legs.iter().try_fold(0, |sum, leg| add(sum, leg.amount))?;
        let result = PaymentReversal {
            date: input.date,
            reason: reason.into(),
            total_paise,
            payment_count: legs.len(),
        };

        let mut already_reversed = 0;
        for leg in &legs {
            let existing: Option<(String, String)> = p.tx.query_row(
                "SELECT reversal_date,reason FROM payment_reversals WHERE company_id=?1 AND payment_id=?2",
                params![p.company(),leg.id], |r| Ok((r.get(0)?,r.get(1)?)),
            ).optional()?;
            if let Some((saved_date, saved_reason)) = existing {
                if saved_date != date || saved_reason != reason {
                    return Err(Error::Invalid(
                        "This payment was already reversed with a different date or reason.",
                    ));
                }
                already_reversed += 1;
            }
        }
        if already_reversed == legs.len() {
            return Ok(result);
        }
        if already_reversed != 0 {
            return Err(Error::Invalid(
                "Only part of this mixed payment had a reversal. Review the audit log.",
            ));
        }
        if date < legs[0].date {
            return Err(Error::Invalid(
                "The reversal date cannot be before the payment date.",
            ));
        }
        open_year(&p.tx, p.company(), input.date)?;

        for leg in &legs {
            let dependent_credit: bool = p.tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM payment_allocations a
                    JOIN sales_credit_notes n ON n.company_id=a.company_id AND n.invoice_id=a.sales_invoice_id
                    WHERE a.company_id=?1 AND a.payment_id=?2 AND a.deleted_at IS NULL AND n.deleted_at IS NULL
                      AND n.total_paise>n.receivable_credit_paise
                    UNION ALL
                    SELECT 1 FROM payment_allocations a
                    JOIN purchase_credit_notes n ON n.company_id=a.company_id AND n.bill_id=a.purchase_bill_id
                    WHERE a.company_id=?1 AND a.payment_id=?2 AND a.deleted_at IS NULL AND n.receivable_paise>0)",
                params![p.company(),leg.id], |r| r.get(0),
            )?;
            if dependent_credit {
                return Err(Error::Invalid("An allocated bill has a credit with a refund balance. Review that credit before reversing this payment."));
            }
            let entries = {
                let mut query = p.tx.prepare("SELECT account_code,party_id,supplier_id,credit_paise,debit_paise
                    FROM journal_lines WHERE company_id=?1 AND source_type='payment' AND source_id=?2 AND deleted_at IS NULL")?;
                let rows = query.query_map(params![p.company(), leg.id], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                    ))
                })?;
                rows.collect::<rusqlite::Result<Vec<_>>>()?
            };
            let debit = entries.iter().try_fold(0, |sum, entry| add(sum, entry.3))?;
            let credit = entries.iter().try_fold(0, |sum, entry| add(sum, entry.4))?;
            if debit != leg.amount || credit != leg.amount {
                return Err(Error::Invalid(
                    "The original payment journal could not be matched.",
                ));
            }
            if preview {
                continue;
            }
            let reversed = entries
                .iter()
                .map(|(account, customer, supplier, debit, credit)| {
                    let party = customer
                        .as_deref()
                        .map(JournalParty::Customer)
                        .or_else(|| supplier.as_deref().map(JournalParty::Supplier));
                    (account.as_str(), party, *debit, *credit)
                })
                .collect::<Vec<_>>();
            let source = Source {
                location: None,
                kind: "payment_reversal",
                id: &leg.id,
                date: &date,
            };
            p.journal(&source, &reversed)?;
            p.tx.execute(
                "INSERT INTO payment_reversals(payment_id,company_id,reversal_date,reason,created_at,actor_user_id,device_id)
                 VALUES(?1,?2,?3,?4,?5,?6,?7)",
                params![leg.id,p.company(),date,reason,p.stamp,p.owner.user_id,p.device],
            )?;
            append_audit(
                &p.tx,
                &p.owner,
                &p.stamp,
                p.device,
                AuditChange {
                    action: "cancel",
                    entity_type: "payment",
                    entity_id: &leg.id,
                    old: None,
                    new: Some(json!({"date":input.date,"reversedPaise":leg.amount})),
                    reason: Some(reason),
                },
            )?;
        }
        if !preview {
            p.tx.commit()?;
        }
        Ok(result)
    }
}

use super::{payments::PaymentMode, *};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RefundInput {
    pub request_id: Uuid,
    pub credit_note_id: Uuid,
    pub date: NaiveDate,
    pub mode: PaymentMode,
    pub amount_paise: i64,
    pub reference: Option<String>,
    pub reason: String,
}

impl Store {
    pub fn post_customer_refund(&mut self, input: RefundInput) -> Result<()> {
        let p = self.begin_posting()?;
        let id = input.request_id.to_string();
        let note = input.credit_note_id.to_string();
        let date = input.date.to_string();
        let reference = input
            .reference
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if reference.is_some_and(|value| value.len() > 120 || value.chars().any(char::is_control)) {
            return Err(Error::Invalid(
                "Enter a payment reference of up to 120 bytes.",
            ));
        }
        let reason = required(
            &input.reason,
            1000,
            "Enter a refund reason of up to 1000 bytes.",
        )?;
        amount(i128::from(input.amount_paise))?;
        if input.amount_paise == 0 {
            return Err(Error::Invalid("Enter a positive refund amount."));
        }
        let existing =
            p.tx.query_row(
                "SELECT credit_note_id,refund_date,mode,amount_paise,reference,reason
             FROM customer_refunds WHERE company_id=?1 AND id=?2",
                params![p.company(), id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, String>(5)?,
                    ))
                },
            )
            .optional()?;
        if let Some((saved_note, saved_date, mode, amount, saved_reference, saved_reason)) =
            existing
        {
            if saved_note == note
                && saved_date == date
                && mode == input.mode.account()
                && amount == input.amount_paise
                && saved_reference.as_deref() == reference
                && saved_reason == reason
            {
                return Ok(());
            }
            return Err(Error::Invalid(
                "This request ID was already used for a different refund.",
            ));
        }
        open_year(&p.tx, p.company(), input.date)?;
        let (note_date, number, customer, payable, refunded): (String, String, String, i64, i64) = p.tx.query_row(
            "SELECT n.note_date,n.note_number,s.customer_id,n.total_paise-n.receivable_credit_paise,
                (SELECT coalesce(sum(r.amount_paise),0) FROM customer_refunds r
                 WHERE r.company_id=n.company_id AND r.credit_note_id=n.id)
             FROM sales_credit_notes n JOIN sales_invoices s ON s.company_id=n.company_id AND s.id=n.invoice_id
             WHERE n.company_id=?1 AND n.id=?2 AND n.deleted_at IS NULL",
            params![p.company(),note], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?)),
        ).optional()?.ok_or(Error::Invalid("Select a posted credit note from this company."))?;
        if date < note_date {
            return Err(Error::Invalid(
                "The refund date must be on or after the credit note date.",
            ));
        }
        let remaining = payable - refunded;
        if input.amount_paise > remaining {
            return Err(Error::Invalid(
                "The refund exceeds the amount still owed on this credit note.",
            ));
        }
        p.tx.execute(
            "INSERT INTO customer_refunds(id,company_id,credit_note_id,refund_date,mode,amount_paise,reference,reason,created_at,device_id)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![id,p.company(),note,date,input.mode.account(),input.amount_paise,reference,reason,p.stamp,p.device],
        )?;
        let source = Source {
            location: None,
            kind: "customer_refund",
            id: &id,
            date: &date,
        };
        p.journal(
            &source,
            &[
                (
                    "customer_refunds_payable",
                    Some(JournalParty::Customer(&customer)),
                    input.amount_paise,
                    0,
                ),
                (input.mode.account(), None, 0, input.amount_paise),
            ],
        )?;
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "create",
                entity_type: "customer_refund",
                entity_id: &id,
                reason: Some(reason),
                old: Some(json!({"refundRemainingPaise":remaining})),
                new: Some(
                    json!({"creditNoteId":note,"creditNoteNumber":number,"customerId":customer,"date":date,
                "mode":input.mode,"amountPaise":input.amount_paise,"reference":reference,
                "refundRemainingPaise":remaining-input.amount_paise}),
                ),
            },
        )?;
        p.tx.commit()?;
        Ok(())
    }
}

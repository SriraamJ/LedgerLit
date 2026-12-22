use super::*;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceiptAllocation {
    reference: String,
    document_date: String,
    amount_paise: i64,
    opening_balance: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomerPaymentReceipt {
    id: String,
    company_name: String,
    gstin: Option<String>,
    customer_name: String,
    payment_date: String,
    reference: Option<String>,
    cash_paise: i64,
    bank_paise: i64,
    total_paise: i64,
    allocations: Vec<ReceiptAllocation>,
}

impl Store {
    pub fn customer_payment_receipt(&self, id: Uuid) -> Result<CustomerPaymentReceipt> {
        let account = self.active_account()?;
        let tx = self.db.unchecked_transaction()?;
        let id = id.to_string();
        let company_id = &account.company_id;
        let (customer, payment_date, customer_name, reference): (String, String, String, Option<String>) = tx.query_row(
            "SELECT customer_id,payment_date,json_extract(snapshot_json,'$.partyName'),reference
             FROM payments WHERE company_id=?1 AND id=?2 AND customer_id IS NOT NULL AND deleted_at IS NULL",
            params![company_id,id], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)),
        ).optional()?.ok_or(Error::Invalid("Select a customer receipt from this company."))?;
        let pair = super::reversals::mixed_payment_pair(&tx, company_id, &id, &payment_date)?;
        let expected_count = if pair.is_some() { 2 } else { 1 };
        let (receipt_id, second_id) = pair.unwrap_or_else(|| (id.clone(), id));
        let (cash_paise, bank_paise, count): (i64, i64, i64) = tx.query_row(
            "SELECT coalesce(sum(CASE WHEN mode='cash' THEN total_paise END),0),
                    coalesce(sum(CASE WHEN mode='bank' THEN total_paise END),0),count(*)
             FROM payments WHERE company_id=?1 AND id IN (?2,?3)
               AND customer_id=?4 AND payment_date=?5 AND deleted_at IS NULL
               AND NOT EXISTS(SELECT 1 FROM payment_reversals r WHERE r.company_id=payments.company_id AND r.payment_id=payments.id)",
            params![company_id, receipt_id, second_id, customer, payment_date],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        if count != expected_count {
            return Err(Error::Invalid("The full receipt could not be found."));
        }

        let allocations = {
            let mut query = tx.prepare(
                "SELECT reference,document_date,sum(amount_paise),opening FROM (
                    SELECT i.id,i.invoice_number reference,i.invoice_date document_date,a.amount_paise,0 opening
                    FROM payment_allocations a
                    JOIN sales_invoices i ON i.company_id=a.company_id AND i.id=a.sales_invoice_id
                    WHERE a.company_id=?1 AND a.payment_id IN (?2,?3) AND a.deleted_at IS NULL AND i.customer_id=?4
                    UNION ALL
                    SELECT o.id,o.reference,o.opening_date,a.amount_paise,1
                    FROM opening_balance_allocations a
                    JOIN party_opening_balances o ON o.company_id=a.company_id AND o.id=a.balance_id
                    WHERE a.company_id=?1 AND a.payment_id IN (?2,?3) AND o.customer_id=?4
                 ) GROUP BY opening,id ORDER BY document_date,reference,id",
            )?;
            let rows = query.query_map(
                params![company_id, receipt_id, second_id, customer],
                |row| {
                    Ok(ReceiptAllocation {
                        reference: row.get(0)?,
                        document_date: row.get(1)?,
                        amount_paise: row.get(2)?,
                        opening_balance: row.get(3)?,
                    })
                },
            )?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        let total_paise = add(cash_paise, bank_paise)?;
        let allocated = allocations
            .iter()
            .try_fold(0, |sum, row| add(sum, row.amount_paise))?;
        if total_paise <= 0 || total_paise != allocated {
            return Err(Error::Invalid(
                "The receipt amounts do not match the recorded allocations.",
            ));
        }
        let (company_name, gstin) = tx.query_row(
            "SELECT coalesce(trade_name,legal_name),gstin FROM companies WHERE id=?1",
            [company_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        tx.commit()?;
        Ok(CustomerPaymentReceipt {
            id: receipt_id,
            company_name,
            gstin,
            customer_name,
            payment_date,
            reference,
            cash_paise,
            bank_paise,
            total_paise,
            allocations,
        })
    }
}

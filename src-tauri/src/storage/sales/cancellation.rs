use std::collections::BTreeMap;

use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CancelInvoiceInput {
    pub(super) invoice_id: Uuid,
    pub(super) date: NaiveDate,
    pub(super) reason: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InvoiceCancellation {
    invoice_id: Uuid,
    invoice_number: String,
    date: NaiveDate,
    reason: String,
    cancelled_at: String,
    reversed_total_paise: i64,
    restored_value_paise: i64,
}

struct OriginalIssue {
    id: String,
    product: String,
    location: Option<String>,
    quantity: i64,
    value: i64,
}

impl Store {
    pub fn cancel_sales_invoice(
        &mut self,
        input: CancelInvoiceInput,
        preview: bool,
    ) -> Result<InvoiceCancellation> {
        let p = self.begin_posting()?;
        let result = Self::cancel_sale_in(&p, input)?;
        if preview {
            p.tx.rollback()?;
        } else {
            p.tx.commit()?;
        }
        Ok(result)
    }

    pub(super) fn cancel_sale_in(
        p: &Posting<'_>,
        input: CancelInvoiceInput,
    ) -> Result<InvoiceCancellation> {
        let id = input.invoice_id.to_string();
        let reason = required(
            &input.reason,
            1_000,
            "Enter a reason for cancelling the invoice.",
        )?;
        let (number, invoice_date, total): (String, String, i64) =
            p.tx.query_row(
                "SELECT invoice_number,invoice_date,total_paise FROM sales_invoices
             WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL",
                params![p.company(), id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
            .ok_or(Error::Invalid("The invoice was not found in this company."))?;
        let invoice_date: NaiveDate = invoice_date
            .parse()
            .map_err(|_| Error::Invalid("The saved invoice date is invalid."))?;
        if let Some((date, saved_reason, stamp, value)) =
            p.tx.query_row(
                "SELECT cancellation_date,reason,created_at,restored_value_paise
             FROM sales_invoice_cancellations WHERE company_id=?1 AND invoice_id=?2",
                params![p.company(), id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                },
            )
            .optional()?
        {
            if date != input.date.to_string() || saved_reason != reason {
                return Err(Error::Invalid(
                    "This invoice already has a cancellation with a different date or reason.",
                ));
            }
            return Ok(InvoiceCancellation {
                invoice_id: input.invoice_id,
                invoice_number: number,
                date: input.date,
                reason: saved_reason,
                cancelled_at: stamp,
                reversed_total_paise: total,
                restored_value_paise: value,
            });
        }
        let original_month = invoice_date.with_day(1).expect("a month has a first day");
        if find_period(&p.tx, p.company(), &original_month.to_string())?
            .is_some_and(|period| period.locked_at.is_some() || period.filed_at.is_some())
            || filing::filed_gstr1(&p.tx, p.company(), &original_month.to_string(), false)?
        {
            return Err(Error::Invalid("This invoice is in a locked or filed period. Open the invoice and create a credit note in an open period."));
        }
        if input.date < invoice_date || input.date.with_day(1) != Some(original_month) {
            return Err(Error::Invalid(
                "Choose an effective date on or after the invoice date in the same filing month.",
            ));
        }
        open_year(&p.tx, p.company(), invoice_date)?;
        open_year(&p.tx, p.company(), input.date)?;
        let (paid, credited): (bool, bool) = p.tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM payment_allocations a
                 JOIN payments p ON p.company_id=a.company_id AND p.id=a.payment_id
                 WHERE a.company_id=?1 AND a.sales_invoice_id=?2 AND a.deleted_at IS NULL AND p.deleted_at IS NULL
                   AND NOT EXISTS(SELECT 1 FROM payment_reversals r WHERE r.company_id=p.company_id AND r.payment_id=p.id AND r.reversal_date<=?3))
                OR EXISTS(SELECT 1 FROM customer_advance_applications WHERE company_id=?1 AND invoice_id=?2),
                EXISTS(SELECT 1 FROM sales_credit_notes n WHERE n.company_id=?1 AND n.invoice_id=?2 AND n.deleted_at IS NULL)",
            params![p.company(), id, input.date.to_string()], |row| Ok((row.get(0)?,row.get(1)?)),
        )?;
        if paid {
            return Err(Error::Invalid("A receipt or advance is allocated to this invoice. Use an adjustment that accounts for the received payment."));
        }
        if credited {
            return Err(Error::Invalid("This invoice already has a posted credit note. Review the existing adjustment before making further changes."));
        }

        let date = input.date.to_string();
        let value = p.restore_cancelled_invoice_stock(&id, &date)?;
        p.reverse_cancelled_invoice_journal(&id, &date, total, value)?;
        let result = InvoiceCancellation {
            invoice_id: input.invoice_id,
            invoice_number: number,
            date: input.date,
            reason: reason.into(),
            cancelled_at: p.stamp.clone(),
            reversed_total_paise: total,
            restored_value_paise: value,
        };
        p.tx.execute(
            "INSERT INTO sales_invoice_cancellations
             (invoice_id,company_id,cancellation_date,reason,restored_value_paise,created_at,actor_user_id,device_id)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![id,p.company(),date,reason,value,p.stamp,p.owner.user_id,p.device],
        )?;
        let invalidated_export = p.tx.execute(
            "UPDATE filing_periods SET gstr1_exported_at=NULL,updated_at=?1,version=version+1,device_id=?2
             WHERE company_id=?3 AND starts_on=?4 AND gstr1_exported_at IS NOT NULL AND gstr1_filed_at IS NULL",
            params![p.stamp,p.device,p.company(),original_month.to_string()],
        )? > 0;
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "cancel",
                entity_type: "sales_invoice",
                entity_id: &id,
                old: Some(
                    json!({"status":"posted","invoiceNumber":result.invoice_number,"date":invoice_date,"totalPaise":total}),
                ),
                new: Some(
                    json!({"status":"cancelled","cancellation":result,"filingExportInvalidated":invalidated_export}),
                ),
                reason: Some(reason),
            },
        )?;
        Ok(result)
    }
}

impl Posting<'_> {
    fn restore_cancelled_invoice_stock(&self, invoice: &str, date: &str) -> Result<i64> {
        let expected = {
            let mut query = self.tx.prepare(
                "SELECT product_id,sum(quantity_milli) FROM sales_lines
                 WHERE company_id=?1 AND invoice_id=?2 AND deleted_at IS NULL GROUP BY product_id",
            )?;
            let rows = query.query_map(params![self.company(), invoice], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?;
            rows.collect::<rusqlite::Result<BTreeMap<_, _>>>()?
        };
        let movements = {
            let mut query = self.tx.prepare(
                "SELECT m.id,m.product_id,l.location_id,-m.quantity_milli,-m.value_paise
                 FROM stock_movements m JOIN stock_lots l ON l.company_id=m.company_id AND l.id=m.lot_id
                 WHERE m.company_id=?1 AND m.source_type='sales_invoice' AND m.source_id=?2 AND m.deleted_at IS NULL
                 ORDER BY l.received_on,l.receipt_sequence,m.rowid",
            )?;
            let rows = query.query_map(params![self.company(), invoice], |row| {
                Ok(OriginalIssue {
                    id: row.get(0)?,
                    product: row.get(1)?,
                    location: row.get(2)?,
                    quantity: row.get(3)?,
                    value: row.get(4)?,
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut quantities = BTreeMap::new();
        let mut value = 0;
        for issue in &movements {
            let count = quantities.entry(issue.product.clone()).or_default();
            *count = add(*count, issue.quantity)?;
            value = add(value, issue.value)?;
        }
        if expected.is_empty() || quantities != expected {
            return Err(Error::Invalid(
                "The original stock movements could not be verified.",
            ));
        }
        for issue in movements {
            let source = Source {
                location: issue.location.as_deref(),
                kind: "sales_invoice_cancellation",
                id: invoice,
                date,
            };
            self.restore_stock_issue(
                &source,
                &issue.product,
                &issue.id,
                issue.quantity,
                issue.value,
            )?;
        }
        Ok(value)
    }

    fn reverse_cancelled_invoice_journal(
        &self,
        invoice: &str,
        date: &str,
        total: i64,
        value: i64,
    ) -> Result<()> {
        let mut query = self.tx.prepare(
            "SELECT account_code,party_id,supplier_id,credit_paise,debit_paise FROM journal_lines
             WHERE company_id=?1 AND source_type='sales_invoice' AND source_id=?2 AND deleted_at IS NULL",
        )?;
        let rows = query
            .query_map(params![self.company(), invoice], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut receivable = 0;
        let mut cost = 0;
        let mut reversed = Vec::with_capacity(rows.len());
        for (account, customer, supplier, debit, credit) in &rows {
            match account.as_str() {
                "trade_receivables" => receivable = add(receivable, *credit)?,
                "cost_of_goods_sold" => cost = add(cost, *credit)?,
                _ => {}
            }
            let party = customer
                .as_deref()
                .map(JournalParty::Customer)
                .or_else(|| supplier.as_deref().map(JournalParty::Supplier));
            reversed.push((account.as_str(), party, *debit, *credit));
        }
        if receivable != total || cost != value {
            return Err(Error::Invalid(
                "The original invoice journal disagrees with its total or stock cost.",
            ));
        }
        let source = Source {
            location: None,
            kind: "sales_invoice_cancellation",
            id: invoice,
            date,
        };
        self.journal(&source, &reversed)
    }
}

use super::*;
use crate::storage::document_terms::BillKind;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BillPaymentHistoryRow {
    id: String,
    kind: String,
    date: String,
    reference: Option<String>,
    mode: Option<String>,
    amount_paise: i64,
    document_total_paise: i64,
    record_id: String,
    record_date: String,
}

impl Store {
    pub fn bill_payment_history(
        &self,
        kind: BillKind,
        id: Uuid,
    ) -> Result<Vec<BillPaymentHistoryRow>> {
        let account = self.active_account()?;
        let (table, column, other) = match kind {
            BillKind::Sale => ("sales_invoices", "sales_invoice_id",
                "SELECT n.id,'sales_credit',n.note_date,n.note_number,NULL,n.receivable_credit_paise,n.total_paise,n.id,n.note_date
                 FROM sales_credit_notes n WHERE n.company_id=?1 AND n.invoice_id=?2 AND n.deleted_at IS NULL
                 UNION ALL
                 SELECT a.id,'advance_applied',a.application_date,c.reference,c.mode,a.amount_paise,c.amount_paise,c.id,c.receipt_date
                 FROM customer_advance_applications a JOIN customer_advances c ON c.company_id=a.company_id AND c.id=a.advance_id
                 WHERE a.company_id=?1 AND a.invoice_id=?2"),
            BillKind::Purchase => ("purchase_bills", "purchase_bill_id",
                "SELECT n.id,'purchase_credit',n.note_date,n.reference,NULL,n.total_paise-n.receivable_paise,n.total_paise,n.id,n.note_date
                 FROM purchase_credit_notes n WHERE n.company_id=?1 AND n.bill_id=?2
                 UNION ALL
                 SELECT a.id,'supplier_credit_applied',a.settled_on,c.reference,NULL,a.amount_paise,c.total_paise,c.id,c.note_date
                 FROM supplier_credit_settlements a JOIN purchase_credit_notes c ON c.company_id=a.company_id AND c.id=a.credit_note_id
                 WHERE a.company_id=?1 AND a.target_bill_id=?2"),
        };
        let id = id.to_string();
        let present: bool = self.db.query_row(
            &format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL)"),
            params![account.company_id,id], |row| row.get(0),
        )?;
        if !present {
            return Err(Error::Invalid("Select a bill from this company."));
        }
        let mut query = self.db.prepare(&format!(
            "SELECT a.id,'payment',p.payment_date AS day,p.reference,p.mode,a.amount_paise,p.total_paise,p.id,p.payment_date
             FROM payment_allocations a JOIN payments p ON p.company_id=a.company_id AND p.id=a.payment_id
             WHERE a.company_id=?1 AND a.{column}=?2 AND a.deleted_at IS NULL AND p.deleted_at IS NULL
             UNION ALL
             SELECT a.id,'payment_reversal',r.reversal_date,p.reference,p.mode,-a.amount_paise,p.total_paise,p.id,p.payment_date
             FROM payment_allocations a JOIN payments p ON p.company_id=a.company_id AND p.id=a.payment_id
             JOIN payment_reversals r ON r.company_id=p.company_id AND r.payment_id=p.id
             WHERE a.company_id=?1 AND a.{column}=?2 AND a.deleted_at IS NULL AND p.deleted_at IS NULL
             UNION ALL {other}
             ORDER BY day,2,1",
        ))?;
        let rows = query.query_map(params![account.company_id, id], |row| {
            Ok(BillPaymentHistoryRow {
                id: row.get(0)?,
                kind: row.get(1)?,
                date: row.get(2)?,
                reference: row.get(3)?,
                mode: row.get(4)?,
                amount_paise: row.get(5)?,
                document_total_paise: row.get(6)?,
                record_id: row.get(7)?,
                record_date: row.get(8)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn purchase_credit_record(&self, credit_id: Uuid) -> Result<Value> {
        let account = self.active_account()?;
        let snapshot: String = self.db.query_row(
            "SELECT json_set(n.snapshot_json,'$.supplierName',s.name,'$.billReference',json_extract(b.snapshot_json,'$.supplierReference'),'$.reason',n.reason)
             FROM purchase_credit_notes n JOIN suppliers s ON s.company_id=n.company_id AND s.id=n.supplier_id
             JOIN purchase_bills b ON b.company_id=n.company_id AND b.id=n.bill_id
             WHERE n.company_id=?1 AND n.id=?2",
            params![account.company_id,credit_id.to_string()], |row| row.get(0),
        ).optional()?.ok_or(Error::Invalid("The supplier credit note was not found in this company."))?;
        serde_json::from_str(&snapshot)
            .map_err(|_| Error::Invalid("The supplier credit note could not be read."))
    }
}

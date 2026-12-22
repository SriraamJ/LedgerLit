use super::*;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BillKind {
    Sale,
    Purchase,
}

impl BillKind {
    pub fn code(self) -> &'static str {
        match self {
            Self::Sale => "sale",
            Self::Purchase => "purchase",
        }
    }
}

pub(super) fn validate_due_date(date: NaiveDate, due: Option<NaiveDate>) -> Result<()> {
    if due.is_some_and(|due| due < date || due.year() > 9999) {
        return Err(Error::Invalid(
            "Choose a due date on or after the bill date.",
        ));
    }
    Ok(())
}

impl Store {
    pub fn set_document_due_date(
        &mut self,
        kind: BillKind,
        id: Uuid,
        due_date: Option<NaiveDate>,
    ) -> Result<()> {
        let owner = self.owner()?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (table, date_column, cancellation_table, cancellation_key, entity) = match kind {
            BillKind::Sale => (
                "sales_invoices",
                "invoice_date",
                "sales_invoice_cancellations",
                "invoice_id",
                "sales_invoice",
            ),
            BillKind::Purchase => (
                "purchase_bills",
                "bill_date",
                "purchase_bill_cancellations",
                "bill_id",
                "purchase_bill",
            ),
        };
        let id = id.to_string();
        let (date, old, cancelled): (String, Option<String>, bool) = tx.query_row(
            &format!("SELECT d.{date_column},d.due_date,
              EXISTS(SELECT 1 FROM {cancellation_table} c WHERE c.company_id=d.company_id AND c.{cancellation_key}=d.id)
              FROM {table} d WHERE d.company_id=?1 AND d.id=?2 AND d.deleted_at IS NULL"),
            params![owner.company_id,id], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?)),
        ).optional()?.ok_or(Error::Invalid("Select a bill from this company."))?;
        if cancelled {
            return Err(Error::Invalid(
                "A cancelled bill cannot have its due date changed.",
            ));
        }
        let date = date
            .parse()
            .map_err(|_| Error::Invalid("The bill date could not be read."))?;
        validate_due_date(date, due_date)?;
        let new = due_date.map(|date| date.to_string());
        if old == new {
            return Ok(());
        }
        let stamp = now();
        tx.execute(&format!("UPDATE {table} SET due_date=?1,updated_at=?2,device_id=?3,version=version+1 WHERE company_id=?4 AND id=?5"),
            params![new,stamp,self.device_id,owner.company_id,id])?;
        append_audit(
            &tx,
            &owner,
            &stamp,
            &self.device_id,
            AuditChange {
                action: "update",
                entity_type: entity,
                entity_id: &id,
                old: Some(json!({"dueDate":old})),
                new: Some(json!({"dueDate":new})),
                reason: Some("Payment due date changed"),
            },
        )?;
        tx.commit()?;
        Ok(())
    }
}

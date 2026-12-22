use super::*;
use super::sales::purchases::{ItcStatus, PurchaseInput};

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DraftKind {
    Sale,
    Purchase,
}

impl DraftKind {
    pub fn code(self) -> &'static str {
        match self {
            Self::Sale => "sale",
            Self::Purchase => "purchase",
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct DraftLine {
    key: String,
    product_id: String,
    search: String,
    quantity: String,
    price: String,
    rate: String,
    discount: String,
    treatment: String,
    itc_status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    supplier_batch_number: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expiry_date: Option<String>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftData {
    party_id: String,
    sale_type: String,
    customer_name: String,
    customer_phone: String,
    customer_gstin: String,
    customer_state: String,
    customer_address: String,
    supplier_name: String,
    payment_mode: String,
    cash: String,
    bank: String,
    party_search: String,
    date: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    due_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    branch_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    salesperson_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    customer_pricing: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    credit_override_reason: Option<String>,
    pos: String,
    series_id: String,
    reference: String,
    rcm: bool,
    location_id: String,
    lines: Vec<DraftLine>,
    replacement_reference: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    correction_original_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quotation_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quotation_reference: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sales_order_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sales_order_reference: Option<String>,
    cash_request_id: Uuid,
    bank_request_id: Uuid,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftSummary {
    id: String,
    kind: String,
    party_name: String,
    date: String,
    reference: String,
    updated_at: String,
    revision: i64,
}

#[derive(Serialize)]
pub struct SavedDraft {
    #[serde(flatten)]
    summary: DraftSummary,
    data: DraftData,
}

fn summary(row: &Row<'_>) -> rusqlite::Result<DraftSummary> {
    Ok(DraftSummary {
        id: row.get(0)?,
        kind: row.get(1)?,
        party_name: row.get(2)?,
        date: row.get(3)?,
        reference: row.get(4)?,
        updated_at: row.get(5)?,
        revision: row.get(6)?,
    })
}

const MISSING: Error = Error::Invalid(
    "This draft was changed, discarded, or posted. Reopen Drafts to see the latest version.",
);

fn draft_decimal(value: i64, scale: u32) -> String {
    let factor = 10_i64.pow(scale);
    format!("{}.{:0width$}", value / factor, value % factor, width = scale as usize)
}

impl Store {
    pub fn repeat_purchase_draft(&mut self, bill_id: Uuid) -> Result<SavedDraft> {
        let owner = self.owner()?;
        let (source, supplier_name): (String, String) = self.db.query_row(
            "SELECT b.request_json,s.name FROM purchase_bills b
             JOIN suppliers s ON s.company_id=b.company_id AND s.id=b.supplier_id AND s.deleted_at IS NULL
             WHERE b.company_id=?1 AND b.id=?2 AND b.deleted_at IS NULL
               AND NOT EXISTS(SELECT 1 FROM purchase_bill_cancellations c WHERE c.company_id=b.company_id AND c.bill_id=b.id)",
            params![owner.company_id, bill_id.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional()?.ok_or(Error::Invalid("Choose an active purchase bill from this company."))?;
        let bill: PurchaseInput = serde_json::from_str(&source)
            .map_err(|_| Error::Invalid("The original purchase details could not be read."))?;
        let lines = bill.lines.iter().map(|line| DraftLine {
            key: Uuid::new_v4().to_string(),
            product_id: line.product_id.to_string(),
            search: String::new(),
            quantity: draft_decimal(line.quantity_milli, 3),
            price: draft_decimal(line.unit_price_paise, 2),
            rate: draft_decimal(line.gst_bps, 2),
            discount: draft_decimal(line.discount_paise, 2),
            treatment: "taxable".into(),
            itc_status: match line.itc_status {
                ItcStatus::Eligible => "eligible",
                ItcStatus::Ineligible => "ineligible",
                ItcStatus::Blocked => "blocked",
            }.into(),
            supplier_batch_number: None,
            expiry_date: None,
        }).collect();
        let id = Uuid::new_v4();
        self.save_transaction_draft(DraftKind::Purchase, id, None, &supplier_name, DraftData {
            party_id: bill.supplier_id.to_string(),
            supplier_name: supplier_name.clone(),
            sale_type: "b2c".into(),
            payment_mode: "credit".into(),
            customer_state: bill.place_of_supply.clone(),
            pos: bill.place_of_supply,
            rcm: bill.reverse_charge,
            location_id: bill.location_id.map(|location| location.to_string()).unwrap_or_default(),
            branch_id: bill.branch_id,
            lines,
            cash_request_id: Uuid::new_v4(),
            bank_request_id: Uuid::new_v4(),
            ..DraftData::default()
        })?;
        self.transaction_draft(id)
    }

    pub fn transaction_drafts(&self, kind: DraftKind) -> Result<Vec<DraftSummary>> {
        let owner = self.owner()?;
        let mut query = self.db.prepare(
            "SELECT id,kind,party_name,document_date,reference,updated_at,revision
             FROM transaction_drafts WHERE company_id=?1 AND kind=?2
             ORDER BY updated_at DESC,id",
        )?;
        let rows = query.query_map(params![owner.company_id, kind.code()], summary)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn transaction_draft(&self, id: Uuid) -> Result<SavedDraft> {
        let owner = self.owner()?;
        let (summary, json) = self
            .db
            .query_row(
                "SELECT id,kind,party_name,document_date,reference,updated_at,revision,form_json
             FROM transaction_drafts WHERE company_id=?1 AND id=?2",
                params![owner.company_id, id.to_string()],
                |row| Ok((summary(row)?, row.get::<_, String>(7)?)),
            )
            .optional()?
            .ok_or(MISSING)?;
        let data = serde_json::from_str(&json)
            .map_err(|_| Error::Invalid("The saved draft could not be read."))?;
        Ok(SavedDraft { summary, data })
    }

    pub fn save_transaction_draft(
        &mut self,
        kind: DraftKind,
        id: Uuid,
        revision: Option<i64>,
        party_name: &str,
        data: DraftData,
    ) -> Result<i64> {
        let owner = self.owner()?;
        let body = serde_json::to_string(&data).expect("draft serializes");
        if data.lines.is_empty()
            || data.lines.len() > 500
            || body.len() > 512_000
            || party_name.len() > 1000
            || data.date.len() > 16
            || data.reference.len() > 1024
        {
            return Err(Error::Invalid("This draft is too large to save."));
        }
        if !data.date.is_empty() && NaiveDate::parse_from_str(&data.date, "%Y-%m-%d").is_err() {
            return Err(Error::Invalid(
                "Enter a valid bill date or leave it blank in this draft.",
            ));
        }
        let stamp = now();
        let kind = kind.code();
        let id = id.to_string();
        let reference = data
            .sales_order_reference
            .as_deref()
            .or(data.quotation_reference.as_deref())
            .or(data.replacement_reference.as_deref())
            .unwrap_or(&data.reference);
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version = match revision {
            Some(expected) => {
                let changed = tx.execute(
                    "UPDATE transaction_drafts SET party_name=?1,document_date=?2,reference=?3,updated_at=?4,form_json=?5,revision=revision+1
                     WHERE company_id=?6 AND id=?7 AND kind=?8 AND revision=?9",
                    params![party_name,data.date,reference,stamp,body,owner.company_id,id,kind,expected],
                )?;
                if changed == 0 {
                    return Err(MISSING);
                }
                expected + 1
            }
            None => {
                let changed = tx.execute(
                    "INSERT INTO transaction_drafts (company_id,id,kind,party_name,document_date,reference,updated_at,form_json)
                     SELECT ?1,?2,?3,?4,?5,?6,?7,?8
                     WHERE NOT EXISTS (SELECT 1 FROM sales_invoices WHERE company_id=?1 AND id=?2)
                       AND NOT EXISTS (SELECT 1 FROM purchase_bills WHERE company_id=?1 AND id=?2)
                     ON CONFLICT(company_id,id) DO NOTHING",
                    params![owner.company_id,id,kind,party_name,data.date,reference,stamp,body],
                )?;
                if changed == 0 {
                    return Err(MISSING);
                }
                1
            }
        };
        tx.commit()?;
        Ok(version)
    }

    pub fn discard_transaction_draft(
        &mut self,
        kind: DraftKind,
        id: Uuid,
        revision: i64,
    ) -> Result<()> {
        let owner = self.owner()?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        consume_draft(&tx, &owner.company_id, &id.to_string(), kind, revision)?;
        tx.commit()?;
        Ok(())
    }
}

pub(super) fn consume_draft(
    tx: &Transaction<'_>,
    company: &str,
    id: &str,
    kind: DraftKind,
    revision: i64,
) -> Result<()> {
    let count = tx.execute(
        "DELETE FROM transaction_drafts WHERE company_id=?1 AND id=?2 AND kind=?3 AND revision=?4",
        params![company, id, kind.code(), revision],
    )?;
    if count != 1 {
        return Err(MISSING);
    }
    Ok(())
}

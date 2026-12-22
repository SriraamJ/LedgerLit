use sha2::{Digest, Sha256};

use super::{
    cancellation::CancelInvoiceInput, purchase_cancellation::CancelPurchaseInput,
    purchases::PurchaseInput, *,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CorrectionInput {
    original_id: Uuid,
    review_token: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct CorrectionSide {
    id: String,
    reference: String,
    date: String,
    party: Value,
    place_of_supply: Value,
    due_date: Value,
    net_paise: i64,
    gst_paise: i64,
    total_paise: i64,
    balance_paise: i64,
    lines: Vec<Value>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Review {
    original: CorrectionSide,
    replacement: CorrectionSide,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionResult {
    #[serde(flatten)]
    review: Review,
    review_token: String,
    posted: bool,
}

#[derive(Clone, Copy)]
enum Document {
    Sale,
    Purchase,
}

impl Document {
    fn kind(self) -> &'static str {
        match self {
            Self::Sale => "sale",
            Self::Purchase => "purchase",
        }
    }

    fn summary(self, p: &Posting<'_>, id: Uuid) -> Result<(CorrectionSide, bool)> {
        let query = match self {
            Self::Sale => "SELECT s.invoice_number,s.invoice_date,s.net_paise,s.tax_paise,s.total_paise,s.snapshot_json,s.due_date,
                EXISTS(SELECT 1 FROM sales_invoice_cancellations c WHERE c.company_id=s.company_id AND c.invoice_id=s.id)
                FROM sales_invoices s WHERE s.company_id=?1 AND s.id=?2 AND s.deleted_at IS NULL",
            Self::Purchase => "SELECT json_extract(s.snapshot_json,'$.supplierReference'),s.bill_date,s.net_paise,s.gst_paise,s.payable_paise,s.snapshot_json,s.due_date,
                EXISTS(SELECT 1 FROM purchase_bill_cancellations c WHERE c.company_id=s.company_id AND c.bill_id=s.id)
                FROM purchase_bills s WHERE s.company_id=?1 AND s.id=?2 AND s.deleted_at IS NULL",
        };
        let result =
            p.tx.query_row(query, params![p.company(), id.to_string()], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get(7)?,
                ))
            })
            .optional()?
            .ok_or(Error::Invalid("Select a document from this company."))?;
        let (reference, date, net_paise, gst_paise, total_paise, snapshot, due_date, cancelled) =
            result;
        let snapshot: Value = serde_json::from_str(&snapshot)
            .map_err(|_| Error::Invalid("The saved document could not be read."))?;
        let lines = snapshot["lines"]
            .as_array()
            .ok_or(Error::Invalid(
                "The saved document lines could not be read.",
            ))?
            .iter()
            .map(|line| {
                let mut value = line.clone();
                if let Some(fields) = value.as_object_mut() {
                    fields.remove("id");
                }
                value
            })
            .collect();
        let party = match self {
            Self::Sale => &snapshot["customer"],
            Self::Purchase => &snapshot["supplier"],
        };
        let balance_paise = total_paise
            - snapshot["payment"]["cashPaise"].as_i64().unwrap_or(0)
            - snapshot["payment"]["bankPaise"].as_i64().unwrap_or(0);
        Ok((
            CorrectionSide {
                id: id.to_string(),
                reference,
                date,
                party: party.clone(),
                place_of_supply: snapshot["placeOfSupply"].clone(),
                due_date: json!(due_date),
                net_paise,
                gst_paise,
                total_paise,
                balance_paise,
                lines,
            },
            cancelled,
        ))
    }
}

fn token(request: &Value, review: &Review) -> String {
    let bytes = serde_json::to_vec(&(request, review)).expect("correction review serializes");
    format!("{:x}", Sha256::digest(bytes))
}

impl Store {
    pub fn correct_sale(
        &mut self,
        input: SaleInput,
        payment: Option<SalePayment>,
        draft_revision: Option<i64>,
        correction: CorrectionInput,
    ) -> Result<CorrectionResult> {
        let request = json!((&input, &payment, draft_revision));
        self.correct_document(
            Document::Sale,
            input.request_id,
            correction,
            request,
            |p, original| {
                Self::cancel_sale_in(
                    p,
                    CancelInvoiceInput {
                        invoice_id: original,
                        date: input.invoice_date,
                        reason: "Replaced by a posted correction".into(),
                    },
                )?;
                Self::post_sale_in(p, input, payment, draft_revision, None, None)?;
                Ok(())
            },
        )
    }

    pub fn correct_purchase(
        &mut self,
        input: PurchaseInput,
        draft_revision: Option<i64>,
        correction: CorrectionInput,
    ) -> Result<CorrectionResult> {
        let request = json!((&input, draft_revision));
        self.correct_document(
            Document::Purchase,
            input.request_id,
            correction,
            request,
            |p, original| {
                Self::cancel_purchase_in(
                    p,
                    CancelPurchaseInput {
                        bill_id: original,
                        date: input.bill_date,
                        reason: Some("Replaced by a posted correction".into()),
                    },
                )?;
                Self::post_purchase_in(p, input, draft_revision)?;
                Ok(())
            },
        )
    }

    fn correct_document(
        &mut self,
        document: Document,
        replacement_id: Uuid,
        input: CorrectionInput,
        request: Value,
        replace: impl FnOnce(&Posting<'_>, Uuid) -> Result<()>,
    ) -> Result<CorrectionResult> {
        let p = self.begin_posting()?;
        let kind = document.kind();
        let original_id = input.original_id.to_string();
        let replacement = replacement_id.to_string();
        if input.original_id == replacement_id {
            return Err(Error::Invalid("A correction needs a new document ID."));
        }
        let previous =
            p.tx.query_row(
                "SELECT original_id,review_json,review_token FROM document_corrections
             WHERE company_id=?1 AND kind=?2 AND replacement_id=?3",
                params![p.company(), kind, replacement],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()?;
        if let Some((saved_original, json, review_token)) = previous {
            let review = serde_json::from_str(&json)
                .map_err(|_| Error::Invalid("The saved correction could not be read."))?;
            if saved_original != original_id || token(&request, &review) != review_token {
                return Err(Error::Invalid(
                    "This request ID was already used for a different correction.",
                ));
            }
            return Ok(CorrectionResult {
                review,
                review_token,
                posted: true,
            });
        }
        let (mut original, cancelled) = document.summary(&p, input.original_id)?;
        if cancelled {
            return Err(Error::Invalid(
                "This document is already cancelled or corrected.",
            ));
        }
        let replacement_exists = p.tx.query_row(
            match document {
                Document::Sale => {
                    "SELECT EXISTS(SELECT 1 FROM sales_invoices WHERE company_id=?1 AND id=?2)"
                }
                Document::Purchase => {
                    "SELECT EXISTS(SELECT 1 FROM purchase_bills WHERE company_id=?1 AND id=?2)"
                }
            },
            params![p.company(), replacement],
            |row| row.get::<_, bool>(0),
        )?;
        if replacement_exists {
            return Err(Error::Invalid(
                "This correction ID was already used for a posted document.",
            ));
        }
        // Successful cancellation means there are no active allocations or credits.
        original.balance_paise = original.total_paise;
        replace(&p, input.original_id)?;
        let review = Review {
            original,
            replacement: document.summary(&p, replacement_id)?.0,
        };
        let review_token = token(&request, &review);
        let posted = input.review_token.is_some();
        if let Some(confirmed) = input.review_token {
            if confirmed != review_token {
                return Err(Error::Invalid(
                    "The correction changed since review. Review it again before posting.",
                ));
            }
            let review_json = serde_json::to_string(&review).expect("correction review serializes");
            p.tx.execute(
                "INSERT INTO document_corrections(company_id,kind,original_id,replacement_id,review_json,review_token)
                 VALUES(?1,?2,?3,?4,?5,?6)",
                params![p.company(),kind,original_id,replacement,review_json,review_token],
            )?;
            p.audit("document_correction", &replacement, json!({
                "kind":kind,"originalId":original_id,"originalReference":review.original.reference,
                "replacementId":replacement,"replacementReference":review.replacement.reference,
            }))?;
            p.tx.commit()?;
        } else {
            p.tx.rollback()?;
        }
        Ok(CorrectionResult {
            review,
            review_token,
            posted,
        })
    }
}

pub(super) fn document_links(
    db: &Connection,
    company: &str,
    kind: &str,
    id: Uuid,
    snapshot: &mut Value,
) -> Result<()> {
    for (field, query) in [
        (
            "replaces",
            "SELECT json_extract(review_json,'$.original') FROM document_corrections
                      WHERE company_id=?1 AND kind=?2 AND replacement_id=?3",
        ),
        (
            "replacedBy",
            "SELECT json_extract(review_json,'$.replacement') FROM document_corrections
                        WHERE company_id=?1 AND kind=?2 AND original_id=?3",
        ),
    ] {
        if let Some(json) = db
            .query_row(query, params![company, kind, id.to_string()], |row| {
                row.get::<_, String>(0)
            })
            .optional()?
        {
            snapshot[field] = serde_json::from_str(&json)
                .map_err(|_| Error::Invalid("The saved correction link could not be read."))?;
        }
    }
    Ok(())
}

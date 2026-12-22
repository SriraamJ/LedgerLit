use std::collections::HashSet;

use super::*;

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum CreditTaxTreatment {
    Commercial,
    Gst {
        eligibility_reference: String,
        annual_return_filed_on: Option<NaiveDate>,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum CreditAdjustment {
    GoodsReturn { quantity_milli: i64 },
    PriceCorrection { net_paise: i64 },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreditLineInput {
    pub line_position: u32,
    pub adjustment: CreditAdjustment,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreditNoteInput {
    pub request_id: Uuid,
    pub invoice_id: Uuid,
    pub series_id: Uuid,
    pub note_date: NaiveDate,
    pub reason: String,
    pub tax_treatment: CreditTaxTreatment,
    pub lines: Vec<CreditLineInput>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostedCreditNote {
    pub id: Uuid,
    pub invoice_id: Uuid,
    pub note_number: String,
    pub note_date: NaiveDate,
    pub net_paise: i64,
    pub tax_paise: i64,
    pub total_paise: i64,
    pub receivable_credit_paise: i64,
    pub refund_payable_paise: i64,
    pub stock_restored_paise: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OriginalLine {
    product_name: String,
    net_paise: i64,
    cost_paise: i64,
    tax: Tax,
    #[serde(default)]
    treatment: SupplyTreatment,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreditLine {
    sale_line_id: String,
    product_id: String,
    product_name: String,
    line_position: u32,
    returned_milli: i64,
    net_paise: i64,
    stock_restored_paise: i64,
    tax: Tax,
}

fn gst_adjustment(
    treatment: &CreditTaxTreatment,
    invoice_date: NaiveDate,
    note_date: NaiveDate,
    invoice: &Value,
) -> Result<bool> {
    let CreditTaxTreatment::Gst {
        eligibility_reference,
        annual_return_filed_on,
    } = treatment
    else {
        return Ok(false);
    };
    required(
        eligibility_reference,
        200,
        "Enter the review reference for this GST adjustment.",
    )?;
    if invoice["documentType"] != "tax_invoice"
        && invoice["documentType"] != "invoice_cum_bill_of_supply"
    {
        return Err(Error::Invalid(
            "Only a tax invoice can have a GST-adjusting credit note.",
        ));
    }
    let year_after_supply = invoice_date.year() + i32::from(invoice_date.month() >= 4);
    let changed_on = NaiveDate::from_ymd_opt(2022, 10, 1).expect("valid statutory date");
    let month = if note_date >= changed_on { 11 } else { 9 };
    let outer_date = NaiveDate::from_ymd_opt(year_after_supply, month, 30)
        .expect("invoice year is within the supported range");
    if note_date > outer_date || annual_return_filed_on.is_some_and(|date| note_date > date) {
        return Err(Error::Invalid(
            "This note is beyond the date limit for a GST adjustment.",
        ));
    }
    Ok(true)
}

fn apportioned_tax(original: &OriginalLine, prior_gst_net: i64, new_net: i64) -> Result<Tax> {
    if original.net_paise == 0 {
        return Ok(Tax::default());
    }
    let component = |tax| -> Result<i64> {
        Ok(scaled(prior_gst_net + new_net, tax, original.net_paise)?
            - scaled(prior_gst_net, tax, original.net_paise)?)
    };
    Ok(Tax {
        cgst_paise: component(original.tax.cgst_paise)?,
        sgst_paise: component(original.tax.sgst_paise)?,
        utgst_paise: component(original.tax.utgst_paise)?,
        igst_paise: component(original.tax.igst_paise)?,
    })
}

#[cfg(test)]
#[test]
fn gst_adjustments_check_historical_and_current_cutoffs() {
    let date = |value: &str| value.parse::<NaiveDate>().unwrap();
    let invoice = json!({"documentType": "tax_invoice"});
    let mut treatment = CreditTaxTreatment::Gst {
        eligibility_reference: "Reviewed".into(),
        annual_return_filed_on: None,
    };
    assert!(gst_adjustment(&treatment, date("2017-07-01"), date("2018-09-30"), &invoice).unwrap());
    assert!(gst_adjustment(&treatment, date("2017-07-01"), date("2018-10-01"), &invoice).is_err());
    assert!(gst_adjustment(&treatment, date("2024-07-01"), date("2025-11-30"), &invoice).unwrap());
    assert!(gst_adjustment(&treatment, date("2024-07-01"), date("2025-12-01"), &invoice).is_err());
    if let CreditTaxTreatment::Gst {
        annual_return_filed_on,
        ..
    } = &mut treatment
    {
        *annual_return_filed_on = Some(date("2025-10-15"));
    }
    assert!(gst_adjustment(&treatment, date("2024-07-01"), date("2025-10-16"), &invoice).is_err());
    assert!(!gst_adjustment(
        &CreditTaxTreatment::Commercial,
        date("2024-07-01"),
        date("2025-12-01"),
        &invoice
    )
    .unwrap());
}

impl Store {
    pub fn create_credit_note_series(&mut self, date: NaiveDate, prefix: &str) -> Result<Uuid> {
        self.create_document_series(date, prefix, "credit_note")
    }

    pub fn post_sales_credit_note(&mut self, input: CreditNoteInput) -> Result<PostedCreditNote> {
        self.write_credit_note(input, None, false)
    }

    pub fn preview_sales_credit_note(
        &mut self,
        input: CreditNoteInput,
    ) -> Result<PostedCreditNote> {
        self.write_credit_note(input, None, true)
    }

    pub fn post_reviewed_credit_note(
        &mut self,
        input: CreditNoteInput,
        reviewed: PostedCreditNote,
    ) -> Result<PostedCreditNote> {
        self.write_credit_note(input, Some(reviewed), false)
    }

    fn write_credit_note(
        &mut self,
        input: CreditNoteInput,
        reviewed: Option<PostedCreditNote>,
        preview: bool,
    ) -> Result<PostedCreditNote> {
        let p = self.begin_posting()?;
        if input.lines.is_empty() || input.lines.len() > 500 {
            return Err(Error::Invalid("Enter between 1 and 500 credit note lines."));
        }
        let reason = required(&input.reason, 1_000, "Enter a reason for the credit note.")?;
        let id = input.request_id.to_string();
        let request = serde_json::to_string(&input).expect("credit note input serializes");
        if let Some((previous, snapshot)) = p.tx.query_row(
            "SELECT request_json,snapshot_json FROM sales_credit_notes WHERE company_id=?1 AND id=?2",
            params![p.company(), id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        ).optional()? {
            if previous != request {
                return Err(Error::Invalid("This request ID was already used for a different credit note."));
            }
            return serde_json::from_str(&snapshot)
                .map_err(|_| Error::Invalid("The saved credit note could not be read."));
        }

        let note_date = input.note_date.to_string();
        let year = open_year(&p.tx, p.company(), input.note_date)?;
        let series = input.series_id.to_string();
        let note_number = p.next_document_number(&year, &series, "credit_note")?;
        let invoice_id = input.invoice_id.to_string();
        let (invoice_date, invoice_number, customer, invoice_total, invoice_snapshot): (String, String, String, i64, String) =
            p.tx.query_row(
                "SELECT invoice_date,invoice_number,customer_id,total_paise,snapshot_json FROM sales_invoices
                 WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL
                   AND NOT EXISTS(SELECT 1 FROM sales_invoice_cancellations c
                     WHERE c.company_id=?1 AND c.invoice_id=?2)",
                params![p.company(), invoice_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            ).optional()?.ok_or(Error::Invalid("Select a sales invoice from this company."))?;
        let invoice_day = invoice_date
            .parse::<NaiveDate>()
            .map_err(|_| Error::Invalid("The original invoice date is invalid."))?;
        if input.note_date < invoice_day {
            return Err(Error::Invalid(
                "The credit note cannot predate the original invoice.",
            ));
        }
        let original: Value = serde_json::from_str(&invoice_snapshot)
            .map_err(|_| Error::Invalid("The original invoice could not be read."))?;
        let adjust_gst = gst_adjustment(
            &input.tax_treatment,
            invoice_day,
            input.note_date,
            &original,
        )?;
        let (previous, has_later_note): (i64, bool) = p.tx.query_row(
            "SELECT coalesce(sum(total_paise),0),coalesce(max(note_date>?3),0) FROM sales_credit_notes
             WHERE company_id=?1 AND invoice_id=?2 AND deleted_at IS NULL",
            params![p.company(), invoice_id, note_date], |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        if has_later_note {
            return Err(Error::Invalid(
                "This credit note predates an existing credit note for the invoice.",
            ));
        }
        let source = Source {
            location: original["locationId"].as_str(),
            kind: "sales_credit_note",
            id: &id,
            date: &note_date,
        };
        let mut seen = HashSet::new();
        let mut lines = Vec::with_capacity(input.lines.len());
        let (mut net, mut cost) = (0, 0);
        let mut tax = Tax::default();
        for item in &input.lines {
            if !seen.insert(item.line_position) {
                return Err(Error::Invalid(
                    "Enter an original invoice line only once per credit note.",
                ));
            }
            let line = p.credit_line(&source, &invoice_id, item, adjust_gst)?;
            net = add(net, line.net_paise)?;
            tax.add(&line.tax)?;
            cost = add(cost, line.stock_restored_paise)?;
            lines.push(line);
        }
        let tax_total = tax
            .amounts()
            .into_iter()
            .try_fold(0, |sum, (_, value)| add(sum, value))?;
        let total = add(net, tax_total)?;
        let (paid, paid_later): (i64, bool) = p.tx.query_row(
            "SELECT coalesce(sum(amount),0),coalesce(max(day>?3),0) FROM (
                SELECT a.amount_paise AS amount,coalesce(r.reversal_date,p.payment_date) AS day
                FROM payment_allocations a JOIN payments p ON p.company_id=a.company_id AND p.id=a.payment_id
                LEFT JOIN payment_reversals r ON r.company_id=p.company_id AND r.payment_id=p.id
                WHERE a.company_id=?1 AND a.sales_invoice_id=?2 AND a.deleted_at IS NULL AND p.deleted_at IS NULL
                  AND (r.reversal_date IS NULL OR r.reversal_date>?3)
                UNION ALL
                SELECT amount_paise,application_date FROM customer_advance_applications
                WHERE company_id=?1 AND invoice_id=?2
             )",
            params![p.company(), invoice_id, note_date], |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let receivable_credit = total.min((invoice_total - previous - paid).max(0));
        let refund = total - receivable_credit;
        if refund > 0 && paid_later {
            return Err(Error::Invalid("This credit would change the balance before a later receipt. Use its actual posting date."));
        }
        let result = PostedCreditNote {
            id: input.request_id,
            invoice_id: input.invoice_id,
            note_number,
            note_date: input.note_date,
            net_paise: net,
            tax_paise: tax_total,
            total_paise: total,
            stock_restored_paise: cost,
            receivable_credit_paise: receivable_credit,
            refund_payable_paise: refund,
        };
        if reviewed
            .as_ref()
            .is_some_and(|expected| expected != &result)
        {
            return Err(Error::Invalid(
                "The credit note changed since review. Review it again before posting.",
            ));
        }
        let mut snapshot = json!(result);
        snapshot["invoiceNumber"] = json!(invoice_number);
        snapshot["invoiceDate"] = json!(invoice_day);
        snapshot["customer"] = original["customer"].clone();
        snapshot["supplierGstin"] = original["supplierGstin"].clone();
        snapshot["supplierName"] = original["supplierName"].clone();
        snapshot["supplierAddress"] = original["supplierAddress"].clone();
        snapshot["placeOfSupply"] = original["placeOfSupply"].clone();
        snapshot["locationId"] = original["locationId"].clone();
        snapshot["reason"] = json!(reason);
        snapshot["taxTreatment"] = json!(input.tax_treatment);
        snapshot["tax"] = json!(tax);
        snapshot["lines"] = json!(lines);
        p.tx.execute(
            "INSERT INTO sales_credit_notes (id,company_id,invoice_id,year_id,series_id,note_number,note_date,
             gst_adjustment,net_paise,tax_paise,total_paise,receivable_credit_paise,request_json,snapshot_json,
             created_at,updated_at,device_id)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?15,?16)",
            params![id, p.company(), invoice_id, year, series, result.note_number, note_date, adjust_gst,
                    net, tax_total, total, receivable_credit, request, snapshot.to_string(), p.stamp, p.device],
        )?;
        for line in &lines {
            p.tx.execute(
                "INSERT INTO sales_credit_note_lines (id,company_id,note_id,sale_line_id,returned_milli,
                 net_paise,snapshot_json,created_at,updated_at,device_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?8,?9)",
                params![Uuid::new_v4().to_string(), p.company(), id, line.sale_line_id, line.returned_milli,
                        line.net_paise, json!(line).to_string(), p.stamp, p.device],
            )?;
        }
        let mut journal = vec![
            ("sales", None, net, 0),
            (
                "trade_receivables",
                Some(JournalParty::Customer(&customer)),
                0,
                receivable_credit,
            ),
            (
                "customer_refunds_payable",
                Some(JournalParty::Customer(&customer)),
                0,
                refund,
            ),
            ("inventory", None, cost, 0),
            ("cost_of_goods_sold", None, 0, cost),
        ];
        journal.extend(
            tax.amounts()
                .into_iter()
                .map(|(account, value)| (account, None, value, 0)),
        );
        p.journal(&source, &journal)?;
        p.advance_series(&series)?;
        p.audit("sales_credit_note", &id, snapshot)?;
        if preview {
            p.tx.rollback()?;
        } else {
            p.tx.commit()?;
        }
        Ok(result)
    }

    pub fn sales_credit_note(&self, id: Uuid) -> Result<Value> {
        let user = self.active_account()?;
        let snapshot: String = self.db.query_row(
            "SELECT json_set(n.snapshot_json,'$.refundRemainingPaise',n.total_paise-n.receivable_credit_paise-
                 (SELECT coalesce(sum(r.amount_paise),0) FROM customer_refunds r
                  WHERE r.company_id=n.company_id AND r.credit_note_id=n.id))
             FROM sales_credit_notes n WHERE n.company_id=?1 AND n.id=?2 AND n.deleted_at IS NULL",
            params![user.company_id, id.to_string()], |row| row.get(0),
        ).optional()?.ok_or(Error::Invalid("The sales credit note was not found in this company."))?;
        serde_json::from_str(&snapshot)
            .map_err(|_| Error::Invalid("The saved credit note could not be read."))
    }
}

impl Posting<'_> {
    fn credit_line(
        &self,
        source: &Source<'_>,
        invoice: &str,
        input: &CreditLineInput,
        adjust_gst: bool,
    ) -> Result<CreditLine> {
        let (line, product, quantity, snapshot): (String, String, i64, String) = self
            .tx
            .query_row(
                "SELECT id,product_id,quantity_milli,snapshot_json FROM sales_lines
             WHERE company_id=?1 AND invoice_id=?2 AND position=?3 AND deleted_at IS NULL",
                params![self.company(), invoice, input.line_position],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?
            .ok_or(Error::Invalid("An original invoice line was not found."))?;
        let original: OriginalLine = serde_json::from_str(&snapshot)
            .map_err(|_| Error::Invalid("An original invoice line could not be read."))?;
        if adjust_gst && !original.treatment.is_taxable() {
            return Err(Error::Invalid(
                "Use a commercial credit note for nil-rated, exempt or non-GST lines.",
            ));
        }
        let (returned, credited, gst_credited): (i64, i64, i64) = self.tx.query_row(
            "SELECT coalesce(sum(l.returned_milli),0),coalesce(sum(l.net_paise),0),
             coalesce(sum(CASE WHEN n.gst_adjustment=1 THEN l.net_paise END),0)
             FROM sales_credit_note_lines l JOIN sales_credit_notes n ON n.company_id=l.company_id AND n.id=l.note_id
             WHERE l.company_id=?1 AND l.sale_line_id=?2 AND l.deleted_at IS NULL AND n.deleted_at IS NULL",
            params![self.company(), line], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        let remaining_net = original.net_paise - credited;
        let (returned_milli, net, cost) = match input.adjustment {
            CreditAdjustment::PriceCorrection { net_paise } => {
                if net_paise <= 0 || net_paise > remaining_net {
                    return Err(Error::Invalid(
                        "The price credit must be positive and within the remaining line value.",
                    ));
                }
                (0, net_paise, 0)
            }
            CreditAdjustment::GoodsReturn { quantity_milli } => {
                let remaining_quantity = quantity - returned;
                if quantity_milli <= 0 || quantity_milli > remaining_quantity {
                    return Err(Error::Invalid(
                        "The return quantity exceeds the remaining quantity on the original line.",
                    ));
                }
                let net = scaled(quantity_milli, remaining_net, remaining_quantity)?;
                let cost = self.restore_issued_stock(
                    source,
                    invoice,
                    &line,
                    &product,
                    quantity,
                    original.cost_paise,
                    quantity_milli,
                )?;
                (quantity_milli, net, cost)
            }
        };
        let tax = if adjust_gst {
            apportioned_tax(&original, gst_credited, net)?
        } else {
            Tax::default()
        };
        Ok(CreditLine {
            sale_line_id: line,
            product_id: product,
            product_name: original.product_name,
            line_position: input.line_position,
            returned_milli,
            net_paise: net,
            stock_restored_paise: cost,
            tax,
        })
    }
}

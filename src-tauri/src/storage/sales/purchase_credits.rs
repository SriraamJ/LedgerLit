use std::collections::BTreeMap;

use super::payments::PaymentMode;
use super::*;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PurchaseCreditInput {
    request_id: Uuid,
    bill_id: Uuid,
    reference: String,
    note_date: NaiveDate,
    reason: String,
    lines: Vec<ReturnInput>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReturnInput {
    position: u32,
    quantity_milli: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SupplierSettlementInput {
    request_id: Uuid,
    credit_note_id: Uuid,
    date: NaiveDate,
    amount_paise: i64,
    mode: Option<PaymentMode>,
    target_bill_id: Option<Uuid>,
    reference: Option<String>,
    reason: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OriginalLine {
    net_paise: i64,
    tax: Tax,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PurchaseCredit {
    id: Uuid,
    reference: String,
    note_date: NaiveDate,
    net_paise: i64,
    tax: Tax,
    total_paise: i64,
    stock_cost_paise: i64,
    #[serde(default)]
    receivable_paise: i64,
    #[serde(default)]
    remaining_paise: i64,
}

impl Store {
    pub fn settle_supplier_credit(&mut self, input: SupplierSettlementInput) -> Result<()> {
        let p = self.begin_posting()?;
        let id = input.request_id.to_string();
        let note = input.credit_note_id.to_string();
        let date = input.date.to_string();
        let target = input.target_bill_id.map(|bill| bill.to_string());
        let mode = input.mode.map(PaymentMode::account);
        let reference = input
            .reference
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let reason = required(
            &input.reason,
            1000,
            "Enter a reason for settling the supplier credit.",
        )?;
        amount(i128::from(input.amount_paise))?;
        if input.amount_paise == 0 || target.is_some() == mode.is_some() {
            return Err(Error::Invalid(
                "Enter a positive amount and choose a cash or bank refund or a purchase bill.",
            ));
        }
        if reference.is_some_and(|value| value.len() > 120 || value.chars().any(char::is_control)) {
            return Err(Error::Invalid(
                "Enter a settlement reference of up to 120 bytes.",
            ));
        }
        let existing: Option<bool> =
            p.tx.query_row(
                "SELECT credit_note_id=?3 AND settled_on=?4 AND target_bill_id IS ?5 AND mode IS ?6
                 AND amount_paise=?7 AND reference IS ?8 AND reason=?9
             FROM supplier_credit_settlements WHERE company_id=?1 AND id=?2",
                params![
                    p.company(),
                    id,
                    note,
                    date,
                    target,
                    mode,
                    input.amount_paise,
                    reference,
                    reason
                ],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(matches) = existing {
            return if matches {
                Ok(())
            } else {
                Err(Error::Invalid(
                    "This request ID was already used for a different settlement.",
                ))
            };
        }
        open_year(&p.tx, p.company(), input.date)?;
        let (supplier, number, note_date, remaining): (String,String,String,i64) = p.tx.query_row(
            "SELECT n.supplier_id,n.reference,n.note_date,n.receivable_paise-coalesce((SELECT sum(s.amount_paise)
               FROM supplier_credit_settlements s WHERE s.company_id=n.company_id AND s.credit_note_id=n.id),0)
             FROM purchase_credit_notes n WHERE n.company_id=?1 AND n.id=?2",
            params![p.company(),note], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)),
        ).optional()?.ok_or(Error::Invalid("Select a supplier credit note from this company."))?;
        if date < note_date || input.amount_paise > remaining {
            return Err(Error::Invalid(
                "Check the settlement date and the amount still owed on this credit note.",
            ));
        }
        if let Some(bill) = target.as_deref() {
            if input.amount_paise > p.supplier_bill_balance(bill, &supplier, &date)? {
                return Err(Error::Invalid(
                    "The credit exceeds the amount owed on the selected bill.",
                ));
            }
        }
        p.tx.execute(
            "INSERT INTO supplier_credit_settlements(id,company_id,credit_note_id,settled_on,target_bill_id,mode,amount_paise,reference,reason)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![id,p.company(),note,date,target,mode,input.amount_paise,reference,reason],
        )?;
        let source = Source {
            location: None,
            kind: "supplier_credit_settlement",
            id: &id,
            date: &date,
        };
        let party = Some(JournalParty::Supplier(&supplier));
        let debit = match mode {
            Some(account) => (account, None, input.amount_paise, 0),
            None => ("trade_payables", party, input.amount_paise, 0),
        };
        p.journal(
            &source,
            &[
                debit,
                ("supplier_credits_receivable", party, 0, input.amount_paise),
            ],
        )?;
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "create",
                entity_type: if mode.is_some() {
                    "supplier_refund"
                } else {
                    "supplier_credit_application"
                },
                entity_id: &id,
                reason: Some(reason),
                old: Some(json!({"remainingPaise":remaining})),
                new: Some(
                    json!({"creditNoteId":note,"creditNoteNumber":number,"supplierId":supplier,"date":date,"mode":mode,
                "targetBillId":target,"amountPaise":input.amount_paise,"reference":reference,"remainingPaise":remaining-input.amount_paise}),
                ),
            },
        )?;
        p.tx.commit()?;
        Ok(())
    }

    pub fn purchase_credit_notes(&self, bill_id: Uuid) -> Result<Vec<PurchaseCredit>> {
        let company = self.active_account()?.company_id;
        let mut query = self.db.prepare(
            "SELECT n.snapshot_json,n.receivable_paise-coalesce((SELECT sum(s.amount_paise)
               FROM supplier_credit_settlements s WHERE s.company_id=n.company_id AND s.credit_note_id=n.id),0)
             FROM purchase_credit_notes n WHERE n.company_id=?1 AND n.bill_id=?2 ORDER BY n.note_date,n.rowid",
        )?;
        let rows = query.query_map(params![company, bill_id.to_string()], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        rows.map(|row| {
            let (raw, remaining) = row?;
            let mut credit: PurchaseCredit = serde_json::from_str(&raw)
                .map_err(|_| Error::Invalid("The saved credit note could not be read."))?;
            credit.remaining_paise = remaining;
            Ok(credit)
        })
        .collect()
    }

    pub fn record_purchase_credit(
        &mut self,
        input: PurchaseCreditInput,
        reviewed: Option<PurchaseCredit>,
    ) -> Result<PurchaseCredit> {
        let reference = required(
            &input.reference,
            120,
            "Enter the supplier credit note number.",
        )?;
        let reason = required(&input.reason, 1000, "Enter the reason for the return.")?;
        let p = self.begin_posting()?;
        let id = input.request_id.to_string();
        let bill_id = input.bill_id.to_string();
        let date = input.note_date.to_string();
        let request = json!(input).to_string();
        let existing: Option<(String, String)> = p.tx.query_row(
            "SELECT request_json,snapshot_json FROM purchase_credit_notes WHERE company_id=?1 AND id=?2",
            params![p.company(),id], |row| Ok((row.get(0)?,row.get(1)?)),
        ).optional()?;
        if let Some((saved_request, snapshot)) = existing {
            if request != saved_request {
                return Err(Error::Invalid(
                    "This return request was already posted with different details.",
                ));
            }
            return serde_json::from_str(&snapshot)
                .map_err(|_| Error::Invalid("The saved credit note could not be read."));
        }
        open_year(&p.tx, p.company(), input.note_date)?;
        let (supplier, bill_date, rcm, location): (String, String, bool, Option<String>) = p.tx.query_row(
            "SELECT supplier_id,bill_date,reverse_charge,json_extract(snapshot_json,'$.locationId')
             FROM purchase_bills b WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL AND NOT EXISTS(
               SELECT 1 FROM purchase_bill_cancellations c WHERE c.company_id=b.company_id AND c.bill_id=b.id)",
            params![p.company(),bill_id], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)),
        ).optional()?.ok_or(Error::Invalid("Select a purchase bill from this company."))?;
        if rcm {
            return Err(Error::Invalid(
                "Use a separate accounting review for a reverse-charge return.",
            ));
        }
        if date < bill_date {
            return Err(Error::Invalid(
                "The credit note cannot predate the purchase bill.",
            ));
        }
        let duplicate: bool = p.tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM purchase_credit_notes WHERE company_id=?1 AND supplier_id=?2 AND reference_key=?3)",
            params![p.company(),supplier,reference.to_ascii_uppercase()], |row| row.get(0),
        )?;
        if duplicate {
            return Err(Error::Invalid(
                "This supplier credit note number has already been recorded.",
            ));
        }
        if input.lines.is_empty() || input.lines.len() > 500 {
            return Err(Error::Invalid(
                "Select between one and 500 purchase lines to return.",
            ));
        }
        let mut quantities = BTreeMap::new();
        for line in &input.lines {
            amount(i128::from(line.quantity_milli))?;
            if line.quantity_milli == 0
                || quantities
                    .insert(line.position, line.quantity_milli)
                    .is_some()
            {
                return Err(Error::Invalid(
                    "Enter a positive return quantity once per purchase line.",
                ));
            }
        }
        let source = Source {
            location: location.as_deref(),
            kind: "purchase_credit_note",
            id: &id,
            date: &date,
        };
        let mut net = 0;
        let mut stock_cost = 0;
        let mut tax = Tax::default();
        let mut pending = Tax::default();
        let mut returned = Vec::new();
        for (position, quantity) in quantities {
            let (line_id, product, bought, status, snapshot): (String, String, i64, String, String) = p.tx.query_row(
                "SELECT id,product_id,quantity_milli,itc_status,snapshot_json FROM purchase_lines
                 WHERE company_id=?1 AND bill_id=?2 AND position=?3 AND deleted_at IS NULL",
                params![p.company(),bill_id,position], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?)),
            ).optional()?.ok_or(Error::Invalid("Select a line from the original bill."))?;
            let (previous, latest): (i64, Option<String>) = p.tx.query_row(
                "SELECT coalesce(sum(l.quantity_milli),0),max(n.note_date) FROM purchase_credit_lines l
                 JOIN purchase_credit_notes n ON n.company_id=l.company_id AND n.id=l.credit_note_id
                 WHERE l.company_id=?1 AND l.purchase_line_id=?2",
                params![p.company(),line_id], |row| Ok((row.get(0)?,row.get(1)?)),
            )?;
            if quantity > bought - previous || latest.is_some_and(|latest| latest > date) {
                return Err(Error::Invalid(
                    "Check the original quantity and the date of any earlier credit note.",
                ));
            }
            let original: OriginalLine = serde_json::from_str(&snapshot)
                .map_err(|_| Error::Invalid("The original purchase line could not be read."))?;
            let share = |value| -> Result<i64> {
                Ok(scaled(previous + quantity, value, bought)? - scaled(previous, value, bought)?)
            };
            net = add(net, share(original.net_paise)?)?;
            let [cgst, sgst, utgst, igst] = original.tax.components();
            let line_tax =
                Tax::from_components([share(cgst)?, share(sgst)?, share(utgst)?, share(igst)?]);
            tax.add(&line_tax)?;
            if status == "eligible" {
                pending.add(&line_tax)?;
            }
            stock_cost = add(
                stock_cost,
                p.return_purchase_stock(&source, &product, &line_id, quantity)?,
            )?;
            returned.push((line_id, quantity));
        }
        let total = add(net, tax.total()?)?;
        let applied = total.min(p.supplier_bill_balance(&bill_id, &supplier, &date)?);
        let receivable = total - applied;
        if pending.total()? > 0 {
            let available = itc::credits(&p.tx, p.company(), "9999-12-31", Some(&bill_id))?
                .into_iter()
                .next()
                .ok_or(Error::Invalid(
                    "The original ITC balance could not be read.",
                ))?;
            if pending
                .components()
                .iter()
                .zip(available.pending_review.components())
                .any(|(credit, pending)| *credit > pending)
            {
                return Err(Error::Invalid("This return affects reviewed or claimed ITC. Resolve the ITC adjustment before posting the return."));
            }
        }
        let result = PurchaseCredit {
            id: input.request_id,
            reference: reference.into(),
            note_date: input.note_date,
            net_paise: net,
            tax,
            total_paise: total,
            stock_cost_paise: stock_cost,
            receivable_paise: receivable,
            remaining_paise: receivable,
        };
        let Some(reviewed) = reviewed else {
            return Ok(result);
        };
        if reviewed != result {
            return Err(Error::Invalid(
                "The return amounts changed. Review them again before posting.",
            ));
        }
        let snapshot = json!(result);
        p.tx.execute(
            "INSERT INTO purchase_credit_notes (id,company_id,bill_id,supplier_id,reference,reference_key,
             note_date,reason,total_paise,credited_tax_json,pending_tax_json,request_json,snapshot_json,receivable_paise)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
            params![id,p.company(),bill_id,supplier,reference,reference.to_ascii_uppercase(),date,reason,
                total,json!(result.tax).to_string(),json!(pending).to_string(),request,snapshot.to_string(),receivable],
        )?;
        for (line_id, quantity) in returned {
            p.tx.execute(
                "INSERT INTO purchase_credit_lines (company_id,credit_note_id,purchase_line_id,quantity_milli)
                 VALUES (?1,?2,?3,?4)", params![p.company(),id,line_id,quantity],
            )?;
        }
        let variance = stock_cost - (total - pending.total()?);
        let mut journal = vec![
            ("inventory", None, 0, stock_cost),
            (
                "trade_payables",
                Some(JournalParty::Supplier(&supplier)),
                applied,
                0,
            ),
            (
                "supplier_credits_receivable",
                Some(JournalParty::Supplier(&supplier)),
                receivable,
                0,
            ),
            (
                "purchase_return_cost_difference",
                None,
                variance.max(0),
                (-variance).max(0),
            ),
        ];
        journal.extend(
            [
                "input_cgst_pending",
                "input_sgst_pending",
                "input_utgst_pending",
                "input_igst_pending",
            ]
            .into_iter()
            .zip(pending.components())
            .map(|(account, value)| (account, None, 0, value)),
        );
        p.journal(&source, &journal)?;
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "create",
                entity_type: "purchase_credit_note",
                entity_id: &id,
                old: None,
                new: Some(json!({"billId":input.bill_id,"credit":snapshot,"lines":input.lines})),
                reason: Some(reason),
            },
        )?;
        p.tx.commit()?;
        Ok(result)
    }
}

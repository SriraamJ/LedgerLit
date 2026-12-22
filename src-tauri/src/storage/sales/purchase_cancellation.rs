use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CancelPurchaseInput {
    pub(super) bill_id: Uuid,
    pub(super) date: NaiveDate,
    pub(super) reason: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PurchaseCancellation {
    date: NaiveDate,
    reason: String,
    cancelled_at: String,
    reversed_total_paise: i64,
    removed_stock_paise: i64,
}

impl Store {
    pub fn cancel_purchase_bill(
        &mut self,
        input: CancelPurchaseInput,
        preview: bool,
    ) -> Result<PurchaseCancellation> {
        let p = self.begin_posting()?;
        let result = Self::cancel_purchase_in(&p, input)?;
        if preview {
            p.tx.rollback()?;
        } else {
            p.tx.commit()?;
        }
        Ok(result)
    }

    pub(super) fn cancel_purchase_in(
        p: &Posting<'_>,
        input: CancelPurchaseInput,
    ) -> Result<PurchaseCancellation> {
        let id = input.bill_id.to_string();
        let date = input.date.to_string();
        let reason = input
            .reason
            .as_deref()
            .map(str::trim)
            .filter(|reason| !reason.is_empty())
            .unwrap_or("Purchase bill cancelled");
        required(
            reason,
            1000,
            "Use a cancellation reason of up to 1000 bytes.",
        )?;
        let (bill_date, supplier, rcm, total, location): (String,String,bool,i64,Option<String>) = p.tx.query_row(
            "SELECT bill_date,supplier_id,reverse_charge,payable_paise,json_extract(snapshot_json,'$.locationId')
             FROM purchase_bills WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL", params![p.company(),id],
            |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)),
        ).optional()?.ok_or(Error::Invalid("Select a purchase bill from this company."))?;
        let existing: Option<(String,String,String)> = p.tx.query_row(
            "SELECT cancellation_date,reason,created_at FROM purchase_bill_cancellations WHERE company_id=?1 AND bill_id=?2",
            params![p.company(),id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
        ).optional()?;
        let bill_day: NaiveDate = bill_date
            .parse()
            .map_err(|_| Error::Invalid("The original bill date could not be read."))?;
        let month = bill_day.with_day(1).unwrap().to_string();
        if let Some((saved_date, saved_reason, stamp)) = existing {
            if saved_date != date || saved_reason != reason {
                return Err(Error::Invalid(
                    "This bill has already been cancelled with a different date or reason.",
                ));
            }
            let cost = p.tx.query_row(
                "SELECT coalesce(-sum(value_paise),0) FROM stock_movements WHERE company_id=?1 AND source_type='purchase_bill_cancellation' AND source_id=?2",
                params![p.company(),id], |r| r.get(0),
            )?;
            return Ok(PurchaseCancellation {
                date: input.date,
                reason: saved_reason,
                cancelled_at: stamp,
                reversed_total_paise: total,
                removed_stock_paise: cost,
            });
        }
        open_year(&p.tx, p.company(), input.date)?;
        if input.date < bill_day || input.date.with_day(1) != bill_day.with_day(1) {
            return Err(Error::Invalid(
                "Choose an effective date on or after the bill date in the same month.",
            ));
        }
        let filed: bool = p.tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM gst_filing_records WHERE company_id=?1 AND ?2 BETWEEN period_start AND filing_month)",
            params![p.company(),month], |r| r.get(0),
        )?;
        if filed
            || find_period(&p.tx, p.company(), &month)?
                .is_some_and(|period| period.filed_at.is_some())
        {
            return Err(Error::Invalid("This purchase was recorded in a filed period. Use an adjustment in an open period."));
        }
        let activity: bool = p.tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM purchase_credit_notes WHERE company_id=?1 AND bill_id=?2
             UNION ALL SELECT 1 FROM purchase_itc_records WHERE company_id=?1 AND bill_id=?2
             UNION ALL SELECT 1 FROM payment_allocations a JOIN payments pay ON pay.company_id=a.company_id AND pay.id=a.payment_id
              WHERE a.company_id=?1 AND a.purchase_bill_id=?2 AND a.deleted_at IS NULL AND pay.deleted_at IS NULL
                AND NOT EXISTS(SELECT 1 FROM payment_reversals r WHERE r.company_id=pay.company_id AND r.payment_id=pay.id AND r.reversal_date<=?3)
             UNION ALL SELECT 1 FROM supplier_credit_settlements WHERE company_id=?1 AND target_bill_id=?2)",
            params![p.company(),id,input.date.to_string()], |r| r.get(0),
        )?;
        if rcm || activity {
            return Err(Error::Invalid("Use a separate adjustment for reverse-charge bills or bills with payments, credits, or ITC records."));
        }
        let lines = {
            let mut query = p.tx.prepare(
                "SELECT id,product_id,quantity_milli FROM purchase_lines
               WHERE company_id=?1 AND bill_id=?2 AND deleted_at IS NULL ORDER BY position",
            )?;
            let rows = query.query_map(params![p.company(), id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        let journal = {
            let mut query = p.tx.prepare("SELECT account_code,supplier_id,debit_paise,credit_paise FROM journal_lines
                WHERE company_id=?1 AND source_type='purchase_bill' AND source_id=?2 AND deleted_at IS NULL")?;
            let rows = query.query_map(params![p.company(), id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        let source = Source {
            location: location.as_deref(),
            kind: "purchase_bill_cancellation",
            id: &id,
            date: &date,
        };
        let mut cost = 0;
        for (line, product, quantity) in &lines {
            cost = add(
                cost,
                p.return_purchase_stock(&source, product, line, *quantity)?,
            )?;
        }
        let expected = journal
            .iter()
            .filter(|(account, _, _, _)| account == "inventory")
            .try_fold(0, |sum, (_, _, debit, _)| add(sum, *debit))?;
        let payable = journal
            .iter()
            .filter(|(account, party, _, _)| {
                account == "trade_payables" && party.as_ref() == Some(&supplier)
            })
            .try_fold(0, |sum, (_, _, _, credit)| add(sum, *credit))?;
        if lines.is_empty() || cost != expected || payable != total {
            return Err(Error::Invalid(
                "The original purchase stock and journal amounts could not be verified.",
            ));
        }
        let reversal: Vec<_> = journal
            .iter()
            .map(|(account, party, debit, credit)| {
                (
                    account.as_str(),
                    party.as_deref().map(JournalParty::Supplier),
                    *credit,
                    *debit,
                )
            })
            .collect();
        p.journal(&source, &reversal)?;
        let result = PurchaseCancellation {
            date: input.date,
            reason: reason.into(),
            cancelled_at: p.stamp.clone(),
            reversed_total_paise: total,
            removed_stock_paise: cost,
        };
        p.tx.execute("INSERT INTO purchase_bill_cancellations(company_id,bill_id,cancellation_date,reason,created_at)
                      VALUES(?1,?2,?3,?4,?5)", params![p.company(),id,date,reason,p.stamp])?;
        p.tx.execute("UPDATE purchase_bills SET reference_key='cancelled:' || id,version=version+1,updated_at=?1,device_id=?2
                      WHERE company_id=?3 AND id=?4",params![p.stamp,p.device,p.company(),id])?;
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "cancel",
                entity_type: "purchase_bill",
                entity_id: &id,
                old: Some(json!({"status":"posted"})),
                new: Some(json!({"status":"cancelled","cancellation":result})),
                reason: Some(reason),
            },
        )?;
        Ok(result)
    }
}

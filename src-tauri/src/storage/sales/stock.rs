use super::*;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StockCountInput {
    pub request_id: Uuid,
    pub product_id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location_id: Option<Uuid>,
    pub date: NaiveDate,
    pub counted_milli: i64,
    pub unit_cost_paise: Option<i64>,
    pub reason: String,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StockAdjustment {
    pub id: Uuid,
    pub count_before_milli: i64,
    pub counted_milli: i64,
    pub value_before_paise: i64,
    pub value_change_paise: i64,
    pub value_after_paise: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StockLedgerRow {
    location_name: String,
    date: String,
    kind: String,
    reference: Option<String>,
    reason: Option<String>,
    quantity_milli: i64,
    value_paise: i64,
    balance_milli: i64,
    balance_paise: i64,
}

impl Store {
    pub fn record_stock_count(
        &mut self,
        input: StockCountInput,
        reviewed: Option<StockAdjustment>,
    ) -> Result<StockAdjustment> {
        let p = self.begin_posting()?;
        let result = Self::record_stock_count_in(&p, input, reviewed.as_ref())?;
        if reviewed.is_some() {
            p.tx.commit()?;
        } else {
            p.tx.rollback()?;
        }
        Ok(result)
    }

    // The caller owns the transaction. An unreviewed count stages only stock
    // movements so a single adjustment or a warehouse batch can preview it.
    pub(super) fn record_stock_count_in(
        p: &Posting<'_>,
        input: StockCountInput,
        reviewed: Option<&StockAdjustment>,
    ) -> Result<StockAdjustment> {
        let id = input.request_id.to_string();
        let product = input.product_id.to_string();
        let date = input.date.to_string();
        let request = serde_json::to_string(&input).expect("stock input serializes");
        if let Some((saved, snapshot)) = p.tx.query_row(
            "SELECT request_json,snapshot_json FROM stock_adjustments WHERE company_id=?1 AND id=?2",
            params![p.company(), id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        ).optional()? {
            if saved != request {
                return Err(Error::Invalid("This request ID was already used for a different stock count."));
            }
            return serde_json::from_str(&snapshot).map_err(|_| Error::Invalid("The posted adjustment could not be read."));
        }
        open_year(&p.tx, p.company(), input.date)?;
        let opening: String = p.tx.query_row(
            "SELECT opening_date FROM products WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL",
            params![p.company(), product], |row| row.get(0),
        ).optional()?.ok_or(Error::Invalid("Select a stock item from this company."))?;
        if date < opening {
            return Err(Error::Invalid(
                "Choose a count date on or after the item's opening date.",
            ));
        }
        let location = p.location(input.location_id)?;
        let source = Source {
            location: location.as_deref(),
            kind: "stock_adjustment",
            id: &id,
            date: &date,
        };
        p.check_last_movement(&product, &source)?;
        let reason = required(&input.reason, 1_000, "Enter a reason for the stock count.")?;
        amount(i128::from(input.counted_milli))?;
        let (before, before_value): (i64, i64) = p.tx.query_row(
            "SELECT coalesce(sum(remaining_milli),0),coalesce(sum(remaining_value_paise),0)
             FROM stock_lots WHERE company_id=?1 AND product_id=?2 AND location_id IS ?3 AND deleted_at IS NULL",
            params![p.company(), product, location],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        amount(i128::from(before))?;
        amount(i128::from(before_value))?;
        let change = input.counted_milli - before;
        if change == 0 {
            return Err(Error::Invalid(
                "The count matches the books. An adjustment is unnecessary.",
            ));
        }
        let value_change = if change > 0 {
            let unit_cost = input.unit_cost_paise.ok_or(Error::Invalid(
                "Enter the cost per unit for the stock added.",
            ))?;
            amount(i128::from(unit_cost))?;
            let value = scaled(change, unit_cost, 1_000)?;
            p.receive_stock(&source, &product, None, None, change, value)?;
            value
        } else {
            -p.issue_stock(&source, &product, None, -change)?
        };
        let result = StockAdjustment {
            id: input.request_id,
            count_before_milli: before,
            counted_milli: input.counted_milli,
            value_before_paise: before_value,
            value_change_paise: value_change,
            value_after_paise: amount(i128::from(before_value) + i128::from(value_change))?,
        };
        let Some(expected) = reviewed else {
            return Ok(result);
        };
        if expected != &result {
            return Err(Error::Invalid(
                "Stock changed since review. Review the count again before posting.",
            ));
        }
        Self::save_stock_adjustment(p, &source, &product, &request, reason, &result, None)?;
        Ok(result)
    }

    pub(super) fn save_stock_adjustment(
        p: &Posting<'_>,
        source: &Source<'_>,
        product: &str,
        request: &str,
        reason: &str,
        result: &StockAdjustment,
        batch: Option<super::batch_adjustments::BatchReference<'_>>,
    ) -> Result<()> {
        let mut snapshot = json!(result);
        let mut details = json!({
            "productId":product,"locationId":source.location,"date":source.date,"adjustment":result
        });
        if let Some(batch) = batch {
            details["batch"] = json!(batch);
            snapshot["batch"] = details["batch"].clone();
        }
        p.tx.execute(
            "INSERT INTO stock_adjustments(id,company_id,product_id,adjustment_date,reason,request_json,snapshot_json,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![source.id,p.company(),product,source.date,reason,request,snapshot.to_string(),p.stamp],
        )?;
        let debit = result.value_change_paise.max(0);
        let credit = (-result.value_change_paise).max(0);
        p.journal(
            source,
            &[
                ("inventory", None, debit, credit),
                ("stock_adjustments", None, credit, debit),
            ],
        )?;
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "create",
                entity_type: "stock_adjustment",
                entity_id: source.id,
                old: Some(
                    json!({"quantityMilli":result.count_before_milli,"stockValuePaise":result.value_before_paise}),
                ),
                new: Some(details),
                reason: Some(reason),
            },
        )?;
        Ok(())
    }

    pub fn stock_ledger(&self, product_id: Uuid, offset: u32) -> Result<Vec<StockLedgerRow>> {
        self.query_stock_ledger(product_id, 101, offset)
    }

    pub fn stock_ledger_export(&self, product_id: Uuid) -> Result<Vec<StockLedgerRow>> {
        self.query_stock_ledger(product_id, -1, 0)
    }

    fn query_stock_ledger(
        &self,
        product_id: Uuid,
        limit: i64,
        offset: u32,
    ) -> Result<Vec<StockLedgerRow>> {
        let user = self.active_account()?;
        let mut query = self.db.prepare(
            "WITH movements AS (
                SELECT m.movement_date,m.source_type,m.source_id,l.location_id,min(m.rowid) AS sequence,
                       sum(m.quantity_milli) AS quantity,sum(m.value_paise) AS value
                FROM stock_movements m JOIN products p ON p.company_id=m.company_id AND p.id=m.product_id
                LEFT JOIN stock_lots l ON l.company_id=m.company_id AND l.id=m.lot_id
                WHERE m.company_id=?1 AND m.product_id=?2 AND m.deleted_at IS NULL AND p.deleted_at IS NULL
                GROUP BY m.movement_date,m.source_type,m.source_id,l.location_id
             ), balances AS (
                SELECT *,sum(quantity) OVER ordered AS stock_balance,sum(value) OVER ordered AS value_balance
                FROM movements WINDOW ordered AS (PARTITION BY location_id ORDER BY movement_date,sequence ROWS UNBOUNDED PRECEDING)
             )
             SELECT m.movement_date,m.source_type,
                    coalesce(s.invoice_number,n.note_number,json_extract(b.snapshot_json,'$.supplierReference'),pc.reference),
                    coalesce(a.reason,t.reason,c.reason,pc.reason,bc.reason),m.quantity,m.value,m.stock_balance,m.value_balance,coalesce(l.name,'Main')
             FROM balances m
             LEFT JOIN sales_invoices s ON s.company_id=?1 AND m.source_type IN ('sales_invoice','sales_invoice_cancellation') AND s.id=m.source_id
             LEFT JOIN sales_invoice_cancellations c ON c.company_id=?1 AND m.source_type='sales_invoice_cancellation' AND c.invoice_id=m.source_id
             LEFT JOIN sales_credit_notes n ON n.company_id=?1 AND m.source_type='sales_credit_note' AND n.id=m.source_id
             LEFT JOIN purchase_bills b ON b.company_id=?1 AND m.source_type IN ('purchase_bill','purchase_bill_cancellation') AND b.id=m.source_id
             LEFT JOIN purchase_bill_cancellations bc ON bc.company_id=?1 AND m.source_type='purchase_bill_cancellation' AND bc.bill_id=m.source_id
             LEFT JOIN purchase_credit_notes pc ON pc.company_id=?1 AND m.source_type='purchase_credit_note' AND pc.id=m.source_id
             LEFT JOIN stock_adjustments a ON a.company_id=?1 AND m.source_type='stock_adjustment' AND a.id=m.source_id
             LEFT JOIN stock_transfers t ON t.company_id=?1 AND m.source_type='stock_transfer' AND t.id=m.source_id
             LEFT JOIN stock_locations l ON l.company_id=?1 AND l.id=m.location_id
             ORDER BY m.movement_date DESC,m.sequence DESC LIMIT ?3 OFFSET ?4",
        )?;
        let rows = query.query_map(
            params![user.company_id, product_id.to_string(), limit, offset],
            |row| {
                Ok(StockLedgerRow {
                    date: row.get(0)?,
                    kind: row.get(1)?,
                    reference: row.get(2)?,
                    reason: row.get(3)?,
                    quantity_milli: row.get(4)?,
                    value_paise: row.get(5)?,
                    balance_milli: row.get(6)?,
                    balance_paise: row.get(7)?,
                    location_name: row.get(8)?,
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

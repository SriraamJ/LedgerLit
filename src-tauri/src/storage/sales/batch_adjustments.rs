use std::collections::{BTreeMap, BTreeSet};

use super::{quotations::quotation_today, stock::StockAdjustment, *};

const STALE: Error = Error::Invalid(
    "Batch stock changed. Reload the warehouse and review the affected batches again.",
);
const EMPTY: Error = Error::Invalid("Select a recorded purchase batch from this warehouse.");

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BatchState {
    quantity_milli: i64,
    value_paise: i64,
    last_movement_id: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WarehouseBatch {
    batch_id: String,
    product_id: String,
    product_name: String,
    uqc: Option<String>,
    supplier_batch_number: Option<String>,
    expiry_date: Option<String>,
    supplier_name: String,
    purchase_reference: String,
    receipt_number: i64,
    state: BatchState,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WarehouseBatches {
    as_of: NaiveDate,
    batches: Vec<WarehouseBatch>,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum AdjustmentKind {
    Count,
    Expired,
    Damaged,
}

impl AdjustmentKind {
    fn label(self) -> &'static str {
        match self {
            Self::Count => "Batch count",
            Self::Expired => "Expired stock write-off",
            Self::Damaged => "Damaged stock write-off",
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BatchEdit {
    adjustment_id: Uuid,
    batch_id: Uuid,
    expected: BatchState,
    kind: AdjustmentKind,
    quantity_milli: i64,
    unit_cost_paise: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BatchAdjustmentInput {
    request_id: Uuid,
    location_id: Option<Uuid>,
    rows: Vec<BatchEdit>,
}

#[derive(PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReviewedBatchLine {
    batch_id: Uuid,
    kind: AdjustmentKind,
    adjustment: StockAdjustment,
}

#[derive(PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchAdjustmentReview {
    id: Uuid,
    date: NaiveDate,
    location_id: Option<Uuid>,
    rows: Vec<ReviewedBatchLine>,
    matched_count: usize,
    value_change_paise: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BatchReference<'a> {
    purchase_line_id: &'a str,
    supplier_batch_number: Option<&'a str>,
    expiry_date: Option<&'a str>,
    receipt_number: i64,
    kind: AdjustmentKind,
}

struct LotIssue {
    id: String,
    quantity: i64,
    value: i64,
}

struct PlannedBatch {
    batch: WarehouseBatch,
    issues: Vec<LotIssue>,
}

fn warehouse_batches(
    db: &Connection,
    company: &str,
    location: Option<&str>,
    include_empty: bool,
    batch: Option<&str>,
) -> Result<Vec<WarehouseBatch>> {
    let mut statement = db.prepare(
        "WITH balances AS (
            SELECT l.supplier_batch_line_id batch_id,sum(l.remaining_milli) quantity,sum(l.remaining_value_paise) value
            FROM stock_lots l WHERE l.company_id=?1 AND l.location_id IS ?2 AND l.deleted_at IS NULL
                   AND l.supplier_batch_line_id IS NOT NULL AND (?4 IS NULL OR l.supplier_batch_line_id=?4)
            GROUP BY l.supplier_batch_line_id HAVING (?3 OR sum(l.remaining_milli)>0)
         )
         SELECT a.batch_id,p.id,p.name,p.filing_uqc,b.supplier_batch_number,b.expiry_date,s.name,
                coalesce(json_extract(i.snapshot_json,'$.supplierReference'),i.reference_key),
                original.receipt_sequence,a.quantity,a.value,
                (SELECT m.id FROM stock_movements m WHERE m.rowid=(
                    SELECT max(mm.rowid) FROM stock_lots ll
                    JOIN stock_movements mm ON mm.company_id=ll.company_id AND mm.lot_id=ll.id
                    WHERE ll.company_id=?1 AND ll.location_id IS ?2 AND ll.supplier_batch_line_id=a.batch_id
                          AND ll.deleted_at IS NULL AND mm.deleted_at IS NULL AND mm.lot_id IS NOT NULL
                ))
         FROM balances a
         JOIN supplier_stock_batches b ON b.company_id=?1 AND b.purchase_line_id=a.batch_id
         JOIN purchase_lines pl ON pl.company_id=b.company_id AND pl.id=b.purchase_line_id
         JOIN stock_lots original ON original.company_id=pl.company_id AND original.purchase_line_id=pl.id
         JOIN products p ON p.company_id=pl.company_id AND p.id=pl.product_id AND p.deleted_at IS NULL
         JOIN purchase_bills i ON i.company_id=pl.company_id AND i.id=pl.bill_id
         JOIN suppliers s ON s.company_id=i.company_id AND s.id=i.supplier_id
         WHERE NOT EXISTS(SELECT 1 FROM purchase_bill_cancellations c WHERE c.company_id=i.company_id AND c.bill_id=i.id)
         ORDER BY p.name COLLATE NOCASE,b.expiry_date IS NULL,b.expiry_date,original.receipt_sequence",
    )?;
    let rows = statement.query_map(params![company, location, include_empty, batch], |r| {
        Ok(WarehouseBatch {
            batch_id: r.get(0)?,
            product_id: r.get(1)?,
            product_name: r.get(2)?,
            uqc: r.get(3)?,
            supplier_batch_number: r.get(4)?,
            expiry_date: r.get(5)?,
            supplier_name: r.get(6)?,
            purchase_reference: r.get(7)?,
            receipt_number: r.get(8)?,
            state: BatchState {
                quantity_milli: r.get(9)?,
                value_paise: r.get(10)?,
                last_movement_id: r.get(11)?,
            },
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn plan_issue(
    p: &Posting,
    location: Option<&str>,
    batch: &str,
    mut quantity: i64,
) -> Result<(i64, Vec<LotIssue>)> {
    let mut statement = p.tx.prepare(
        "SELECT id,remaining_milli,remaining_value_paise FROM stock_lots
         WHERE company_id=?1 AND supplier_batch_line_id=?2 AND location_id IS ?3
           AND remaining_milli>0 AND deleted_at IS NULL ORDER BY received_on,receipt_sequence",
    )?;
    let mut rows = statement.query(params![p.company(), batch, location])?;
    let mut value = 0;
    let mut issues = Vec::new();
    while quantity > 0 {
        let lot = rows.next()?.ok_or(STALE)?;
        let remaining: i64 = lot.get(1)?;
        let taken = quantity.min(remaining);
        let cost = scaled(taken, lot.get(2)?, remaining)?;
        value = add(value, cost)?;
        quantity -= taken;
        issues.push(LotIssue {
            id: lot.get(0)?,
            quantity: taken,
            value: cost,
        });
    }
    Ok((value, issues))
}

fn plan(
    p: &Posting,
    input: &BatchAdjustmentInput,
    date: NaiveDate,
    location: Option<&str>,
) -> Result<(BatchAdjustmentReview, Vec<PlannedBatch>)> {
    open_year(&p.tx, p.company(), date)?;
    let day = date.to_string();
    let mut by_product = BTreeMap::<String, i128>::new();
    let mut review = BatchAdjustmentReview {
        id: input.request_id,
        date,
        location_id: input.location_id,
        rows: Vec::new(),
        matched_count: 0,
        value_change_paise: 0,
    };
    let mut planned = Vec::new();
    let mut net_value = 0i128;
    for edit in &input.rows {
        let batch = warehouse_batches(
            &p.tx,
            p.company(),
            location,
            true,
            Some(&edit.batch_id.to_string()),
        )?
        .pop()
        .ok_or(EMPTY)?;
        if batch.state != edit.expected {
            return Err(STALE);
        }
        let before = amount(i128::from(batch.state.quantity_milli))?;
        let before_value = amount(i128::from(batch.state.value_paise))?;
        let quantity = amount(i128::from(edit.quantity_milli))?;
        let counted = if edit.kind == AdjustmentKind::Count {
            quantity
        } else {
            if quantity == 0 || quantity > before {
                return Err(Error::Invalid(
                    "Enter a positive write-off quantity within this batch's stock.",
                ));
            }
            if edit.kind == AdjustmentKind::Expired
                && batch
                    .expiry_date
                    .as_deref()
                    .is_none_or(|expiry| expiry >= day.as_str())
            {
                return Err(Error::Invalid(
                    "This batch has not expired. Choose the appropriate adjustment reason.",
                ));
            }
            before - quantity
        };
        let change = counted - before;
        if change == 0 {
            review.matched_count += 1;
            continue;
        }
        let (value_change, issues) = if change > 0 {
            let cost = edit.unit_cost_paise.ok_or(Error::Invalid(
                "Enter a unit cost for each excess batch quantity.",
            ))?;
            amount(i128::from(cost))?;
            (scaled(change, cost, 1000)?, Vec::new())
        } else {
            let (value, issues) = plan_issue(p, location, &batch.batch_id, -change)?;
            (-value, issues)
        };
        net_value += i128::from(value_change);
        *by_product.entry(batch.product_id.clone()).or_default() += i128::from(change);
        review.rows.push(ReviewedBatchLine {
            batch_id: edit.batch_id,
            kind: edit.kind,
            adjustment: StockAdjustment {
                id: edit.adjustment_id,
                count_before_milli: before,
                counted_milli: counted,
                value_before_paise: before_value,
                value_change_paise: value_change,
                value_after_paise: amount(i128::from(before_value) + i128::from(value_change))?,
            },
        });
        planned.push(PlannedBatch { batch, issues });
    }
    // Reservations are held by product and warehouse. A correction that moves
    // book quantities between batches can leave the reserved balance intact.
    for (product, net) in by_product {
        if net < 0 {
            p.ensure_unreserved_stock(&product, location, &day, amount(-net)?)?;
        }
    }
    review.value_change_paise = crate::storage::reports::value(net_value)?;
    Ok((review, planned))
}

impl Store {
    pub fn warehouse_batches(
        &self,
        location_id: Option<Uuid>,
        include_empty: bool,
    ) -> Result<WarehouseBatches> {
        let account = self.active_account()?;
        let location = location_id.map(|id| id.to_string());
        if let Some(id) = &location {
            let exists: bool = self.db.query_row(
                "SELECT EXISTS(SELECT 1 FROM stock_locations WHERE company_id=?1 AND id=?2)",
                params![account.company_id, id],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(Error::Invalid("Select a warehouse from this company."));
            }
        }
        Ok(WarehouseBatches {
            as_of: quotation_today(),
            batches: warehouse_batches(
                &self.db,
                &account.company_id,
                location.as_deref(),
                include_empty,
                None,
            )?,
        })
    }

    pub fn record_batch_adjustments(
        &mut self,
        mut input: BatchAdjustmentInput,
        reviewed: Option<BatchAdjustmentReview>,
    ) -> Result<BatchAdjustmentReview> {
        if !(1..=500).contains(&input.rows.len()) {
            return Err(Error::Invalid(
                "Select between one and 500 batches for review.",
            ));
        }
        input.rows.sort_by_key(|row| row.batch_id);
        let ids: BTreeSet<_> = input.rows.iter().map(|row| row.adjustment_id).collect();
        if ids.len() != input.rows.len()
            || input
                .rows
                .windows(2)
                .any(|p| p[0].batch_id == p[1].batch_id)
        {
            return Err(Error::Invalid(
                "Enter one adjustment per batch in each review.",
            ));
        }
        let p = self.begin_posting()?;
        let id = input.request_id.to_string();
        let body = json!({"locationId":input.location_id,"rows":input.rows}).to_string();
        if let Some((saved, snapshot)) = p.tx.query_row(
            "SELECT request_json,result_json FROM batch_stock_adjustment_runs WHERE company_id=?1 AND id=?2",
            params![p.company(),id], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)),
        ).optional()? {
            if saved != body { return Err(Error::Invalid("This request already posted a different batch adjustment.")); }
            return serde_json::from_str(&snapshot).map_err(|_| Error::Invalid("The posted batch adjustment could not be read."));
        }
        let location = p.location(input.location_id)?;
        let (result, planned) = plan(&p, &input, quotation_today(), location.as_deref())?;
        let Some(expected) = reviewed else {
            return Ok(result);
        };
        if expected != result {
            return Err(STALE);
        }
        let day = result.date.to_string();
        for (line, planned) in result.rows.iter().zip(planned) {
            let batch = &planned.batch;
            let key = line.adjustment.id.to_string();
            let source = Source {
                location: location.as_deref(),
                kind: "stock_adjustment",
                id: &key,
                date: &day,
            };
            p.check_last_movement(&batch.product_id, &source)?;
            let delta = line.adjustment.counted_milli - line.adjustment.count_before_milli;
            if delta > 0 {
                p.receive_stock(
                    &source,
                    &batch.product_id,
                    None,
                    Some(&batch.batch_id),
                    delta,
                    line.adjustment.value_change_paise,
                )?;
            } else {
                for lot in planned.issues {
                    p.post_lot_issue(
                        &source,
                        &batch.product_id,
                        None,
                        &lot.id,
                        lot.quantity,
                        lot.value,
                        None,
                    )?;
                }
            }
            let batch_label = batch.supplier_batch_number.as_ref().map_or_else(
                || format!("Receipt lot {}", batch.receipt_number),
                |label| format!("Batch {label} · Lot {}", batch.receipt_number),
            );
            let reason = format!(
                "{} · {batch_label} · {}",
                line.kind.label(),
                batch.purchase_reference
            );
            let request =
                json!({"batchRunId":input.request_id,"batchId":line.batch_id,"kind":line.kind})
                    .to_string();
            Self::save_stock_adjustment(
                &p,
                &source,
                &batch.product_id,
                &request,
                &reason,
                &line.adjustment,
                Some(BatchReference {
                    purchase_line_id: &batch.batch_id,
                    supplier_batch_number: batch.supplier_batch_number.as_deref(),
                    expiry_date: batch.expiry_date.as_deref(),
                    receipt_number: batch.receipt_number,
                    kind: line.kind,
                }),
            )?;
        }
        p.tx.execute(
            "INSERT INTO batch_stock_adjustment_runs(company_id,id,request_json,result_json) VALUES(?1,?2,?3,?4)",
            params![p.company(),id,body,json!(result).to_string()],
        )?;
        p.audit(
            "batch_stock_count",
            &id,
            json!({
                "locationId":input.location_id,"date":result.date,"adjustments":result.rows.len(),
                "matchedCount":result.matched_count,"valueChangePaise":result.value_change_paise,
            }),
        )?;
        p.tx.commit()?;
        Ok(result)
    }
}

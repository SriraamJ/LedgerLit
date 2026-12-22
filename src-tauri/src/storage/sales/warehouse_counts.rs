use std::collections::{BTreeMap, BTreeSet};

use super::{
    quotations::quotation_today,
    stock::{StockAdjustment, StockCountInput},
    *,
};

const STALE: Error =
    Error::Invalid("This count session changed. Reopen it to get the latest saved version.");
const MOVED: Error = Error::Invalid(
    "Stock or the item list changed. Refresh changed items and recount those rows before posting.",
);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WarehouseCountSummary {
    id: String,
    number: String,
    location_name: String,
    created_on: String,
    posted_on: Option<String>,
    item_count: usize,
    counted_items: usize,
}

#[derive(PartialEq, Eq)]
struct StockMark {
    expected_milli: i64,
    expected_value_paise: i64,
    last_movement_id: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CountLine {
    product_id: Uuid,
    product_name: String,
    uqc: Option<String>,
    expected_milli: i64,
    expected_value_paise: i64,
    counted_milli: Option<i64>,
    unit_cost_paise: Option<i64>,
    #[serde(skip)]
    last_movement_id: Option<String>,
    #[serde(skip)]
    adjustment_id: Uuid,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewedLine {
    product_id: Uuid,
    adjustment: StockAdjustment,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WarehouseCountReview {
    date: NaiveDate,
    adjustments: Vec<ReviewedLine>,
    value_change_paise: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WarehouseCount {
    #[serde(flatten)]
    summary: WarehouseCountSummary,
    location_id: Option<String>,
    revision: i64,
    lines: Vec<CountLine>,
    review: Option<WarehouseCountReview>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WarehouseCountEdit {
    id: Uuid,
    revision: i64,
    lines: Vec<CountLineEdit>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CountLineEdit {
    product_id: Uuid,
    counted_milli: Option<i64>,
    unit_cost_paise: Option<i64>,
}

const COUNTS: &str = "
    SELECT c.id,c.number,coalesce(w.name,'Main'),c.created_on,c.posted_on,
        (SELECT count(*) FROM warehouse_stock_count_lines l WHERE l.company_id=c.company_id AND l.count_id=c.id),
        (SELECT count(*) FROM warehouse_stock_count_lines l WHERE l.company_id=c.company_id AND l.count_id=c.id AND l.counted_milli IS NOT NULL),
        c.location_id,c.revision,c.review_json
    FROM warehouse_stock_counts c
    LEFT JOIN stock_locations w ON w.company_id=c.company_id AND w.id=c.location_id
    WHERE c.company_id=?1 AND c.discarded_at IS NULL";

fn summary(row: &Row) -> rusqlite::Result<WarehouseCountSummary> {
    let number: i64 = row.get(1)?;
    Ok(WarehouseCountSummary {
        id: row.get(0)?,
        number: format!("WC-{number:06}"),
        location_name: row.get(2)?,
        created_on: row.get(3)?,
        posted_on: row.get(4)?,
        item_count: row.get(5)?,
        counted_items: row.get(6)?,
    })
}

fn count(db: &Connection, company: &str, id: &str) -> Result<WarehouseCount> {
    let (summary, location_id, revision, review) = db
        .query_row(
            &format!("{COUNTS} AND c.id=?2"),
            params![company, id],
            |r| {
                Ok((
                    summary(r)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get::<_, Option<String>>(9)?,
                ))
            },
        )
        .optional()?
        .ok_or(Error::Invalid(
            "This warehouse count session could not be found.",
        ))?;
    let mut statement = db.prepare(
        "SELECT l.product_id,p.name,p.filing_uqc,l.expected_milli,l.expected_value_paise,l.counted_milli,
                l.unit_cost_paise,l.last_movement_id,l.adjustment_id
         FROM warehouse_stock_count_lines l
         JOIN products p ON p.company_id=l.company_id AND p.id=l.product_id
         WHERE l.company_id=?1 AND l.count_id=?2 ORDER BY p.name COLLATE NOCASE,p.id",
    )?;
    let lines = statement
        .query_map(params![company, id], |r| {
            Ok(CountLine {
                product_id: r.get::<_, String>(0)?.parse().map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        0,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })?,
                product_name: r.get(1)?,
                uqc: r.get(2)?,
                expected_milli: r.get(3)?,
                expected_value_paise: r.get(4)?,
                counted_milli: r.get(5)?,
                unit_cost_paise: r.get(6)?,
                last_movement_id: r.get(7)?,
                adjustment_id: r.get::<_, String>(8)?.parse().map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        8,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let review = review
        .map(|value| serde_json::from_str(&value))
        .transpose()
        .map_err(|_| Error::Invalid("The saved warehouse count review could not be read."))?;
    Ok(WarehouseCount {
        summary,
        location_id,
        revision,
        lines,
        review,
    })
}

// Use the latest appended movement's ID as well as today's quantity and value.
// Equal-and-opposite movements still invalidate a count made before those movements.
fn stock_marks(
    db: &Connection,
    company: &str,
    location: Option<&str>,
) -> Result<BTreeMap<String, StockMark>> {
    let mut statement = db.prepare(
        "WITH balances AS (
            SELECT product_id,sum(remaining_milli) quantity,sum(remaining_value_paise) value
            FROM stock_lots WHERE company_id=?1 AND location_id IS ?2 AND deleted_at IS NULL GROUP BY product_id
         ), movement AS (
            SELECT m.product_id,max(m.rowid) row_id FROM stock_movements m
            LEFT JOIN stock_lots l ON l.company_id=m.company_id AND l.id=m.lot_id
            WHERE m.company_id=?1 AND l.location_id IS ?2 AND m.deleted_at IS NULL GROUP BY m.product_id
         )
         SELECT p.id,coalesce(b.quantity,0),coalesce(b.value,0),m.id FROM products p
         LEFT JOIN balances b ON b.product_id=p.id
         LEFT JOIN movement last ON last.product_id=p.id
         LEFT JOIN stock_movements m ON m.rowid=last.row_id
         WHERE p.company_id=?1 AND p.deleted_at IS NULL",
    )?;
    let rows = statement.query_map(params![company, location], |r| {
        Ok((
            r.get(0)?,
            StockMark {
                expected_milli: r.get(1)?,
                expected_value_paise: r.get(2)?,
                last_movement_id: r.get(3)?,
            },
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

impl WarehouseCount {
    fn check_draft(&self, revision: i64) -> Result<()> {
        if self.summary.posted_on.is_some() {
            return Err(Error::Invalid(
                "This warehouse count has already been posted.",
            ));
        }
        if self.revision != revision {
            return Err(STALE);
        }
        Ok(())
    }

    fn check_stock(&self, p: &Posting) -> Result<()> {
        let marks = stock_marks(&p.tx, p.company(), self.location_id.as_deref())?;
        if marks.len() != self.lines.len()
            || self.lines.iter().any(|line| {
                !marks
                    .get(&line.product_id.to_string())
                    .is_some_and(|mark| line.matches(mark))
            })
        {
            return Err(MOVED);
        }
        Ok(())
    }

    fn stock_input(&self, line: &CountLine, date: NaiveDate) -> Result<StockCountInput> {
        Ok(StockCountInput {
            request_id: line.adjustment_id,
            product_id: line.product_id,
            date,
            location_id: self
                .location_id
                .as_deref()
                .map(str::parse)
                .transpose()
                .map_err(|_| Error::Invalid("The saved count warehouse could not be read."))?,
            counted_milli: line.counted_milli.ok_or(Error::Invalid(
                "Enter a quantity for every item. Use zero for items with no stock.",
            ))?,
            unit_cost_paise: line.unit_cost_paise,
            reason: format!("Warehouse stock count {}", self.summary.number),
        })
    }
}

impl CountLine {
    fn matches(&self, mark: &StockMark) -> bool {
        self.expected_milli == mark.expected_milli
            && self.expected_value_paise == mark.expected_value_paise
            && self.last_movement_id == mark.last_movement_id
    }
}

fn insert_line(p: &Posting, id: &str, product: &str, mark: StockMark) -> Result<()> {
    p.tx.execute(
        "INSERT INTO warehouse_stock_count_lines(company_id,count_id,product_id,adjustment_id,expected_milli,expected_value_paise,last_movement_id)
         VALUES(?1,?2,?3,?4,?5,?6,?7)",
        params![p.company(),id,product,Uuid::new_v4().to_string(),mark.expected_milli,mark.expected_value_paise,mark.last_movement_id],
    )?;
    Ok(())
}

fn update_session(p: &Posting, id: &str, review: Option<String>) -> Result<()> {
    p.tx.execute(
        "UPDATE warehouse_stock_counts SET revision=revision+1,updated_at=?1,review_json=?2 WHERE company_id=?3 AND id=?4",
        params![p.stamp,review,p.company(),id],
    )?;
    Ok(())
}

impl Store {
    pub fn warehouse_stock_counts(&self) -> Result<Vec<WarehouseCountSummary>> {
        let account = self.active_account()?;
        let mut query = self.db.prepare(&format!(
            "{COUNTS} ORDER BY c.posted_on IS NOT NULL,c.updated_at DESC,c.number DESC"
        ))?;
        let rows = query.query_map([account.company_id], summary)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn warehouse_stock_count(&self, id: Uuid) -> Result<WarehouseCount> {
        count(
            &self.db,
            &self.active_account()?.company_id,
            &id.to_string(),
        )
    }

    pub fn start_warehouse_stock_count(
        &mut self,
        id: Uuid,
        location_id: Option<Uuid>,
    ) -> Result<WarehouseCount> {
        let p = self.begin_posting()?;
        let id = id.to_string();
        let location = p.location(location_id)?;
        let existing: Option<Option<String>> =
            p.tx.query_row(
                "SELECT location_id FROM warehouse_stock_counts WHERE company_id=?1 AND id=?2",
                params![p.company(), id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(previous) = existing {
            if previous != location {
                return Err(STALE);
            }
            return count(&p.tx, p.company(), &id);
        }
        let marks = stock_marks(&p.tx, p.company(), location.as_deref())?;
        if marks.is_empty() {
            return Err(Error::Invalid(
                "Add a stock item before starting a warehouse count.",
            ));
        }
        p.tx.execute(
            "INSERT INTO warehouse_stock_counts(company_id,id,number,location_id,created_on,updated_at)
             VALUES(?1,?2,(SELECT coalesce(max(number),0)+1 FROM warehouse_stock_counts WHERE company_id=?1),?3,?4,?5)",
            params![p.company(),id,location,quotation_today().to_string(),p.stamp],
        )?;
        for (product, mark) in marks {
            insert_line(&p, &id, &product, mark)?;
        }
        let result = count(&p.tx, p.company(), &id)?;
        p.tx.commit()?;
        Ok(result)
    }

    pub fn save_warehouse_stock_count(
        &mut self,
        input: WarehouseCountEdit,
    ) -> Result<WarehouseCount> {
        let p = self.begin_posting()?;
        let id = input.id.to_string();
        let current = count(&p.tx, p.company(), &id)?;
        current.check_draft(input.revision)?;
        let mut seen = BTreeSet::new();
        for line in input.lines {
            if !seen.insert(line.product_id) {
                return Err(Error::Invalid("Enter each item count only once."));
            }
            if let Some(quantity) = line.counted_milli {
                amount(i128::from(quantity))?;
            }
            if let Some(cost) = line.unit_cost_paise {
                amount(i128::from(cost))?;
            }
            let changed = p.tx.execute(
                "UPDATE warehouse_stock_count_lines SET counted_milli=?1,unit_cost_paise=?2
                 WHERE company_id=?3 AND count_id=?4 AND product_id=?5",
                params![
                    line.counted_milli,
                    line.unit_cost_paise,
                    p.company(),
                    id,
                    line.product_id.to_string()
                ],
            )?;
            if changed == 0 {
                return Err(Error::Invalid("An item is outside this warehouse count."));
            }
        }
        if !seen.is_empty() {
            update_session(&p, &id, None)?;
        }
        let result = count(&p.tx, p.company(), &id)?;
        p.tx.commit()?;
        Ok(result)
    }

    pub fn refresh_warehouse_stock_count(
        &mut self,
        id: Uuid,
        revision: i64,
    ) -> Result<WarehouseCount> {
        let p = self.begin_posting()?;
        let id = id.to_string();
        let current = count(&p.tx, p.company(), &id)?;
        current.check_draft(revision)?;
        let mut marks = stock_marks(&p.tx, p.company(), current.location_id.as_deref())?;
        for line in current.lines {
            let product = line.product_id.to_string();
            if let Some(mark) = marks.remove(&product) {
                if !line.matches(&mark) {
                    p.tx.execute(
                        "UPDATE warehouse_stock_count_lines
                         SET expected_milli=?1,expected_value_paise=?2,last_movement_id=?3,counted_milli=NULL,unit_cost_paise=NULL
                         WHERE company_id=?4 AND count_id=?5 AND product_id=?6",
                        params![mark.expected_milli,mark.expected_value_paise,mark.last_movement_id,p.company(),id,product],
                    )?;
                }
            } else {
                p.tx.execute("DELETE FROM warehouse_stock_count_lines WHERE company_id=?1 AND count_id=?2 AND product_id=?3",
                    params![p.company(),id,product])?;
            }
        }
        for (product, mark) in marks {
            insert_line(&p, &id, &product, mark)?;
        }
        update_session(&p, &id, None)?;
        let result = count(&p.tx, p.company(), &id)?;
        p.tx.commit()?;
        Ok(result)
    }

    pub fn review_warehouse_stock_count(
        &mut self,
        id: Uuid,
        revision: i64,
    ) -> Result<WarehouseCount> {
        let p = self.begin_posting()?;
        let id = id.to_string();
        let current = count(&p.tx, p.company(), &id)?;
        current.check_draft(revision)?;
        current.check_stock(&p)?;
        if current.lines.is_empty()
            || current
                .lines
                .iter()
                .any(|line| line.counted_milli.is_none())
        {
            return Err(Error::Invalid(
                "Enter a quantity for every item. Use zero for items with no stock.",
            ));
        }
        let date = quotation_today();
        open_year(&p.tx, p.company(), date)?;
        p.tx.execute_batch("SAVEPOINT warehouse_count_review")?;
        let mut adjustments = Vec::new();
        let mut value_change = 0i128;
        for line in &current.lines {
            if line.counted_milli == Some(line.expected_milli) {
                continue;
            }
            let input = current.stock_input(line, date)?;
            if input.counted_milli > line.expected_milli && input.unit_cost_paise.is_none() {
                return Err(Error::Invalid(
                    "Enter a unit cost for each excess quantity.",
                ));
            }
            let adjustment = Self::record_stock_count_in(&p, input, None)?;
            value_change += i128::from(adjustment.value_change_paise);
            adjustments.push(ReviewedLine {
                product_id: line.product_id,
                adjustment,
            });
        }
        p.tx.execute_batch("ROLLBACK TO warehouse_count_review; RELEASE warehouse_count_review")?;
        let review = WarehouseCountReview {
            date,
            adjustments,
            value_change_paise: crate::storage::reports::value(value_change)?,
        };
        update_session(&p, &id, Some(json!(review).to_string()))?;
        let result = count(&p.tx, p.company(), &id)?;
        p.tx.commit()?;
        Ok(result)
    }

    pub fn post_warehouse_stock_count(
        &mut self,
        id: Uuid,
        revision: i64,
    ) -> Result<WarehouseCount> {
        let p = self.begin_posting()?;
        let id = id.to_string();
        let current = count(&p.tx, p.company(), &id)?;
        if current.summary.posted_on.is_some() {
            return Ok(current);
        }
        current.check_draft(revision)?;
        let review = current
            .review
            .as_ref()
            .ok_or(Error::Invalid("Review the count before posting."))?;
        if review.date != quotation_today() {
            return Err(Error::Invalid(
                "The posting date changed. Review the count again.",
            ));
        }
        current.check_stock(&p)?;
        open_year(&p.tx, p.company(), review.date)?;
        let mut adjustments: BTreeMap<_, _> = review
            .adjustments
            .iter()
            .map(|entry| (entry.product_id, &entry.adjustment))
            .collect();
        for line in &current.lines {
            if line.counted_milli == Some(line.expected_milli) {
                continue;
            }
            let expected = adjustments
                .remove(&line.product_id)
                .ok_or(Error::Invalid("Review the count again before posting."))?;
            Self::record_stock_count_in(
                &p,
                current.stock_input(line, review.date)?,
                Some(expected),
            )?;
        }
        if !adjustments.is_empty() {
            return Err(Error::Invalid("Review the count again before posting."));
        }
        p.tx.execute("UPDATE warehouse_stock_counts SET posted_on=?1,revision=revision+1,updated_at=?2 WHERE company_id=?3 AND id=?4",
            params![review.date.to_string(),p.stamp,p.company(),id])?;
        let result = count(&p.tx, p.company(), &id)?;
        p.audit("warehouse_stock_count", &id, json!({
            "number":result.summary.number,"locationId":result.location_id,"date":review.date,
            "itemsCounted":result.summary.counted_items,"adjustments":review.adjustments.len(),"valueChangePaise":review.value_change_paise,
        }))?;
        p.tx.commit()?;
        Ok(result)
    }

    pub fn discard_warehouse_stock_count(&mut self, id: Uuid, revision: i64) -> Result<()> {
        let p = self.begin_posting()?;
        let id = id.to_string();
        let current = count(&p.tx, p.company(), &id)?;
        current.check_draft(revision)?;
        p.tx.execute(
            "UPDATE warehouse_stock_counts SET discarded_at=?1 WHERE company_id=?2 AND id=?3",
            params![p.stamp, p.company(), id],
        )?;
        p.tx.commit()?;
        Ok(())
    }
}

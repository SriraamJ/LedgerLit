use std::collections::{BTreeMap, HashMap};

use super::{quotations::quotation_today, *};

const STALE: Error =
    Error::Invalid("This draft has changed or was discarded. Reopen it to see the latest version.");

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreatePurchaseOrderDrafts {
    request_id: Uuid,
    selections: Vec<ReorderSelection>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReorderSelection {
    product_id: Uuid,
    location_id: Option<Uuid>,
    supplier_id: Uuid,
    suggested_milli: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PurchaseOrderLine {
    product_id: Uuid,
    product_name: String,
    uqc: Option<String>,
    quantity_milli: i64,
    unit_price_paise: Option<i64>,
    suggested_order_on: NaiveDate,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PurchaseOrderDraftSummary {
    id: String,
    number: String,
    supplier_name: String,
    location_name: String,
    created_on: String,
    line_count: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PurchaseOrderDraft {
    #[serde(flatten)]
    summary: PurchaseOrderDraftSummary,
    revision: i64,
    notes: String,
    lines: Vec<PurchaseOrderLine>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EditPurchaseOrderDraft {
    id: Uuid,
    revision: i64,
    notes: String,
    lines: Vec<PurchaseOrderLineUpdate>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PurchaseOrderLineUpdate {
    product_id: Uuid,
    quantity_milli: i64,
    unit_price_paise: Option<i64>,
}

const DRAFTS: &str = "
    SELECT d.id,d.number,s.name,coalesce(w.name,'Main'),d.created_on,
        json_array_length(d.lines_json),d.revision,d.notes,d.lines_json
    FROM draft_purchase_orders d JOIN suppliers s ON s.company_id=d.company_id AND s.id=d.supplier_id
    LEFT JOIN stock_locations w ON w.company_id=d.company_id AND w.id=d.location_id
    WHERE d.company_id=?1 AND d.discarded_at IS NULL";

fn summary(row: &Row) -> rusqlite::Result<PurchaseOrderDraftSummary> {
    let number: i64 = row.get(1)?;
    Ok(PurchaseOrderDraftSummary {
        id: row.get(0)?,
        number: format!("PO-D-{number:06}"),
        supplier_name: row.get(2)?,
        location_name: row.get(3)?,
        created_on: row.get(4)?,
        line_count: row.get(5)?,
    })
}

fn draft(db: &Connection, company: &str, id: &str) -> Result<PurchaseOrderDraft> {
    let (summary, revision, notes, lines) = db
        .query_row(
            &format!("{DRAFTS} AND d.id=?2"),
            params![company, id],
            |r| Ok((summary(r)?, r.get(6)?, r.get(7)?, r.get::<_, String>(8)?)),
        )
        .optional()?
        .ok_or(STALE)?;
    let lines = serde_json::from_str(&lines)
        .map_err(|_| Error::Invalid("The draft purchase order could not be read."))?;
    Ok(PurchaseOrderDraft {
        summary,
        revision,
        notes,
        lines,
    })
}

fn validate_lines(lines: &[PurchaseOrderLine]) -> Result<()> {
    if lines.is_empty() {
        return Err(Error::Invalid("Keep at least one item in this draft."));
    }
    let mut total = 0;
    for line in lines {
        if line.quantity_milli <= 0 {
            return Err(Error::Invalid("Enter a positive quantity for each item."));
        }
        amount(i128::from(line.quantity_milli))?;
        if let Some(price) = line.unit_price_paise {
            amount(i128::from(price))?;
            total = add(total, scaled(line.quantity_milli, price, 1000)?)?;
        }
    }
    Ok(())
}

impl Store {
    pub fn create_purchase_order_drafts(
        &mut self,
        mut input: CreatePurchaseOrderDrafts,
    ) -> Result<Vec<String>> {
        if !(1..=500).contains(&input.selections.len()) {
            return Err(Error::Invalid(
                "Select between one and 500 reorder suggestions.",
            ));
        }
        input
            .selections
            .sort_by_key(|row| (row.product_id, row.location_id));
        if input
            .selections
            .windows(2)
            .any(|p| p[0].product_id == p[1].product_id && p[0].location_id == p[1].location_id)
        {
            return Err(Error::Invalid("Select each item and warehouse only once."));
        }
        let p = self.begin_posting()?;
        let request_id = input.request_id.to_string();
        let request = json!(input.selections).to_string();
        if let Some((saved, result)) = p.tx.query_row(
            "SELECT request_json,result_json FROM draft_purchase_order_requests WHERE company_id=?1 AND id=?2",
            params![p.company(),request_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        ).optional()? {
            if saved != request {
                return Err(Error::Invalid("This request already created drafts from a different selection."));
            }
            return serde_json::from_str(&result).map_err(|_| Error::Invalid("The original draft order request could not be read."));
        }
        let day = quotation_today();
        let plan = Self::reorder_plan_for(&p.tx, p.company(), day, None, None)?;
        let suggestions: HashMap<_, _> = plan
            .rows
            .iter()
            .map(|row| ((row.product_id.as_str(), row.location_id.as_deref()), row))
            .collect();
        let mut groups: BTreeMap<(Uuid, Option<Uuid>), Vec<PurchaseOrderLine>> = BTreeMap::new();
        {
            let mut prices = p.tx.prepare(
                "SELECT json_extract(pl.snapshot_json,'$.unitPricePaise')
                 FROM purchase_lines pl JOIN purchase_bills b ON b.company_id=pl.company_id AND b.id=pl.bill_id
                 WHERE pl.company_id=?1 AND pl.product_id=?2 AND b.supplier_id=?3 AND b.bill_date<=?4
                   AND pl.deleted_at IS NULL AND b.deleted_at IS NULL
                   AND NOT EXISTS(SELECT 1 FROM purchase_bill_cancellations c WHERE c.company_id=b.company_id
                       AND c.bill_id=b.id AND c.cancellation_date<=?4)
                 ORDER BY b.bill_date DESC,b.created_at DESC,b.id DESC,pl.position LIMIT 1"
            )?;
            for entry in input.selections {
                let key = entry.product_id.to_string();
                let location = entry.location_id.map(|id| id.to_string());
                let suggestion = suggestions
                    .get(&(key.as_str(), location.as_deref()))
                    .filter(|row| {
                        row.suggested_milli > 0 && row.suggested_milli == entry.suggested_milli
                    })
                    .ok_or(Error::Invalid(
                        "A reorder suggestion changed. Refresh the planner and select it again.",
                    ))?;
                let suggested_order_on = suggestion
                    .order_on
                    .ok_or(Error::Invalid("This item has no suggested order date."))?;
                let supplier = entry.supplier_id.to_string();
                let line = PurchaseOrderLine {
                    product_id: entry.product_id,
                    product_name: suggestion.product_name.clone(),
                    uqc: suggestion.uqc.clone(),
                    quantity_milli: suggestion.suggested_milli,
                    suggested_order_on,
                    unit_price_paise: prices
                        .query_row(params![p.company(), key, supplier, day.to_string()], |r| {
                            r.get(0)
                        })
                        .optional()?
                        .flatten(),
                };
                groups
                    .entry((entry.supplier_id, entry.location_id))
                    .or_default()
                    .push(line);
            }
        }
        let mut ids = Vec::new();
        for ((supplier, location), mut lines) in groups {
            validate_lines(&lines)?;
            let supplier = supplier.to_string();
            let exists: bool = p.tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM suppliers WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL)",
                params![p.company(),supplier], |r| r.get(0),
            )?;
            if !exists {
                return Err(Error::Invalid(
                    "Select an active supplier from this company for every item.",
                ));
            }
            let location = p.location(location)?;
            lines.sort_by_cached_key(|line| (line.product_name.to_lowercase(), line.product_id));
            let id = Uuid::new_v4().to_string();
            p.tx.execute(
                "INSERT INTO draft_purchase_orders(company_id,id,number,supplier_id,location_id,created_on,updated_at,lines_json)
                 VALUES(?1,?2,(SELECT coalesce(max(number),0)+1 FROM draft_purchase_orders WHERE company_id=?1),?3,?4,?5,?6,?7)",
                params![p.company(),id,supplier,location,day.to_string(),p.stamp,json!(lines).to_string()],
            )?;
            let order = draft(&p.tx, p.company(), &id)?;
            p.audit("draft_purchase_order", &id, json!(order))?;
            ids.push(id);
        }
        p.tx.execute(
            "INSERT INTO draft_purchase_order_requests(company_id,id,request_json,result_json) VALUES(?1,?2,?3,?4)",
            params![p.company(),request_id,request,json!(ids).to_string()],
        )?;
        p.tx.commit()?;
        Ok(ids)
    }

    pub fn purchase_order_drafts(&self) -> Result<Vec<PurchaseOrderDraftSummary>> {
        let account = self.active_account()?;
        let mut query = self.db.prepare(&format!(
            "{DRAFTS} ORDER BY d.updated_at DESC,d.number DESC"
        ))?;
        let rows = query.query_map([account.company_id], summary)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn purchase_order_draft(&self, id: Uuid) -> Result<PurchaseOrderDraft> {
        draft(
            &self.db,
            &self.active_account()?.company_id,
            &id.to_string(),
        )
    }

    pub fn update_purchase_order_draft(
        &mut self,
        input: EditPurchaseOrderDraft,
    ) -> Result<PurchaseOrderDraft> {
        let p = self.begin_posting()?;
        let id = input.id.to_string();
        let old = draft(&p.tx, p.company(), &id)?;
        if old.revision != input.revision {
            return Err(STALE);
        }
        let notes = input.notes.trim();
        if notes.len() > 2000 {
            return Err(Error::Invalid("Use up to 2,000 bytes for the order notes."));
        }
        let mut updates = HashMap::new();
        for update in input.lines {
            if updates.insert(update.product_id, update).is_some() {
                return Err(Error::Invalid(
                    "Each item can appear only once in the draft.",
                ));
            }
        }
        let original = json!(old);
        let lines: Vec<_> = old
            .lines
            .into_iter()
            .filter_map(|mut line| {
                let update = updates.remove(&line.product_id)?;
                line.quantity_milli = update.quantity_milli;
                line.unit_price_paise = update.unit_price_paise;
                Some(line)
            })
            .collect();
        if !updates.is_empty() {
            return Err(Error::Invalid(
                "An edited item is outside this purchase order draft.",
            ));
        }
        validate_lines(&lines)?;
        p.tx.execute(
            "UPDATE draft_purchase_orders SET notes=?1,lines_json=?2,revision=revision+1,updated_at=?3
             WHERE company_id=?4 AND id=?5",
            params![notes,json!(lines).to_string(),p.stamp,p.company(),id],
        )?;
        let updated = draft(&p.tx, p.company(), &id)?;
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "update",
                entity_type: "draft_purchase_order",
                entity_id: &id,
                old: Some(original),
                new: Some(json!(updated)),
                reason: None,
            },
        )?;
        p.tx.commit()?;
        Ok(updated)
    }

    pub fn discard_purchase_order_draft(&mut self, id: Uuid, revision: i64) -> Result<()> {
        let p = self.begin_posting()?;
        let id = id.to_string();
        let old = draft(&p.tx, p.company(), &id)?;
        if revision != old.revision {
            return Err(STALE);
        }
        p.tx.execute(
            "UPDATE draft_purchase_orders SET discarded_at=?1 WHERE company_id=?2 AND id=?3",
            params![p.stamp, p.company(), id],
        )?;
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "delete",
                entity_type: "draft_purchase_order",
                entity_id: &id,
                old: Some(json!(old)),
                new: None,
                reason: None,
            },
        )?;
        p.tx.commit()?;
        Ok(())
    }
}

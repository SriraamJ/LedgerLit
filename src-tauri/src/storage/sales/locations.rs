use super::*;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StockLocation {
    pub(super) id: Option<String>,
    pub(super) name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StockLevel {
    location_id: Option<String>,
    quantity_milli: i64,
    on_hand_milli: i64,
    reserved_milli: i64,
    available_milli: i64,
    value_paise: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransferInput {
    request_id: Uuid,
    product_id: Uuid,
    from_location_id: Option<Uuid>,
    to_location_id: Option<Uuid>,
    date: NaiveDate,
    quantity_milli: i64,
    reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    expiry_picks: Option<Vec<super::stock_picking::PickQuantity>>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StockTransfer {
    id: Uuid,
    quantity_milli: i64,
    value_paise: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    picked_lots: Vec<super::stock_picking::PickedLot>,
}

impl Posting<'_> {
    pub(super) fn location(&self, id: Option<Uuid>) -> Result<Option<String>> {
        let Some(id) = id.map(|id| id.to_string()) else {
            return Ok(None);
        };
        let exists: bool = self.tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM stock_locations WHERE company_id=?1 AND id=?2)",
            params![self.company(), id],
            |row| row.get(0),
        )?;
        if !exists {
            return Err(Error::Invalid("Select a stock location from this company."));
        }
        Ok(Some(id))
    }

    pub(super) fn check_last_movement(&self, product: &str, source: &Source<'_>) -> Result<()> {
        let later: bool = self.tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM stock_movements m
             LEFT JOIN stock_lots l ON l.company_id=m.company_id AND l.id=m.lot_id
             WHERE m.company_id=?1 AND m.product_id=?2 AND m.movement_date>?3 AND l.location_id IS ?4
             AND m.deleted_at IS NULL)",
            params![self.company(),product,source.date,source.location], |row| row.get(0),
        )?;
        if later {
            return Err(Error::Invalid(
                "Choose a date on or after the latest stock movement at the selected location.",
            ));
        }
        Ok(())
    }
}

impl Store {
    pub fn stock_locations(&self) -> Result<Vec<StockLocation>> {
        let user = self.active_account()?;
        let mut query = self
            .db
            .prepare("SELECT id,name FROM stock_locations WHERE company_id=?1 ORDER BY name,id")?;
        let rows = query.query_map([user.company_id], |row| {
            Ok(StockLocation {
                id: row.get(0)?,
                name: row.get(1)?,
            })
        })?;
        let mut locations = vec![StockLocation {
            id: None,
            name: "Main".into(),
        }];
        locations.extend(rows.collect::<rusqlite::Result<Vec<_>>>()?);
        Ok(locations)
    }

    pub fn add_stock_location(&mut self, name: &str) -> Result<Uuid> {
        let p = self.begin_posting()?;
        let name = required(name, 100, "Enter a location name of up to 100 bytes.")?;
        let duplicate: bool = p.tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM stock_locations WHERE company_id=?1 AND name=?2)",
            params![p.company(), name],
            |row| row.get(0),
        )?;
        if duplicate || name.eq_ignore_ascii_case("Main") {
            return Err(Error::Invalid(
                "A stock location with this name already exists.",
            ));
        }
        let id = Uuid::new_v4();
        let key = id.to_string();
        p.tx.execute(
            "INSERT INTO stock_locations(id,company_id,name,created_at) VALUES (?1,?2,?3,?4)",
            params![key, p.company(), name, p.stamp],
        )?;
        p.audit("stock_location", &key, json!({"name": name}))?;
        p.tx.commit()?;
        Ok(id)
    }

    pub fn stock_levels(&self, product_id: Uuid) -> Result<Vec<StockLevel>> {
        let user = self.active_account()?;
        let today = super::quotations::quotation_today().to_string();
        let mut query = self.db.prepare(
            "WITH levels AS (
              SELECT location_id,sum(remaining_milli) quantity,sum(remaining_value_paise) value,
                sum(CASE WHEN received_on<=?3 THEN remaining_milli ELSE 0 END) on_hand
              FROM stock_lots WHERE company_id=?1 AND product_id=?2 AND deleted_at IS NULL AND remaining_milli>0 GROUP BY location_id
             ), holds AS (
              SELECT o.location_id,sum(r.quantity_milli) quantity FROM sales_order_reservations r
              JOIN sales_orders o ON o.company_id=r.company_id AND o.id=r.order_id
              WHERE r.company_id=?1 AND r.product_id=?2 AND o.status='confirmed' AND o.expires_on>=?3 GROUP BY o.location_id
             )
             SELECT l.location_id,l.quantity,l.value,coalesce(h.quantity,0),l.on_hand-coalesce(h.quantity,0),l.on_hand
             FROM levels l LEFT JOIN holds h ON h.location_id IS l.location_id",
        )?;
        let rows = query.query_map(
            params![user.company_id, product_id.to_string(), today],
            |row| {
                Ok(StockLevel {
                    location_id: row.get(0)?,
                    quantity_milli: row.get(1)?,
                    value_paise: row.get(2)?,
                    reserved_milli: row.get(3)?,
                    available_milli: row.get(4)?,
                    on_hand_milli: row.get(5)?,
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn post_stock_transfer(&mut self, input: TransferInput) -> Result<StockTransfer> {
        let p = self.begin_posting()?;
        let id = input.request_id.to_string();
        let request = serde_json::to_string(&input).expect("transfer serializes");
        if let Some((previous, snapshot)) = p.tx.query_row(
            "SELECT request_json,snapshot_json FROM stock_transfers WHERE company_id=?1 AND id=?2",
            params![p.company(),id], |row| Ok((row.get::<_, String>(0)?,row.get::<_, String>(1)?)),
        ).optional()? {
            if previous != request {
                return Err(Error::Invalid("This request ID was already used for a different transfer."));
            }
            return serde_json::from_str(&snapshot).map_err(|_| Error::Invalid("The posted transfer could not be read."));
        }
        let product = input.product_id.to_string();
        let exists: bool = p.tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM products WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL)",
            params![p.company(), product], |row| row.get(0),
        )?;
        if !exists {
            return Err(Error::Invalid("Select a stock item from this company."));
        }
        open_year(&p.tx, p.company(), input.date)?;
        amount(i128::from(input.quantity_milli))?;
        if input.quantity_milli == 0 || input.from_location_id == input.to_location_id {
            return Err(Error::Invalid(
                "Enter a positive quantity and choose two different locations.",
            ));
        }
        let reason = required(&input.reason, 1_000, "Enter a reason for the transfer.")?;
        let from = p.location(input.from_location_id)?;
        let to = p.location(input.to_location_id)?;
        let date = input.date.to_string();
        let source = Source {
            location: from.as_deref(),
            kind: "stock_transfer",
            id: &id,
            date: &date,
        };
        let target = Source {
            location: to.as_deref(),
            kind: "stock_transfer",
            id: &id,
            date: &date,
        };
        p.check_last_movement(&product, &source)?;
        p.check_last_movement(&product, &target)?;
        let (value, picked_lots) = if let Some(picks) = input.expiry_picks.as_deref() {
            p.issue_picked_stock(
                &source,
                &product,
                None,
                input.quantity_milli,
                Some(&target),
                picks,
            )?
        } else {
            (
                p.issue_fifo(&source, &product, None, input.quantity_milli, Some(&target))?,
                Vec::new(),
            )
        };
        let result = StockTransfer {
            id: input.request_id,
            quantity_milli: input.quantity_milli,
            value_paise: value,
            picked_lots,
        };
        let snapshot = json!(result);
        p.tx.execute(
            "INSERT INTO stock_transfers
             (id,company_id,product_id,from_location_id,to_location_id,transfer_date,quantity_milli,value_paise,reason,request_json,snapshot_json,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![id,p.company(),product,from,to,date,result.quantity_milli,value,reason,request,snapshot.to_string(),p.stamp],
        )?;
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "create",
                entity_type: "stock_transfer",
                entity_id: &id,
                old: None,
                new: Some(
                    json!({"productId":product,"fromLocationId":from,"toLocationId":to,"date":date,"transfer":result}),
                ),
                reason: Some(reason),
            },
        )?;
        p.tx.commit()?;
        Ok(result)
    }
}

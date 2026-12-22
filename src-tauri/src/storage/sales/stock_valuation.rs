use std::collections::{BTreeMap, HashMap};

use super::{quotations::quotation_today, *};

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ValuationMethod {
    Fifo,
    WeightedAverage,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValuationInput {
    pub from: NaiveDate,
    pub through: NaiveDate,
    pub method: ValuationMethod,
    pub product_id: Option<Uuid>,
    pub warehouse: Option<String>,
}

#[derive(Clone, Copy, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Balance {
    quantity_milli: i64,
    value_paise: i64,
}

impl Balance {
    fn apply(&mut self, quantity: i64, value: i64) -> Result<()> {
        self.quantity_milli = amount(i128::from(self.quantity_milli) + i128::from(quantity))?;
        self.value_paise = amount(i128::from(self.value_paise) + i128::from(value))?;
        Ok(())
    }

    fn issue(&mut self, quantity: i64) -> Result<i64> {
        if quantity > self.quantity_milli {
            return Err(Error::Invalid(
                "The recorded stock movements have an insufficient opening balance.",
            ));
        }
        let cost = scaled(quantity, self.value_paise, self.quantity_milli)?;
        self.apply(-quantity, -cost)?;
        Ok(cost)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BatchValuation {
    product_id: String,
    product_name: String,
    uqc: Option<String>,
    location_id: Option<String>,
    location_name: String,
    batch_number: Option<i64>,
    received_on: Option<String>,
    opening: Balance,
    closing: Balance,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StockValuation {
    from: NaiveDate,
    through: NaiveDate,
    rows: Vec<BatchValuation>,
}

#[derive(Default)]
struct MovingAverage {
    balance: Balance,
    since_receipt: Balance,
}

impl MovingAverage {
    fn receive(&mut self, quantity: i64, cost: i64) -> Result<()> {
        self.balance.apply(quantity, cost)?;
        self.since_receipt = self.balance;
        Ok(())
    }

    fn issue(&mut self, quantity: i64) -> Result<i64> {
        if quantity > self.balance.quantity_milli {
            return Err(Error::Invalid(
                "The recorded stock movements have an insufficient opening balance.",
            ));
        }
        // Keep the average fixed between receipts. Round the cumulative cost so
        // splitting an issue across several FIFO lots cannot change its value.
        let issued = self.since_receipt.quantity_milli - self.balance.quantity_milli + quantity;
        let cumulative = scaled(
            issued,
            self.since_receipt.value_paise,
            self.since_receipt.quantity_milli,
        )?;
        let cost = cumulative - (self.since_receipt.value_paise - self.balance.value_paise);
        self.balance.apply(-quantity, -cost)?;
        Ok(cost)
    }
}

#[derive(Default)]
struct WarehouseBalance {
    average: MovingAverage,
    batches: BTreeMap<Option<i64>, Balance>,
}

impl WarehouseBalance {
    fn snapshot(&self, method: ValuationMethod) -> Result<BTreeMap<Option<i64>, Balance>> {
        // Allocate rounded cumulative amounts so batch values add up to the exact warehouse balance.
        let mut quantity = 0;
        let mut allocated = 0;
        self.batches
            .iter()
            .filter(|(_, balance)| balance.quantity_milli > 0)
            .map(|(&number, &balance)| {
                let mut value = balance;
                if method == ValuationMethod::WeightedAverage {
                    quantity = add(quantity, balance.quantity_milli)?;
                    let cumulative = scaled(
                        quantity,
                        self.average.balance.value_paise,
                        self.average.balance.quantity_milli,
                    )?;
                    value.value_paise = cumulative - allocated;
                    allocated = cumulative;
                }
                Ok((number, value))
            })
            .collect()
    }
}

#[derive(Default)]
struct ProductValuation {
    locations: BTreeMap<Option<String>, WarehouseBalance>,
    opening: Option<BTreeMap<Option<String>, BTreeMap<Option<i64>, Balance>>>,
    // Every receipt lot retains its original receipt batch through transfers and customer returns.
    origins: HashMap<i64, i64>,
    dates: BTreeMap<i64, String>,
    transfers: HashMap<String, (Option<i64>, Balance)>,
    issues: HashMap<String, (Option<i64>, Balance)>,
}

struct Movement {
    id: String,
    kind: String,
    source: String,
    date: String,
    lot: Option<i64>,
    received_on: Option<String>,
    location: Option<String>,
    quantity: i64,
    value: i64,
    return_of: Option<String>,
    has_return: bool,
}

impl ProductValuation {
    fn post(&mut self, row: Movement, method: ValuationMethod) -> Result<()> {
        let warehouse = self.locations.entry(row.location).or_default();
        let mut batch = row
            .lot
            .map(|number| *self.origins.get(&number).unwrap_or(&number));
        if row.quantity > 0 {
            let cost = if row.kind == "stock_transfer" {
                let (origin, transfer) = self.transfers.remove(&row.source).ok_or(
                    Error::Invalid("A warehouse transfer is missing its original stock issue."),
                )?;
                if transfer.quantity_milli != row.quantity {
                    return Err(Error::Invalid(
                        "A warehouse transfer has inconsistent quantities.",
                    ));
                }
                batch = origin;
                transfer.value_paise
            } else if let Some(issue) = row.return_of {
                let (origin, issued) = self.issues.get_mut(&issue).ok_or(Error::Invalid(
                    "A stock return is missing its original sale issue.",
                ))?;
                batch = *origin;
                issued.issue(row.quantity)?
            } else {
                row.value
            };
            if let Some((lot, origin)) = row.lot.zip(batch) {
                self.origins.insert(lot, origin);
                self.dates
                    .entry(origin)
                    .or_insert_with(|| row.received_on.unwrap_or(row.date));
            }
            if method == ValuationMethod::WeightedAverage {
                warehouse.average.receive(row.quantity, cost)?;
            }
        } else {
            let quantity = -row.quantity;
            let cost = if method == ValuationMethod::WeightedAverage {
                warehouse.average.issue(quantity)?
            } else {
                -row.value
            };
            let issued = Balance {
                quantity_milli: quantity,
                value_paise: cost,
            };
            if row.kind == "stock_transfer" {
                self.transfers.insert(row.source, (batch, issued));
            }
            if row.has_return {
                self.issues.insert(row.id, (batch, issued));
            }
        }
        warehouse
            .batches
            .entry(batch)
            .or_default()
            .apply(row.quantity, row.value)
    }

    fn capture_opening(&mut self, method: ValuationMethod) -> Result<()> {
        if self.opening.is_none() {
            self.opening = Some(
                self.locations
                    .iter()
                    .map(|(id, warehouse)| Ok((id.clone(), warehouse.snapshot(method)?)))
                    .collect::<Result<_>>()?,
            );
        }
        Ok(())
    }

    fn append(
        mut self,
        output: &mut Vec<BatchValuation>,
        input: &ValuationInput,
        product: &Product,
        names: &BTreeMap<Option<String>, String>,
    ) -> Result<()> {
        self.capture_opening(input.method)?;
        let mut opening = self.opening.take().unwrap_or_default();
        for (location, balance) in self.locations {
            if input
                .warehouse
                .as_deref()
                .is_some_and(|id| id != location.as_deref().unwrap_or(""))
            {
                continue;
            }
            let mut combined: BTreeMap<_, _> = opening
                .remove(&location)
                .unwrap_or_default()
                .into_iter()
                .map(|(batch, value)| (batch, (value, Balance::default())))
                .collect();
            for (batch, value) in balance.snapshot(input.method)? {
                combined.entry(batch).or_default().1 = value;
            }
            for (batch_number, (opening, closing)) in combined {
                output.push(BatchValuation {
                    product_id: product.id.clone(),
                    product_name: product.name.clone(),
                    uqc: product.uqc.clone(),
                    location_name: names
                        .get(&location)
                        .cloned()
                        .unwrap_or_else(|| "Unknown warehouse".into()),
                    location_id: location.clone(),
                    batch_number,
                    received_on: batch_number.and_then(|number| self.dates.get(&number).cloned()),
                    opening,
                    closing,
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn weighted_issue_rounding_does_not_depend_on_fifo_fragments() {
    let mut average = MovingAverage::default();
    average.receive(5000, 3).unwrap();
    let first = average.issue(1000).unwrap();
    let second = average.issue(1000).unwrap();
    assert_eq!(first + second, 1);
    assert_eq!(average.balance.value_paise, 2);
    assert_eq!(average.issue(3000).unwrap(), 2);
    assert_eq!(average.balance.value_paise, 0);
}

#[derive(Default)]
struct Product {
    id: String,
    name: String,
    uqc: Option<String>,
}

impl Store {
    pub fn stock_valuation(&self, input: ValuationInput) -> Result<StockValuation> {
        if input.from > input.through || input.through > quotation_today() {
            return Err(Error::Invalid(
                "Choose an opening date on or before the closing date, through today.",
            ));
        }
        let account = self.active_account()?;
        let names: BTreeMap<_, _> = self
            .stock_locations()?
            .into_iter()
            .map(|location| (location.id, location.name))
            .collect();
        if let Some(id) = input.warehouse.as_deref() {
            let location = (!id.is_empty()).then(|| id.to_string());
            if !names.contains_key(&location) {
                return Err(Error::Invalid("Select a warehouse from this company."));
            }
        }
        let mut statement = self.db.prepare(
            "SELECT p.id,p.name,p.filing_uqc,m.id,m.source_type,m.source_id,m.movement_date,
                    l.receipt_sequence,l.received_on,l.location_id,m.quantity_milli,m.value_paise,
                    m.return_of_movement_id, EXISTS(
                      SELECT 1 FROM stock_movements r WHERE r.company_id=m.company_id
                        AND r.return_of_movement_id=m.id AND r.movement_date<=?2 AND r.deleted_at IS NULL
                    )
             FROM stock_movements m
             JOIN products p ON p.company_id=m.company_id AND p.id=m.product_id
             LEFT JOIN stock_lots l ON l.company_id=m.company_id AND l.id=m.lot_id
             WHERE m.company_id=?1 AND m.movement_date<=?2 AND m.deleted_at IS NULL
               AND (?3 IS NULL OR m.product_id=?3)
             ORDER BY m.product_id,m.movement_date,m.rowid"
        )?;
        let from = input.from.to_string();
        let mut data = statement.query(params![
            account.company_id,
            input.through.to_string(),
            input.product_id.map(|id| id.to_string())
        ])?;
        let mut output = Vec::new();
        let mut current = Product::default();
        let mut balances = ProductValuation::default();
        while let Some(row) = data.next()? {
            let id: String = row.get(0)?;
            if id != current.id {
                std::mem::take(&mut balances).append(&mut output, &input, &current, &names)?;
                current = Product {
                    id,
                    name: row.get(1)?,
                    uqc: row.get(2)?,
                };
            }
            let date: String = row.get(6)?;
            if date >= from {
                balances.capture_opening(input.method)?;
            }
            balances.post(
                Movement {
                    id: row.get(3)?,
                    kind: row.get(4)?,
                    source: row.get(5)?,
                    date,
                    lot: row.get(7)?,
                    received_on: row.get(8)?,
                    location: row.get(9)?,
                    quantity: row.get(10)?,
                    value: row.get(11)?,
                    return_of: row.get(12)?,
                    has_return: row.get(13)?,
                },
                input.method,
            )?;
        }
        balances.append(&mut output, &input, &current, &names)?;
        Ok(StockValuation {
            from: input.from,
            through: input.through,
            rows: output,
        })
    }
}

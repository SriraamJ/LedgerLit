use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SupplierInput {
    pub name: String,
    pub state_code: String,
    pub gstin: Option<String>,
    pub billing_address: String,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItcStatus {
    Eligible,
    Ineligible,
    Blocked,
}

impl ItcStatus {
    fn code(self) -> &'static str {
        match self {
            Self::Eligible => "eligible",
            Self::Ineligible => "ineligible",
            Self::Blocked => "blocked",
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PurchaseLineInput {
    pub product_id: Uuid,
    pub quantity_milli: i64,
    pub unit_price_paise: i64,
    #[serde(default)]
    pub discount_paise: i64,
    pub gst_bps: i64,
    pub itc_status: ItcStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supplier_batch_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expiry_date: Option<NaiveDate>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PurchaseInput {
    pub request_id: Uuid,
    pub supplier_id: Uuid,
    pub supplier_reference: String,
    pub bill_date: NaiveDate,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_date: Option<NaiveDate>,
    pub place_of_supply: String,
    pub local_tax: LocalTax,
    pub reverse_charge: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch_id: Option<Uuid>,
    pub lines: Vec<PurchaseLineInput>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostedPurchase {
    pub id: Uuid,
    pub supplier_reference: String,
    pub bill_date: NaiveDate,
    pub net_paise: i64,
    pub gst_paise: i64,
    pub payable_paise: i64,
    pub reverse_charge_paise: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SupplierPurchaseLine {
    id: String,
    bill_id: String,
    bill_date: String,
    reference: String,
    payable_paise: i64,
    product_id: String,
    product_name: String,
    uqc: Option<String>,
    quantity_milli: i64,
    unit_price_paise: i64,
    net_paise: i64,
    cancellation_date: Option<String>,
}

impl Store {
    pub fn supplier_purchase_history(
        &self,
        supplier_id: Uuid,
        through: NaiveDate,
    ) -> Result<Vec<SupplierPurchaseLine>> {
        let account = self.active_account()?;
        if through > super::quotations::quotation_today() {
            return Err(Error::Invalid("Choose an end date on or before today."));
        }
        let supplier = supplier_id.to_string();
        let exists: bool = self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM suppliers WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL)",
            params![account.company_id, supplier],
            |row| row.get(0),
        )?;
        if !exists {
            return Err(Error::Invalid("Select a supplier from this company."));
        }
        let mut query = self.db.prepare(
            "SELECT l.id,b.id,b.bill_date,coalesce(json_extract(b.snapshot_json,'$.supplierReference'),b.reference_key),
                    b.payable_paise,l.product_id,coalesce(json_extract(l.snapshot_json,'$.productName'),p.name),
                    json_extract(l.snapshot_json,'$.uqc'),l.quantity_milli,
                    json_extract(l.snapshot_json,'$.unitPricePaise'),json_extract(l.snapshot_json,'$.netPaise'),c.cancellation_date
             FROM purchase_bills b
             JOIN purchase_lines l ON l.company_id=b.company_id AND l.bill_id=b.id
             JOIN products p ON p.company_id=l.company_id AND p.id=l.product_id
             LEFT JOIN purchase_bill_cancellations c ON c.company_id=b.company_id AND c.bill_id=b.id AND c.cancellation_date<=?3
             WHERE b.company_id=?1 AND b.supplier_id=?2 AND b.bill_date<=?3 AND b.deleted_at IS NULL AND l.deleted_at IS NULL
             ORDER BY b.bill_date DESC,b.created_at DESC,b.rowid DESC,l.position",
        )?;
        let rows = query.query_map(params![account.company_id, supplier, through.to_string()], |row| {
            Ok(SupplierPurchaseLine {
                id: row.get(0)?,
                bill_id: row.get(1)?,
                bill_date: row.get(2)?,
                reference: row.get(3)?,
                payable_paise: row.get(4)?,
                product_id: row.get(5)?,
                product_name: row.get(6)?,
                uqc: row.get(7)?,
                quantity_milli: row.get(8)?,
                unit_price_paise: row.get(9)?,
                net_paise: row.get(10)?,
                cancellation_date: row.get(11)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PurchaseLine<'a> {
    #[serde(flatten)]
    input: &'a PurchaseLineInput,
    product_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    category_name: Option<String>,
    hsn_sac: Option<String>,
    uqc: Option<String>,
    net_paise: i64,
    inventory_value_paise: i64,
    tax: Tax,
}

impl Tax {
    pub(super) fn total(&self) -> Result<i64> {
        self.amounts()
            .into_iter()
            .try_fold(0, |sum, (_, value)| add(sum, value))
    }

    pub(super) fn components(&self) -> [i64; 4] {
        [
            self.cgst_paise,
            self.sgst_paise,
            self.utgst_paise,
            self.igst_paise,
        ]
    }
}

fn purchase_line<'a>(
    p: &Posting<'_>,
    source: &Source<'_>,
    input: &'a PurchaseLineInput,
    interstate: bool,
    local: LocalTax,
) -> Result<PurchaseLine<'a>> {
    for value in [
        input.quantity_milli,
        input.unit_price_paise,
        input.discount_paise,
    ] {
        amount(i128::from(value))?;
    }
    if input.quantity_milli == 0 || !(0..=10_000).contains(&input.gst_bps) {
        return Err(Error::Invalid(
            "Enter a positive purchase quantity and a GST rate from 0 to 10,000 basis points.",
        ));
    }
    let (product_name, opening_date, hsn_sac, uqc): (String, String,Option<String>,Option<String>) = p.tx.query_row(
        "SELECT name,opening_date,filing_hsn,filing_uqc FROM products WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL",
        params![p.company(), input.product_id.to_string()], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)),
    ).optional()?.ok_or(Error::Invalid("A purchase product was not found in this company."))?;
    if opening_date.as_str() > source.date {
        return Err(Error::Invalid(
            "The purchase predates the product's opening stock date.",
        ));
    }
    let net = scaled(input.quantity_milli, input.unit_price_paise, 1_000)? - input.discount_paise;
    if net < 0 {
        return Err(Error::Invalid(
            "A purchase discount exceeds the line price.",
        ));
    }
    let tax = line_tax(net, input.gst_bps, interstate, local)?;
    let inventory_value_paise = match input.itc_status {
        ItcStatus::Eligible => net,
        ItcStatus::Blocked | ItcStatus::Ineligible => add(net, tax.total()?)?,
    };
    Ok(PurchaseLine {
        input,
        product_name,
        category_name: super::business_labels::category(&p.tx,p.company(),&input.product_id.to_string())?,
        hsn_sac,
        uqc,
        net_paise: net,
        inventory_value_paise,
        tax,
    })
}

impl Store {
    pub fn create_supplier(&mut self, input: SupplierInput) -> Result<Uuid> {
        let p = self.begin_posting()?;
        let id = Self::insert_supplier(&p, input)?;
        p.tx.commit()?;
        Ok(id)
    }

    pub(super) fn insert_supplier(p: &Posting<'_>, input: SupplierInput) -> Result<Uuid> {
        state_code(&input.state_code)?;
        let name = required(
            &input.name,
            200,
            "Enter a supplier name of up to 200 bytes.",
        )?;
        let address = required(
            &input.billing_address,
            1_000,
            "Enter a billing address of up to 1,000 bytes.",
        )?;
        let gstin = input
            .gstin
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| gstin(value, &input.state_code))
            .transpose()?;
        let duplicate = p.tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM suppliers WHERE company_id=?1 AND gstin=?2 AND deleted_at IS NULL)",
            params![p.company(), gstin], |row| row.get::<_, bool>(0),
        )?;
        if duplicate {
            return Err(Error::Invalid(
                "A supplier with this GSTIN already exists in this company.",
            ));
        }
        let id = Uuid::new_v4();
        p.tx.execute(
            "INSERT INTO suppliers (id, company_id, name, state_code, gstin, billing_address,
              created_at, updated_at, device_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?7,?8)",
            params![
                id.to_string(),
                p.company(),
                name,
                input.state_code,
                gstin,
                address,
                p.stamp,
                p.device
            ],
        )?;
        p.audit(
            "supplier",
            &id.to_string(),
            json!({"name": name, "stateCode": input.state_code,
            "gstin": gstin, "billingAddress": address}),
        )?;
        Ok(id)
    }

    pub fn post_purchase(&mut self, input: PurchaseInput) -> Result<PostedPurchase> {
        self.post_purchase_transaction(input, None)
    }

    pub fn post_purchase_transaction(
        &mut self,
        input: PurchaseInput,
        draft_revision: Option<i64>,
    ) -> Result<PostedPurchase> {
        let p = self.begin_posting()?;
        let purchase = Self::post_purchase_in(&p, input, draft_revision)?;
        p.tx.commit()?;
        Ok(purchase)
    }

    pub(super) fn post_purchase_in(
        p: &Posting<'_>,
        mut input: PurchaseInput,
        draft_revision: Option<i64>,
    ) -> Result<PostedPurchase> {
        let reference = required(
            &input.supplier_reference,
            64,
            "Enter a supplier bill reference of up to 64 bytes.",
        )?;
        let reference_key = reference.to_ascii_uppercase();
        state_code(&input.place_of_supply)?;
        if input.lines.is_empty() || input.lines.len() > 500 {
            return Err(Error::Invalid("Enter between 1 and 500 purchase lines."));
        }
        for line in &mut input.lines {
            if let Some(batch) = &mut line.supplier_batch_number {
                let trimmed = batch.trim();
                if trimmed.len() > 100 {
                    return Err(Error::Invalid("Enter a supplier batch number of up to 100 bytes."));
                }
                if trimmed.is_empty() {
                    line.supplier_batch_number = None;
                } else {
                    *batch = trimmed.to_owned();
                }
            }
            if line.expiry_date.is_some_and(|date| !(1..=9999).contains(&date.year())) {
                return Err(Error::Invalid("Enter a valid expiry date or leave it blank."));
            }
        }
        let id = input.request_id.to_string();
        let request = serde_json::to_string(&input).expect("purchase input serializes");
        if let Some((previous, snapshot)) = p.tx.query_row(
            "SELECT request_json, snapshot_json FROM purchase_bills WHERE company_id=?1 AND id=?2",
            params![p.company(), id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        ).optional()? {
            if previous != request {
                return Err(Error::Invalid("This request ID was already used for a different purchase."));
            }
            return serde_json::from_str(&snapshot)
                .map_err(|_| Error::Invalid("The saved purchase snapshot could not be read."));
        }
        if let Some(revision) = draft_revision {
            crate::storage::transaction_drafts::consume_draft(
                &p.tx,
                p.company(),
                &id,
                crate::storage::transaction_drafts::DraftKind::Purchase,
                revision,
            )?;
        }
        crate::storage::document_terms::validate_due_date(input.bill_date, input.due_date)?;
        let date = input.bill_date.to_string();
        let location = p.location(input.location_id)?;
        let branch = super::business_labels::label(&p.tx,p.company(),input.branch_id,super::business_labels::LabelKind::Branch)?;
        let source = Source {
            location: location.as_deref(),
            kind: "purchase_bill",
            id: &id,
            date: &date,
        };
        let year = open_year(&p.tx, p.company(), input.bill_date)?;
        let supplier_id = input.supplier_id.to_string();
        let supplier =
            p.tx.query_row(
                "SELECT name, state_code, gstin, billing_address FROM suppliers
             WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL",
                params![p.company(), supplier_id],
                |row| {
                    Ok(Customer {
                        name: row.get(0)?,
                        state_code: row.get(1)?,
                        gstin: row.get(2)?,
                        billing_address: row.get(3)?,
                    })
                },
            )
            .optional()?
            .ok_or(Error::Invalid("Select a supplier from this company."))?;
        let duplicate = p.tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM purchase_bills WHERE company_id=?1 AND supplier_id=?2
             AND year_id=?3 AND reference_key=?4)",
            params![p.company(), supplier_id, year, reference_key],
            |row| row.get::<_, bool>(0),
        )?;
        if duplicate {
            return Err(Error::Invalid(
                "This supplier reference is already posted for the financial year.",
            ));
        }
        let taxpayer: String = p.tx.query_row(
            "SELECT taxpayer_type FROM taxpayer_registrations WHERE company_id=?1 AND effective_on<=?2
             AND deleted_at IS NULL ORDER BY effective_on DESC LIMIT 1",
            params![p.company(), date], |row| row.get(0),
        ).optional()?.ok_or(Error::Invalid("No taxpayer status is recorded for this purchase date."))?;
        if input.reverse_charge && taxpayer == "unregistered" {
            return Err(Error::Invalid(
                "This reverse-charge posting requires a registered buyer.",
            ));
        }
        if taxpayer != "regular"
            && input
                .lines
                .iter()
                .any(|line| line.itc_status == ItcStatus::Eligible)
        {
            return Err(Error::Invalid(
                "Only a regular taxpayer can record potentially eligible ITC.",
            ));
        }
        let interstate = supplier.state_code != input.place_of_supply;
        let mut net = 0;
        let mut inventory = 0;
        let mut gst = Tax::default();
        let mut pending_itc = Tax::default();
        let mut lines = Vec::with_capacity(input.lines.len());
        for line in &input.lines {
            let priced = purchase_line(&p, &source, line, interstate, input.local_tax)?;
            net = add(net, priced.net_paise)?;
            inventory = add(inventory, priced.inventory_value_paise)?;
            gst.add(&priced.tax)?;
            if line.itc_status == ItcStatus::Eligible {
                pending_itc.add(&priced.tax)?;
            }
            lines.push(priced);
        }
        let gst_paise = gst.total()?;
        if gst_paise > 0 && !input.reverse_charge && supplier.gstin.is_none() {
            return Err(Error::Invalid(
                "A supplier GSTIN is required when the supplier charges GST.",
            ));
        }
        let reverse_charge_paise = if input.reverse_charge { gst_paise } else { 0 };
        let result = PostedPurchase {
            id: input.request_id,
            supplier_reference: reference.into(),
            bill_date: input.bill_date,
            net_paise: net,
            gst_paise,
            payable_paise: add(net, gst_paise - reverse_charge_paise)?,
            reverse_charge_paise,
        };
        let mut snapshot = json!(result);
        if let Some(branch) = branch {
            snapshot["branchName"] = json!(branch);
            snapshot["branchId"] = json!(input.branch_id);
        }
        snapshot["supplier"] = json!(supplier);
        snapshot["placeOfSupply"] = json!(input.place_of_supply);
        snapshot["locationId"] = json!(location);
        snapshot["reverseCharge"] = json!(input.reverse_charge);
        snapshot["taxpayerType"] = json!(taxpayer);
        snapshot["tax"] = json!(gst);
        snapshot["pendingItc"] = json!(pending_itc);
        snapshot["lines"] = json!(lines);
        if let Some(due_date) = input.due_date {
            snapshot["dueDate"] = json!(due_date);
        }
        p.tx.execute(
            "INSERT INTO purchase_bills (id, company_id, year_id, supplier_id, reference_key, bill_date,
             reverse_charge, request_json, snapshot_json, net_paise, gst_paise, payable_paise,
             created_at, updated_at, device_id)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?13,?14)",
            params![id, p.company(), year, supplier_id, reference_key, date, input.reverse_charge,
                request, snapshot.to_string(), net, gst_paise, result.payable_paise, p.stamp, p.device],
        )?;
        if let Some(due_date) = input.due_date {
            p.tx.execute(
                "UPDATE purchase_bills SET due_date=?1 WHERE company_id=?2 AND id=?3",
                params![due_date.to_string(), p.company(), id],
            )?;
        }
        for (index, line) in lines.iter().enumerate() {
            let line_id = Uuid::new_v4().to_string();
            let product_id = line.input.product_id.to_string();
            p.tx.execute(
                "INSERT INTO purchase_lines (id, company_id, bill_id, product_id, position,
                 quantity_milli, itc_status, snapshot_json, created_at, updated_at, device_id)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?9,?10)",
                params![
                    line_id,
                    p.company(),
                    id,
                    product_id,
                    (index + 1) as i64,
                    line.input.quantity_milli,
                    line.input.itc_status.code(),
                    json!(line).to_string(),
                    p.stamp,
                    p.device
                ],
            )?;
            let supplier_batch = line.input.supplier_batch_number.is_some() || line.input.expiry_date.is_some();
            if supplier_batch {
                p.tx.execute(
                    "INSERT INTO supplier_stock_batches(company_id,purchase_line_id,supplier_batch_number,expiry_date) VALUES(?1,?2,?3,?4)",
                    params![p.company(),line_id,line.input.supplier_batch_number,line.input.expiry_date.map(|date| date.to_string())],
                )?;
            }
            p.receive_stock(
                &source,
                &product_id,
                Some(&line_id),
                supplier_batch.then_some(line_id.as_str()),
                line.input.quantity_milli,
                line.inventory_value_paise,
            )?;
        }
        let mut journal = vec![
            ("inventory", None, inventory, 0),
            (
                "trade_payables",
                Some(JournalParty::Supplier(&supplier_id)),
                0,
                result.payable_paise,
            ),
        ];
        let itc_accounts = if input.reverse_charge {
            [
                "rcm_cgst_pending_payment",
                "rcm_sgst_pending_payment",
                "rcm_utgst_pending_payment",
                "rcm_igst_pending_payment",
            ]
        } else {
            [
                "input_cgst_pending",
                "input_sgst_pending",
                "input_utgst_pending",
                "input_igst_pending",
            ]
        };
        journal.extend(
            itc_accounts
                .into_iter()
                .zip(pending_itc.components())
                .map(|(account, value)| (account, None, value, 0)),
        );
        if input.reverse_charge {
            let accounts = [
                "rcm_cgst_payable",
                "rcm_sgst_payable",
                "rcm_utgst_payable",
                "rcm_igst_payable",
            ];
            journal.extend(
                accounts
                    .into_iter()
                    .zip(gst.components())
                    .map(|(account, value)| (account, None, 0, value)),
            );
        }
        p.journal(&source, &journal)?;
        p.audit("purchase_bill", &id, snapshot)?;
        Ok(result)
    }

    pub fn purchase_bill(&self, id: Uuid) -> Result<Value> {
        let account = self.active_account()?;
        let (snapshot, supplier, due_date): (String, String, Option<String>) = self
            .db
            .query_row(
                "SELECT CASE WHEN c.bill_id IS NULL THEN b.snapshot_json ELSE json_set(b.snapshot_json,'$.cancellation',
                     json_object('date',c.cancellation_date,'reason',c.reason,'cancelledAt',c.created_at)) END,b.supplier_id,b.due_date
                 FROM purchase_bills b LEFT JOIN purchase_bill_cancellations c ON c.company_id=b.company_id AND c.bill_id=b.id
                 WHERE b.company_id=?1 AND b.id=?2 AND b.deleted_at IS NULL",
                params![account.company_id, id.to_string()],
                |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?)),
            )
            .optional()?
            .ok_or(Error::Invalid(
                "The purchase bill was not found in this company.",
            ))?;
        let mut snapshot: Value = serde_json::from_str(&snapshot)
            .map_err(|_| Error::Invalid("The saved purchase snapshot could not be read."))?;
        snapshot["supplierId"] = json!(supplier);
        snapshot["dueDate"] = json!(due_date);
        corrections::document_links(&self.db, &account.company_id, "purchase", id, &mut snapshot)?;
        Ok(snapshot)
    }
}

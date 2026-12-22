use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartyDetails {
    name: String,
    state_code: String,
    gstin: Option<String>,
    billing_address: String,
    phone: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductImport {
    input: ProductInput,
    hsn: Option<String>,
    uqc: Option<String>,
}

impl Store {
    pub fn save_party_details(
        &mut self,
        kind: &str,
        id: Option<Uuid>,
        input: PartyDetails,
    ) -> Result<Uuid> {
        let p = self.begin_posting()?;
        let id = Self::save_party_in(&p, kind, id, input)?;
        p.tx.commit()?;
        Ok(id)
    }

    pub fn import_customers(&mut self, rows: Vec<PartyDetails>) -> Result<usize> {
        let p = self.begin_posting()?;
        let count = rows.len();
        import_size(count)?;
        for (index, input) in rows.into_iter().enumerate() {
            Self::save_party_in(&p, "customer", None, input)
                .map_err(|error| row_error(index, error))?;
        }
        p.tx.commit()?;
        Ok(count)
    }

    pub fn import_products(&mut self, rows: Vec<ProductImport>) -> Result<usize> {
        let p = self.begin_posting()?;
        let count = rows.len();
        import_size(count)?;
        for (index, row) in rows.into_iter().enumerate() {
            let exists: bool = p.tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM products WHERE company_id=?1 AND name=?2 COLLATE NOCASE AND deleted_at IS NULL)",
                params![p.company(), row.input.name.trim()], |r| r.get(0),
            )?;
            if exists {
                return Err(row_error(
                    index,
                    Error::Invalid("An item with this name already exists."),
                ));
            }
            Self::insert_product(&p, row.input, row.hsn.as_deref(), row.uqc.as_deref(), None)
                .map_err(|error| row_error(index, error))?;
        }
        p.tx.commit()?;
        Ok(count)
    }

    fn save_party_in(
        p: &Posting<'_>,
        kind: &str,
        id: Option<Uuid>,
        input: PartyDetails,
    ) -> Result<Uuid> {
        let table = match kind {
            "customer" => "customers",
            "supplier" => "suppliers",
            _ => return Err(Error::Invalid("Choose customer or supplier.")),
        };
        state_code(&input.state_code)?;
        let name = required(&input.name, 200, "Enter a party name of up to 200 bytes.")?;
        let address = required(
            &input.billing_address,
            1000,
            "Enter a billing address of up to 1,000 bytes.",
        )?;
        let tax_id = input
            .gstin
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| gstin(s, &input.state_code))
            .transpose()?;
        let phone = input.phone.replace(' ', "");
        let digits = phone.strip_prefix("+91").unwrap_or(&phone);
        if digits.len() != 10 || !digits.bytes().all(|c| c.is_ascii_digit()) {
            return Err(Error::Invalid("Enter a 10-digit phone number."));
        }
        let existing_id = id.map(|id| id.to_string()).unwrap_or_default();
        let duplicate: bool = p.tx.query_row(
            &format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE company_id=?1 AND id<>?2 AND deleted_at IS NULL
                AND (gstin=?3 OR (gstin IS NULL AND ?3 IS NULL AND name=?4 COLLATE NOCASE AND state_code=?5 AND phone=?6)))"),
            params![p.company(),existing_id,tax_id,name,input.state_code,phone], |r| r.get(0),
        )?;
        if duplicate {
            return Err(Error::Invalid(
                "A matching party already exists in this company.",
            ));
        }
        let id = match id {
            Some(id) => id,
            None if kind == "customer" => {
                let id = Uuid::new_v4();
                Self::insert_customer(
                    p,
                    id,
                    &CustomerInput {
                        name: name.into(),
                        state_code: input.state_code.clone(),
                        gstin: tax_id.clone(),
                        billing_address: address.into(),
                    },
                )?;
                id
            }
            None => Self::insert_supplier(
                p,
                purchases::SupplierInput {
                    name: name.into(),
                    state_code: input.state_code.clone(),
                    gstin: tax_id.clone(),
                    billing_address: address.into(),
                },
            )?,
        };
        let old: String = p.tx.query_row(
            &format!("SELECT json_object('name',name,'stateCode',state_code,'gstin',gstin,'billingAddress',billing_address,'phone',phone)
              FROM {table} WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL"),
            params![p.company(), id.to_string()], |r| r.get(0),
        )?;
        p.tx.execute(
            &format!("UPDATE {table} SET name=?3,state_code=?4,gstin=?5,billing_address=?6,phone=?7,updated_at=?8,device_id=?9,version=version+1
                WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL"),
            params![p.company(),id.to_string(),name,input.state_code,tax_id,address,phone,p.stamp,p.device],
        )?;
        let current = json!({"name":name,"stateCode":input.state_code,"gstin":tax_id,"billingAddress":address,"phone":phone});
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "update",
                entity_type: kind,
                entity_id: &id.to_string(),
                old: Some(serde_json::from_str(&old).expect("SQLite produces valid JSON")),
                new: Some(current),
                reason: None,
            },
        )?;
        Ok(id)
    }
}

fn import_size(count: usize) -> Result<()> {
    if !(1..=1000).contains(&count) {
        return Err(Error::Invalid("Import between 1 and 1,000 rows."));
    }
    Ok(())
}

fn row_error(index: usize, error: Error) -> Error {
    Error::ImportRow {
        row: index + 2,
        source: Box::new(error),
    }
}

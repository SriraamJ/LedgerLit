use super::*;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LabelKind {
    Branch,
    Employee,
    Category,
}

impl LabelKind {
    fn code(self) -> &'static str {
        match self {
            Self::Branch => "branch",
            Self::Employee => "employee",
            Self::Category => "category",
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BusinessLabel {
    id: String,
    kind: String,
    name: String,
}

pub(super) fn label(
    db: &Connection,
    company: &str,
    id: Option<Uuid>,
    kind: LabelKind,
) -> Result<Option<String>> {
    id.map(|id| {
        db.query_row(
            "SELECT name FROM business_labels WHERE company_id=?1 AND id=?2 AND kind=?3",
            params![company, id.to_string(), kind.code()],
            |r| r.get(0),
        )
        .optional()?
        .ok_or(Error::Invalid("Choose a business label from this company."))
    })
    .transpose()
}

pub(super) fn category(db: &Connection, company: &str, product: &str) -> Result<Option<String>> {
    Ok(db.query_row("SELECT b.name FROM product_categories c JOIN business_labels b ON b.company_id=c.company_id AND b.id=c.category_id
        WHERE c.company_id=?1 AND c.product_id=?2", params![company,product], |r| r.get(0)).optional()?)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductCategory {
    product_id: String,
    category_id: String,
}

impl Store {
    pub fn business_labels(&self) -> Result<Vec<BusinessLabel>> {
        let account = self.active_account()?;
        let mut query = self.db.prepare("SELECT id,kind,name FROM business_labels WHERE company_id=?1 ORDER BY kind,name COLLATE NOCASE")?;
        let rows = query.query_map([account.company_id], |r| {
            Ok(BusinessLabel {
                id: r.get(0)?,
                kind: r.get(1)?,
                name: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_business_label(&mut self, kind: LabelKind, name: &str) -> Result<()> {
        let name = required(name, 100, "Enter a name of up to 100 bytes.")?;
        let p = self.begin_posting()?;
        let id = Uuid::new_v4().to_string();
        let changed = p.tx.execute(
            "INSERT INTO business_labels(company_id,id,kind,name) VALUES(?1,?2,?3,?4)
              ON CONFLICT(company_id,kind,name) DO NOTHING",
            params![p.company(), id, kind.code(), name],
        )?;
        if changed != 0 {
            p.audit(
                "business_label",
                &id,
                json!({"kind":kind.code(),"name":name}),
            )?;
        }
        p.tx.commit()?;
        Ok(())
    }

    pub fn product_categories(&self) -> Result<Vec<ProductCategory>> {
        let account = self.active_account()?;
        let mut query = self
            .db
            .prepare("SELECT product_id,category_id FROM product_categories WHERE company_id=?1")?;
        let rows = query.query_map([account.company_id], |r| {
            Ok(ProductCategory {
                product_id: r.get(0)?,
                category_id: r.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn assign_product_category(
        &mut self,
        product: Uuid,
        category_id: Option<Uuid>,
    ) -> Result<()> {
        let p = self.begin_posting()?;
        let product = product.to_string();
        let exists: bool = p.tx.query_row("SELECT EXISTS(SELECT 1 FROM products WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL)",
            params![p.company(),product], |r| r.get(0))?;
        if !exists {
            return Err(Error::Invalid("Choose a product from this company."));
        }
        let name = label(&p.tx, p.company(), category_id, LabelKind::Category)?;
        let before = category(&p.tx, p.company(), &product)?;
        if name != before {
            if let Some(id) = category_id {
                p.tx.execute("INSERT INTO product_categories(company_id,product_id,category_id) VALUES(?1,?2,?3)
                    ON CONFLICT(company_id,product_id) DO UPDATE SET category_id=excluded.category_id",
                    params![p.company(),product,id.to_string()])?;
            } else {
                p.tx.execute(
                    "DELETE FROM product_categories WHERE company_id=?1 AND product_id=?2",
                    params![p.company(), product],
                )?;
            }
            append_audit(
                &p.tx,
                &p.owner,
                &p.stamp,
                p.device,
                AuditChange {
                    action: "update",
                    entity_type: "product_category",
                    entity_id: &product,
                    old: Some(json!(before)),
                    new: Some(json!(name)),
                    reason: None,
                },
            )?;
        }
        p.tx.commit()?;
        Ok(())
    }
}

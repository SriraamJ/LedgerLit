use super::{
    business_labels::{label, LabelKind},
    customer_billing::customer_exists,
    quotations::quotation_today,
    *,
};

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FollowUpKind {
    Sales,
    Quotation,
    Payment,
}

impl FollowUpKind {
    fn code(self) -> &'static str {
        match self {
            Self::Sales => "sales",
            Self::Quotation => "quotation",
            Self::Payment => "payment",
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FollowUpInput {
    id: Uuid,
    customer_id: Uuid,
    revision: Option<i64>,
    kind: FollowUpKind,
    reference: String,
    due_on: NaiveDate,
    employee_id: Option<Uuid>,
    completed: bool,
    remark: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomerFollowUp {
    id: String,
    customer_id: String,
    customer_name: String,
    kind: String,
    reference: String,
    due_on: String,
    employee_id: Option<String>,
    employee_name: Option<String>,
    completed: bool,
    revision: i64,
    remark: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FollowUpHistory {
    revision: i64,
    date: String,
    author: String,
    remark: String,
    due_on: String,
    employee_name: Option<String>,
    completed: bool,
}

impl Store {
    pub fn customer_follow_ups(
        &self,
        customer: Option<Uuid>,
        due_only: bool,
    ) -> Result<Vec<CustomerFollowUp>> {
        let account = self.active_account()?;
        let mut query=self.db.prepare(
            "SELECT f.id,f.customer_id,c.name,f.kind,f.reference,f.due_on,f.employee_id,b.name,f.status='completed',f.revision,h.remark
             FROM customer_follow_ups f JOIN customers c ON c.company_id=f.company_id AND c.id=f.customer_id
             LEFT JOIN business_labels b ON b.company_id=f.company_id AND b.id=f.employee_id
             JOIN customer_follow_up_history h ON h.company_id=f.company_id AND h.follow_up_id=f.id AND h.revision=f.revision
             WHERE f.company_id=?1 AND c.deleted_at IS NULL AND (?2 IS NULL OR f.customer_id=?2)
               AND (NOT ?3 OR (f.status='open' AND f.due_on<=?4))
             ORDER BY f.status='completed',f.due_on,f.id",
        )?;
        let records = query.query_map(
            params![
                account.company_id,
                customer.map(|id| id.to_string()),
                due_only,
                quotation_today().to_string()
            ],
            |r| {
                Ok(CustomerFollowUp {
                    id: r.get(0)?,
                    customer_id: r.get(1)?,
                    customer_name: r.get(2)?,
                    kind: r.get(3)?,
                    reference: r.get(4)?,
                    due_on: r.get(5)?,
                    employee_id: r.get(6)?,
                    employee_name: r.get(7)?,
                    completed: r.get(8)?,
                    revision: r.get(9)?,
                    remark: r.get(10)?,
                })
            },
        )?;
        Ok(records.collect::<rusqlite::Result<_>>()?)
    }

    pub fn customer_follow_up_history(&self, id: Uuid) -> Result<Vec<FollowUpHistory>> {
        let account = self.active_account()?;
        let mut query=self.db.prepare("SELECT revision,date,author,remark,due_on,employee_name,status='completed'
            FROM customer_follow_up_history WHERE company_id=?1 AND follow_up_id=?2 ORDER BY revision DESC")?;
        let rows = query.query_map(params![account.company_id, id.to_string()], |r| {
            Ok(FollowUpHistory {
                revision: r.get(0)?,
                date: r.get(1)?,
                author: r.get(2)?,
                remark: r.get(3)?,
                due_on: r.get(4)?,
                employee_name: r.get(5)?,
                completed: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn save_customer_follow_up(&mut self, input: FollowUpInput) -> Result<()> {
        let p = self.begin_posting()?;
        let customer = input.customer_id.to_string();
        customer_exists(&p.tx, p.company(), &customer)?;
        let remark = required(
            &input.remark,
            2000,
            "Enter a follow-up remark of up to 2,000 bytes.",
        )?;
        let reference = input.reference.trim();
        if reference.len() > 120 || !(2017..=9999).contains(&input.due_on.year()) {
            return Err(Error::Invalid(
                "Enter a valid follow-up date and a reference of up to 120 bytes.",
            ));
        }
        let employee = label(&p.tx, p.company(), input.employee_id, LabelKind::Employee)?;
        let employee_id = input.employee_id.map(|id| id.to_string());
        let status = if input.completed { "completed" } else { "open" };
        let id = input.id.to_string();
        let due = input.due_on.to_string();
        let (revision, changed) = if let Some(previous) = input.revision {
            let changed=p.tx.execute("UPDATE customer_follow_ups SET kind=?1,reference=?2,due_on=?3,employee_id=?4,status=?5,
                revision=revision+1 WHERE company_id=?6 AND id=?7 AND customer_id=?8 AND revision=?9",
                params![input.kind.code(),reference,due,employee_id,status,p.company(),id,customer,previous])?;
            (previous + 1, changed)
        } else {
            let changed=p.tx.execute("INSERT INTO customer_follow_ups(company_id,id,customer_id,kind,reference,due_on,employee_id,status,revision)
                VALUES(?1,?2,?3,?4,?5,?6,?7,?8,1) ON CONFLICT(company_id,id) DO NOTHING",
                params![p.company(),id,customer,input.kind.code(),reference,due,employee_id,status])?;
            (1, changed)
        };
        if changed == 0 {
            return Err(Error::Invalid(
                "This follow-up changed. Reload it before saving.",
            ));
        }
        p.tx.execute("INSERT INTO customer_follow_up_history(company_id,follow_up_id,revision,date,author,remark,due_on,employee_name,status)
            VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",params![p.company(),id,revision,p.stamp,p.owner.display_name,remark,due,employee,status])?;
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: if revision == 1 { "create" } else { "update" },
                entity_type: "customer_follow_up",
                entity_id: &id,
                old: None,
                new: Some(
                    json!({"customerId":customer,"kind":input.kind,"dueOn":due,"employee":employee,"status":status,"remark":remark}),
                ),
                reason: None,
            },
        )?;
        p.tx.commit()?;
        Ok(())
    }
}

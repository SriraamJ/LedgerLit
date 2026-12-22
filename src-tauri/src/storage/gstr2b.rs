use super::*;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconciliationPurchase {
    id: String,
    gstin: Option<String>,
    supplier: String,
    reference: String,
    date: String,
    taxable_paise: i64,
    igst_paise: i64,
    cgst_paise: i64,
    sgst_paise: i64,
    cess_paise: i64,
    reverse_charge: bool,
    kind: &'static str,
}

impl Store {
    pub fn reconciliation_purchases(
        &self,
        company_id: &str,
        from: NaiveDate,
        through: NaiveDate,
    ) -> Result<Vec<ReconciliationPurchase>> {
        let account = self.active_account()?;
        if account.company_id != company_id {
            return Err(Error::Invalid(
                "The active company changed. Open GSTR-2B again.",
            ));
        }
        period_month(from.with_day(1).expect("a month has a first day"))?;
        period_month(through.with_day(1).expect("a month has a first day"))?;
        if from > through {
            return Err(Error::Invalid("Choose a valid purchase date range."));
        }
        let mut query = self.db.prepare(
            "SELECT id,json_extract(snapshot_json,'$.supplier.gstin'),
              coalesce(json_extract(snapshot_json,'$.supplier.name'),'Supplier'),
              json_extract(snapshot_json,'$.supplierReference'),bill_date,net_paise,
              json_extract(snapshot_json,'$.tax.igstPaise'),json_extract(snapshot_json,'$.tax.cgstPaise'),
              coalesce(json_extract(snapshot_json,'$.tax.sgstPaise'),0)+coalesce(json_extract(snapshot_json,'$.tax.utgstPaise'),0),
              reverse_charge,0
             FROM purchase_bills b WHERE company_id=?1 AND bill_date BETWEEN ?2 AND ?3 AND deleted_at IS NULL
              AND NOT EXISTS(SELECT 1 FROM purchase_bill_cancellations x WHERE x.company_id=b.company_id AND x.bill_id=b.id AND x.cancellation_date<=?3)
             UNION ALL
             SELECT n.id,json_extract(b.snapshot_json,'$.supplier.gstin'),coalesce(json_extract(b.snapshot_json,'$.supplier.name'),'Supplier'),
                n.reference,n.note_date,json_extract(n.snapshot_json,'$.netPaise'),
                json_extract(n.credited_tax_json,'$.igstPaise'),json_extract(n.credited_tax_json,'$.cgstPaise'),
                json_extract(n.credited_tax_json,'$.sgstPaise')+json_extract(n.credited_tax_json,'$.utgstPaise'),0,1
             FROM purchase_credit_notes n JOIN purchase_bills b ON b.company_id=n.company_id AND b.id=n.bill_id
             WHERE n.company_id=?1 AND n.note_date BETWEEN ?2 AND ?3 AND b.deleted_at IS NULL
             ORDER BY 5,1",
        )?;
        let rows = query.query_map(
            params![account.company_id, from.to_string(), through.to_string()],
            |row| {
                Ok(ReconciliationPurchase {
                    id: row.get(0)?,
                    gstin: row.get(1)?,
                    supplier: row.get(2)?,
                    reference: row.get(3)?,
                    date: row.get(4)?,
                    taxable_paise: row.get(5)?,
                    igst_paise: row.get(6)?,
                    cgst_paise: row.get(7)?,
                    sgst_paise: row.get(8)?,
                    cess_paise: 0,
                    reverse_charge: row.get(9)?,
                    kind: if row.get::<_, bool>(10)? {
                        "credit_note"
                    } else {
                        "invoice"
                    },
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

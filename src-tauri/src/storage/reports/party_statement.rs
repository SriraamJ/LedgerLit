use super::*;

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PartyKind {
    Customer,
    Supplier,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PartyStatementRow {
    date: String,
    kind: String,
    document_id: String,
    reference: Option<String>,
    debit_paise: i64,
    credit_paise: i64,
    balance_paise: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartyStatement {
    company_name: String,
    party_name: String,
    kind: PartyKind,
    from: NaiveDate,
    through: NaiveDate,
    opening_paise: i64,
    closing_paise: i64,
    advance_available_paise: Option<i64>,
    rows: Vec<PartyStatementRow>,
}

impl Store {
    pub fn party_statement(
        &self,
        party_id: Uuid,
        kind: PartyKind,
        from: NaiveDate,
        through: NaiveDate,
    ) -> Result<PartyStatement> {
        let account = self.active_account()?;
        validate_range(from, through)?;
        let db = self.db.unchecked_transaction()?;
        let company = &account.company_id;
        let id = party_id.to_string();
        let (table, condition, sign) = match kind {
            PartyKind::Customer => ("customers", "j.party_id=?2 AND j.account_code IN ('trade_receivables','customer_refunds_payable','customer_advances')", 1_i128),
            PartyKind::Supplier => ("suppliers", "j.supplier_id=?2 AND j.account_code IN ('trade_payables','supplier_credits_receivable')", -1_i128),
        };
        let (company_name, party_name) = db
            .query_row(
                &format!(
                    "SELECT coalesce(c.trade_name,c.legal_name),p.name FROM {table} p
                      JOIN companies c ON c.id=p.company_id
                      WHERE p.company_id=?1 AND p.id=?2 AND p.deleted_at IS NULL"
                ),
                params![company, id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or(Error::Invalid("Select a party from this company."))?;
        let opening: i64 = db.query_row(
            &format!("SELECT coalesce(sum(j.debit_paise-j.credit_paise),0) FROM journal_lines j
                      WHERE j.company_id=?1 AND {condition} AND j.posting_date<?3 AND j.deleted_at IS NULL"),
            params![company, id, from.to_string()], |row| row.get(0),
        )?;
        let opening = sign * i128::from(opening);
        let mut running = opening;
        let mut entries = Vec::new();
        {
            let mut query = db.prepare(&format!(
                "SELECT j.posting_date,CASE WHEN ss.mode IS NOT NULL THEN 'supplier_refund'
                      WHEN ss.id IS NOT NULL THEN 'supplier_credit_application' ELSE j.source_type END,j.source_id,
                        coalesce(s.invoice_number,n.note_number,json_extract(b.snapshot_json,'$.supplierReference'),CASE WHEN j.source_type='payment_reversal' THEN 'Payment reversal' || coalesce(' · ' || p.reference,'') ELSE p.reference END,
                            rn.note_number || coalesce(' · ' || r.reference,''),a.reference,ai.invoice_number,pc.reference,ob.reference,
                            sn.reference || coalesce(' · Bill ' || json_extract(tb.snapshot_json,'$.supplierReference'),'')
                                         || coalesce(' · ' || ss.reference,'')),
                        sum(j.debit_paise),sum(j.credit_paise)
                 FROM journal_lines j
                 LEFT JOIN sales_invoices s ON j.source_type IN ('sales_invoice','sales_invoice_cancellation') AND s.company_id=j.company_id AND s.id=j.source_id
                 LEFT JOIN sales_credit_notes n ON j.source_type='sales_credit_note' AND n.company_id=j.company_id AND n.id=j.source_id
                 LEFT JOIN purchase_bills b ON j.source_type IN ('purchase_bill','purchase_bill_cancellation') AND b.company_id=j.company_id AND b.id=j.source_id
                 LEFT JOIN purchase_credit_notes pc ON j.source_type='purchase_credit_note' AND pc.company_id=j.company_id AND pc.id=j.source_id
                 LEFT JOIN party_opening_balances ob ON j.source_type='party_opening_balance' AND ob.company_id=j.company_id AND ob.id=j.source_id
                 LEFT JOIN supplier_credit_settlements ss ON j.source_type='supplier_credit_settlement' AND ss.company_id=j.company_id AND ss.id=j.source_id
                 LEFT JOIN purchase_credit_notes sn ON sn.company_id=ss.company_id AND sn.id=ss.credit_note_id
                 LEFT JOIN purchase_bills tb ON tb.company_id=ss.company_id AND tb.id=ss.target_bill_id
                 LEFT JOIN payments p ON j.source_type IN ('payment','payment_reversal') AND p.company_id=j.company_id AND p.id=j.source_id
                 LEFT JOIN customer_refunds r ON j.source_type='customer_refund' AND r.company_id=j.company_id AND r.id=j.source_id
                 LEFT JOIN sales_credit_notes rn ON rn.company_id=r.company_id AND rn.id=r.credit_note_id
                 LEFT JOIN customer_advances a ON j.source_type='customer_advance' AND a.company_id=j.company_id AND a.id=j.source_id
                 LEFT JOIN customer_advance_applications x ON j.source_type='customer_advance_application' AND x.company_id=j.company_id AND x.id=j.source_id
                 LEFT JOIN sales_invoices ai ON ai.company_id=x.company_id AND ai.id=x.invoice_id
                 WHERE j.company_id=?1 AND {condition} AND j.posting_date BETWEEN ?3 AND ?4 AND j.deleted_at IS NULL
                 GROUP BY j.posting_date,j.source_type,j.source_id
                 ORDER BY j.posting_date,min(j.created_at),min(j.rowid),j.source_id"
            ))?;
            let mut rows =
                query.query(params![company, id, from.to_string(), through.to_string()])?;
            while let Some(row) = rows.next()? {
                let debit = i128::from(row.get::<_, i64>(4)?);
                let credit = i128::from(row.get::<_, i64>(5)?);
                running += sign * (debit - credit);
                entries.push(PartyStatementRow {
                    date: row.get(0)?,
                    kind: row.get(1)?,
                    document_id: row.get(2)?,
                    reference: row.get(3)?,
                    debit_paise: value(debit)?,
                    credit_paise: value(credit)?,
                    balance_paise: value(running)?,
                });
            }
        }
        let advance_available_paise = if matches!(kind, PartyKind::Customer) {
            let available: i64 = db.query_row(
                "SELECT coalesce(sum(credit_paise-debit_paise),0) FROM journal_lines WHERE company_id=?1
                 AND party_id=?2 AND account_code='customer_advances' AND posting_date<=?3 AND deleted_at IS NULL",
                params![company,id,through.to_string()], |row| row.get(0),
            )?;
            Some(value(i128::from(available))?)
        } else {
            None
        };
        db.commit()?;
        Ok(PartyStatement {
            company_name,
            party_name,
            kind,
            from,
            through,
            opening_paise: value(opening)?,
            closing_paise: value(running)?,
            advance_available_paise,
            rows: entries,
        })
    }
}

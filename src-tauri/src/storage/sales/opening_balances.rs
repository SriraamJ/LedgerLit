use crate::storage::reports::PartyKind;

use super::*;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpeningBalanceInput {
    party_id: Uuid,
    kind: PartyKind,
    date: NaiveDate,
    amount_paise: i64,
    reference: String,
}

impl Store {
    pub fn record_opening_balance(&mut self, input: OpeningBalanceInput) -> Result<()> {
        let p = self.begin_posting()?;
        open_year(&p.tx, p.company(), input.date)?;
        amount(i128::from(input.amount_paise))?;
        if input.amount_paise == 0 {
            return Err(Error::Invalid("Enter a positive opening balance."));
        }
        let reference = required(
            &input.reference,
            120,
            "Enter a reference from the previous books.",
        )?;
        let date = input.date.to_string();
        let party = input.party_id.to_string();
        let (table, column, customer, supplier, entries) = match input.kind {
            PartyKind::Customer => (
                "customers",
                "party_id",
                Some(&party),
                None,
                [
                    (
                        "trade_receivables",
                        Some(JournalParty::Customer(&party)),
                        input.amount_paise,
                        0,
                    ),
                    ("opening_equity", None, 0, input.amount_paise),
                ],
            ),
            PartyKind::Supplier => (
                "suppliers",
                "supplier_id",
                None,
                Some(&party),
                [
                    (
                        "trade_payables",
                        Some(JournalParty::Supplier(&party)),
                        0,
                        input.amount_paise,
                    ),
                    ("opening_equity", None, input.amount_paise, 0),
                ],
            ),
        };
        let exists: bool = p.tx.query_row(
            &format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL)"),
            params![p.company(),party], |row| row.get(0),
        )?;
        if !exists {
            return Err(Error::Invalid("Select a party from this company."));
        }
        let earlier: bool = p.tx.query_row(
            &format!(
                "SELECT EXISTS(SELECT 1 FROM journal_lines WHERE company_id=?1 AND {column}=?2
             AND posting_date<?3 AND deleted_at IS NULL)"
            ),
            params![p.company(), party, date],
            |row| row.get(0),
        )?;
        if earlier {
            return Err(Error::Invalid(
                "Choose an opening date on or before the party's first posting.",
            ));
        }
        let id = Uuid::new_v4().to_string();
        let inserted = p.tx.execute(
            "INSERT INTO party_opening_balances(id,company_id,customer_id,supplier_id,opening_date,reference,amount_paise)
             VALUES(?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(company_id,customer_id) DO NOTHING ON CONFLICT(company_id,supplier_id) DO NOTHING",
            params![id,p.company(),customer,supplier,date,reference,input.amount_paise],
        )?;
        if inserted == 0 {
            return Err(Error::Invalid(
                "An opening balance is already recorded for this party.",
            ));
        }
        let source = Source {
            location: None,
            kind: "party_opening_balance",
            id: &id,
            date: &date,
        };
        p.journal(&source, &entries)?;
        p.audit("party_opening_balance", &id, json!(input))?;
        p.tx.commit()?;
        Ok(())
    }
}

use std::collections::{HashMap, HashSet};

use super::{payments::PaymentMode, *};

const CASH: [&str; 4] = [
    "gst_cash_cgst",
    "gst_cash_sgst",
    "gst_cash_utgst",
    "gst_cash_igst",
];
const PAYABLE: [&str; 4] = [
    "rcm_cgst_payable",
    "rcm_sgst_payable",
    "rcm_utgst_payable",
    "rcm_igst_payable",
];
const UNPAID_ITC: [&str; 4] = [
    "rcm_cgst_pending_payment",
    "rcm_sgst_pending_payment",
    "rcm_utgst_pending_payment",
    "rcm_igst_pending_payment",
];
pub(super) const PENDING_ITC: [&str; 4] = [
    "input_cgst_pending",
    "input_sgst_pending",
    "input_utgst_pending",
    "input_igst_pending",
];

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CashDeposit {
    request_id: Uuid,
    date: NaiveDate,
    mode: PaymentMode,
    reference: String,
    tax: Tax,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settlement {
    request_id: Uuid,
    date: NaiveDate,
    reference: String,
    allocations: Vec<BillAllocation>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BillAllocation {
    bill_id: Uuid,
    tax: Tax,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BillBalance {
    pub(super) id: String,
    date: String,
    reference: String,
    supplier: String,
    charged: Tax,
    paid: Tax,
    outstanding: Tax,
    #[serde(skip)]
    eligible: Tax,
}

impl BillBalance {
    pub(super) fn released_itc(&self) -> Result<Tax> {
        let mut released = [0; 4];
        for (index, ((charge, paid), eligible)) in self
            .charged
            .components()
            .into_iter()
            .zip(self.paid.components())
            .zip(self.eligible.components())
            .enumerate()
        {
            if charge != 0 {
                released[index] = scaled(paid, eligible, charge)?;
            }
        }
        Ok(Tax::from_components(released))
    }
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReverseChargeStatus {
    cash: Tax,
    bills: Vec<BillBalance>,
}

fn reference(value: &str) -> Result<&str> {
    let value = required(
        value,
        120,
        "Enter a GST Portal reference of up to 120 bytes.",
    )?;
    if value.chars().any(char::is_control) {
        return Err(Error::Invalid(
            "The GST Portal reference contains invalid characters.",
        ));
    }
    Ok(value)
}

fn record(
    p: &Posting<'_>,
    id: &str,
    date: &str,
    kind: &str,
    reference: &str,
    request: &Value,
) -> Result<bool> {
    let previous: Option<String> =
        p.tx.query_row(
            "SELECT request_json FROM rcm_transactions WHERE company_id=?1 AND id=?2",
            params![p.company(), id],
            |row| row.get(0),
        )
        .optional()?;
    let payload = request.to_string();
    if let Some(previous) = previous {
        if previous == payload {
            return Ok(false);
        }
        return Err(Error::Invalid(
            "This request ID was already used for a different GST payment.",
        ));
    }
    let written = p.tx.execute(
        "INSERT INTO rcm_transactions(id,company_id,posting_date,kind,reference,reference_key,request_json)
         VALUES (?1,?2,?3,?4,?5,?6,?7)
         ON CONFLICT(company_id,kind,reference_key) DO NOTHING",
        params![id,p.company(),date,kind,reference,reference.to_ascii_uppercase(),payload],
    )?;
    if written == 0 {
        return Err(Error::Invalid(
            "This GST Portal reference is already recorded.",
        ));
    }
    Ok(true)
}

fn cash_balance(db: &Connection, company: &str, date: &str, account: &str) -> Result<(i64, bool)> {
    Ok(db.query_row(
        "SELECT coalesce(sum(CASE WHEN posting_date<=?3 THEN debit_paise-credit_paise ELSE 0 END),0),
                coalesce(max(posting_date>?3 AND credit_paise>0),0)
         FROM journal_lines WHERE company_id=?1 AND account_code=?2 AND deleted_at IS NULL",
        params![company, account, date], |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

pub(super) fn bills(db: &Connection, company: &str, date: &str) -> Result<Vec<BillBalance>> {
    let mut query = db.prepare(
        "WITH paid AS (
           SELECT a.bill_id,sum(a.cgst_paise) cgst,sum(a.sgst_paise) sgst,sum(a.utgst_paise) utgst,sum(a.igst_paise) igst
           FROM rcm_settlement_allocations a
           JOIN rcm_transactions t ON t.company_id=a.company_id AND t.id=a.settlement_id
           WHERE a.company_id=?1 AND t.posting_date<=?2 GROUP BY a.bill_id
         )
         SELECT b.id,b.bill_date,json_extract(b.snapshot_json,'$.supplierReference'),
                json_extract(b.snapshot_json,'$.supplier.name'),json_extract(b.snapshot_json,'$.tax'),
                json_extract(b.snapshot_json,'$.pendingItc'),
                coalesce(p.cgst,0),coalesce(p.sgst,0),coalesce(p.utgst,0),coalesce(p.igst,0)
         FROM purchase_bills b LEFT JOIN paid p ON p.bill_id=b.id
         WHERE b.company_id=?1 AND b.reverse_charge=1 AND b.gst_paise>0
           AND b.bill_date<=?2 AND b.deleted_at IS NULL ORDER BY b.bill_date,b.id",
    )?;
    let mut rows = query.query(params![company, date])?;
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        let decode = |index| -> Result<Tax> {
            let raw: String = row.get(index)?;
            serde_json::from_str(&raw)
                .map_err(|_| Error::Invalid("The purchase bill tax amounts could not be read."))
        };
        let charged = decode(4)?;
        let eligible = decode(5)?;
        let paid = Tax::from_components([row.get(6)?, row.get(7)?, row.get(8)?, row.get(9)?]);
        let mut outstanding = [0; 4];
        for (index, ((charge, paid), eligible)) in charged
            .components()
            .into_iter()
            .zip(paid.components())
            .zip(eligible.components())
            .enumerate()
        {
            if !(0..=charge).contains(&paid) || !(0..=charge).contains(&eligible) {
                return Err(Error::Invalid(
                    "The recorded reverse-charge bill balances are inconsistent.",
                ));
            }
            outstanding[index] = charge - paid;
        }
        result.push(BillBalance {
            id: row.get(0)?,
            date: row.get(1)?,
            reference: row.get(2)?,
            supplier: row.get(3)?,
            charged,
            paid,
            outstanding: Tax::from_components(outstanding),
            eligible,
        });
    }
    Ok(result)
}

impl Store {
    pub fn reverse_charge_status(&self, as_of: NaiveDate) -> Result<ReverseChargeStatus> {
        let company = self.active_account()?.company_id;
        let snapshot = self.db.unchecked_transaction()?;
        let date = as_of.to_string();
        let mut cash = [0; 4];
        for (index, account) in CASH.iter().enumerate() {
            cash[index] = cash_balance(&snapshot, &company, &date, account)?.0;
        }
        let bills = bills(&snapshot, &company, &date)?;
        snapshot.commit()?;
        Ok(ReverseChargeStatus {
            cash: Tax::from_components(cash),
            bills,
        })
    }

    pub fn record_gst_cash_deposit(&mut self, input: CashDeposit) -> Result<()> {
        let p = self.begin_posting()?;
        let reference = reference(&input.reference)?;
        let id = input.request_id.to_string();
        let date = input.date.to_string();
        let request = json!(input);
        if !record(&p, &id, &date, "deposit", reference, &request)? {
            return Ok(());
        }
        open_year(&p.tx, p.company(), input.date)?;
        let components = input.tax.components();
        for component in components {
            amount(i128::from(component))?;
        }
        let total = input.tax.total()?;
        if total == 0 {
            return Err(Error::Invalid("Enter a positive deposit amount."));
        }
        let mut journal: Vec<JournalEntry<'_>> = CASH
            .into_iter()
            .zip(components)
            .map(|(account, value)| (account, None, value, 0))
            .collect();
        journal.push((input.mode.account(), None, 0, total));
        p.journal(
            &Source {
                location: None,
                kind: "gst_cash_deposit",
                id: &id,
                date: &date,
            },
            &journal,
        )?;
        p.audit("gst_cash_deposit", &id, request)?;
        p.tx.commit()?;
        Ok(())
    }

    pub fn post_rcm_settlement(&mut self, input: Settlement) -> Result<()> {
        let p = self.begin_posting()?;
        let reference = reference(&input.reference)?;
        let id = input.request_id.to_string();
        let date = input.date.to_string();
        let request = json!({"settlement":input});
        if !record(&p, &id, &date, "settlement", reference, &request)? {
            return Ok(());
        }
        open_year(&p.tx, p.company(), input.date)?;
        if input.allocations.is_empty() || input.allocations.len() > 500 {
            return Err(Error::Invalid(
                "Allocate the settlement to between 1 and 500 purchase bills.",
            ));
        }
        let available: HashMap<_, _> = bills(&p.tx, p.company(), &date)?
            .into_iter()
            .map(|bill| (bill.id.clone(), bill))
            .collect();
        let mut seen = HashSet::new();
        let mut settled = [0; 4];
        let mut released = [0; 4];
        for allocation in &input.allocations {
            if !seen.insert(allocation.bill_id) {
                return Err(Error::Invalid(
                    "Include each purchase bill only once in a settlement.",
                ));
            }
            let bill_id = allocation.bill_id.to_string();
            let bill = available.get(&bill_id).ok_or(Error::Invalid(
                "Choose a reverse-charge bill on or before the settlement date.",
            ))?;
            let values = allocation.tax.components();
            if values == [0; 4] {
                return Err(Error::Invalid(
                    "Enter a positive amount for each allocated bill.",
                ));
            }
            let paid = bill.paid.components();
            let eligible = bill.eligible.components();
            let charge = bill.charged.components();
            let outstanding = bill.outstanding.components();
            for (index, value) in values.into_iter().enumerate() {
                if !(0..=outstanding[index]).contains(&value) {
                    return Err(Error::Invalid(
                        "An allocation exceeds the outstanding amount for its GST head.",
                    ));
                }
                if value == 0 {
                    continue;
                }
                settled[index] = add(settled[index], value)?;
                let before = scaled(paid[index], eligible[index], charge[index])?;
                let after = scaled(paid[index] + value, eligible[index], charge[index])?;
                released[index] = add(released[index], after - before)?;
            }
            p.tx.execute(
                "INSERT INTO rcm_settlement_allocations(company_id,settlement_id,bill_id,cgst_paise,sgst_paise,utgst_paise,igst_paise)
                 VALUES (?1,?2,?3,?4,?5,?6,?7)",
                params![p.company(),id,bill_id,values[0],values[1],values[2],values[3]],
            )?;
        }
        let mut journal = Vec::new();
        for (index, value) in settled.into_iter().enumerate() {
            if value == 0 {
                continue;
            }
            let (balance, later_payment) = cash_balance(&p.tx, p.company(), &date, CASH[index])?;
            if later_payment {
                return Err(Error::Invalid(
                    "This settlement predates another recorded settlement for the same GST head.",
                ));
            }
            if value > balance {
                return Err(Error::Invalid(
                    "The GST cash ledger has insufficient funds for a selected GST head.",
                ));
            }
            journal.extend([
                (PAYABLE[index], None, value, 0),
                (CASH[index], None, 0, value),
                (PENDING_ITC[index], None, released[index], 0),
                (UNPAID_ITC[index], None, 0, released[index]),
            ]);
        }
        p.journal(
            &Source {
                location: None,
                kind: "rcm_settlement",
                id: &id,
                date: &date,
            },
            &journal,
        )?;
        p.audit(
            "rcm_settlement",
            &id,
            json!({"settlement":input, "taxPaid":Tax::from_components(settled),
            "itcPendingReview":Tax::from_components(released)}),
        )?;
        p.tx.commit()?;
        Ok(())
    }
}

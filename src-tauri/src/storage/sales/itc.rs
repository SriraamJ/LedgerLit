use std::collections::HashMap;

use super::{reverse_charge, *};

const CLAIMED: [&str; 4] = [
    "input_cgst_claimed",
    "input_sgst_claimed",
    "input_utgst_claimed",
    "input_igst_claimed",
];

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ItcInput {
    request_id: Uuid,
    bill_id: Uuid,
    date: NaiveDate,
    tax: Tax,
    reason: String,
    filing: Option<ItcFiling>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ItcFiling {
    period: NaiveDate,
    reference: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItcBill {
    pub(super) id: String,
    pub(super) bill_date: String,
    pub(super) reference: String,
    pub(super) supplier: String,
    pub(super) reverse_charge: bool,
    pub(super) pending_review: Tax,
    pub(super) eligible_unclaimed: Tax,
    claimed: Tax,
    pub(super) awaiting_rcm_payment: Tax,
    blocked_or_ineligible: Tax,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItcEvent {
    kind: String,
    date: String,
    filing_period: Option<String>,
    filing_reference: Option<String>,
    reason: String,
    tax: Tax,
}

pub(super) fn credits(
    db: &Connection,
    company: &str,
    date: &str,
    bill_id: Option<&str>,
) -> Result<Vec<ItcBill>> {
    let paid_rcm: HashMap<_, _> = reverse_charge::bills(db, company, date)?
        .into_iter()
        .map(|bill| Ok((bill.id.clone(), bill.released_itc()?.components())))
        .collect::<Result<_>>()?;
    let mut query = db.prepare(
        "WITH events AS (
           SELECT bill_id,kind,sum(cgst_paise) cgst,sum(sgst_paise) sgst,sum(utgst_paise) utgst,sum(igst_paise) igst
           FROM purchase_itc_records WHERE company_id=?1 AND posting_date<=?2 AND (?3 IS NULL OR bill_id=?3)
           GROUP BY bill_id,kind
         ), notes AS (
           SELECT bill_id,
             json_array(sum(json_extract(credited_tax_json,'$.cgstPaise')),sum(json_extract(credited_tax_json,'$.sgstPaise')),
               sum(json_extract(credited_tax_json,'$.utgstPaise')),sum(json_extract(credited_tax_json,'$.igstPaise'))) tax,
             json_array(sum(json_extract(pending_tax_json,'$.cgstPaise')),sum(json_extract(pending_tax_json,'$.sgstPaise')),
               sum(json_extract(pending_tax_json,'$.utgstPaise')),sum(json_extract(pending_tax_json,'$.igstPaise'))) pending
           FROM purchase_credit_notes WHERE company_id=?1 AND note_date<=?2 AND (?3 IS NULL OR bill_id=?3)
           GROUP BY bill_id
         )
         SELECT b.id,b.bill_date,json_extract(b.snapshot_json,'$.supplierReference'),
                json_extract(b.snapshot_json,'$.supplier.name'),b.reverse_charge,
                json_extract(b.snapshot_json,'$.tax'),json_extract(b.snapshot_json,'$.pendingItc'),
                coalesce(r.cgst,0),coalesce(r.sgst,0),coalesce(r.utgst,0),coalesce(r.igst,0),
                coalesce(c.cgst,0),coalesce(c.sgst,0),coalesce(c.utgst,0),coalesce(c.igst,0),
                coalesce(n.tax,'[0,0,0,0]'),coalesce(n.pending,'[0,0,0,0]')
         FROM purchase_bills b
         LEFT JOIN events r ON r.bill_id=b.id AND r.kind='review'
         LEFT JOIN events c ON c.bill_id=b.id AND c.kind='claim'
         LEFT JOIN notes n ON n.bill_id=b.id
         WHERE b.company_id=?1 AND b.bill_date<=?2 AND b.gst_paise>0 AND b.deleted_at IS NULL
           AND NOT EXISTS(SELECT 1 FROM purchase_bill_cancellations x WHERE x.company_id=b.company_id AND x.bill_id=b.id AND x.cancellation_date<=?2)
           AND (?3 IS NULL OR b.id=?3)
         ORDER BY b.bill_date DESC,b.id",
    )?;
    let mut rows = query.query(params![company, date, bill_id])?;
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        let decode = |index| -> Result<[i64; 4]> {
            let raw: String = row.get(index)?;
            let tax: Tax = serde_json::from_str(&raw)
                .map_err(|_| Error::Invalid("The purchase bill tax amounts could not be read."))?;
            Ok(tax.components())
        };
        let id: String = row.get(0)?;
        let reverse_charge: bool = row.get(4)?;
        let net = |original, credited| -> Result<[i64; 4]> {
            let original = decode(original)?;
            let credited: [i64; 4] = serde_json::from_str(&row.get::<_, String>(credited)?)
                .map_err(|_| {
                    Error::Invalid("The credited purchase bill tax amounts could not be read.")
                })?;
            Ok(std::array::from_fn(|i| original[i] - credited[i]))
        };
        let tax = net(5, 15)?;
        let potentially_eligible = net(6, 16)?;
        let available = if reverse_charge {
            paid_rcm.get(&id).copied().unwrap_or_default()
        } else {
            potentially_eligible
        };
        let reviewed: [i64; 4] = [row.get(7)?, row.get(8)?, row.get(9)?, row.get(10)?];
        let claimed: [i64; 4] = [row.get(11)?, row.get(12)?, row.get(13)?, row.get(14)?];
        for index in 0..4 {
            if !(0..=reviewed[index]).contains(&claimed[index])
                || !(reviewed[index]..=potentially_eligible[index]).contains(&available[index])
                || potentially_eligible[index] > tax[index]
            {
                return Err(Error::Invalid(
                    "The recorded purchase bill ITC balances are inconsistent.",
                ));
            }
        }
        result.push(ItcBill {
            id,
            bill_date: row.get(1)?,
            reference: row.get(2)?,
            supplier: row.get(3)?,
            reverse_charge,
            pending_review: Tax::from_components(std::array::from_fn(|i| {
                available[i] - reviewed[i]
            })),
            eligible_unclaimed: Tax::from_components(std::array::from_fn(|i| {
                reviewed[i] - claimed[i]
            })),
            claimed: Tax::from_components(claimed),
            awaiting_rcm_payment: Tax::from_components(std::array::from_fn(|i| {
                potentially_eligible[i] - available[i]
            })),
            blocked_or_ineligible: Tax::from_components(std::array::from_fn(|i| {
                tax[i] - potentially_eligible[i]
            })),
        });
    }
    Ok(result)
}

impl Store {
    pub fn purchase_itc_register(&self, as_of: NaiveDate) -> Result<Vec<ItcBill>> {
        period_month(as_of.with_day(1).unwrap())?;
        let company = self.active_account()?.company_id;
        let snapshot = self.db.unchecked_transaction()?;
        let result = credits(&snapshot, &company, &as_of.to_string(), None)?;
        snapshot.commit()?;
        Ok(result)
    }

    pub fn purchase_itc_history(&self, bill_id: Uuid, as_of: NaiveDate) -> Result<Vec<ItcEvent>> {
        let company = self.active_account()?.company_id;
        let mut query = self.db.prepare(
            "SELECT kind,posting_date,filing_period,filing_reference,json_extract(request_json,'$.reason'),
                    cgst_paise,sgst_paise,utgst_paise,igst_paise
             FROM purchase_itc_records WHERE company_id=?1 AND bill_id=?2 AND posting_date<=?3
             ORDER BY posting_date DESC, rowid DESC",
        )?;
        let rows = query.query_map(
            params![company, bill_id.to_string(), as_of.to_string()],
            |row| {
                Ok(ItcEvent {
                    kind: row.get(0)?,
                    date: row.get(1)?,
                    filing_period: row.get(2)?,
                    filing_reference: row.get(3)?,
                    reason: row.get(4)?,
                    tax: Tax::from_components([row.get(5)?, row.get(6)?, row.get(7)?, row.get(8)?]),
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn record_purchase_itc(&mut self, input: ItcInput) -> Result<()> {
        let p = self.begin_posting()?;
        let id = input.request_id.to_string();
        let bill_id = input.bill_id.to_string();
        let date = input.date.to_string();
        let request = json!(input);
        let previous: Option<String> =
            p.tx.query_row(
                "SELECT request_json FROM purchase_itc_records WHERE company_id=?1 AND id=?2",
                params![p.company(), id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(previous) = previous {
            return if previous == request.to_string() {
                Ok(())
            } else {
                Err(Error::Invalid(
                    "This request ID was already used for a different ITC record.",
                ))
            };
        }
        open_year(&p.tx, p.company(), input.date)?;
        let reason = required(
            &input.reason,
            500,
            "Enter an ITC review or claim note of up to 500 bytes.",
        )?;
        let later: bool = p.tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM purchase_itc_records WHERE company_id=?1 AND bill_id=?2 AND posting_date>?3
             UNION ALL SELECT 1 FROM purchase_credit_notes WHERE company_id=?1 AND bill_id=?2 AND note_date>?3
             UNION ALL SELECT 1 FROM purchase_bill_cancellations WHERE company_id=?1 AND bill_id=?2)",
            params![p.company(),bill_id,date], |row| row.get(0),
        )?;
        if later {
            return Err(Error::Invalid(
                "This date precedes a recorded ITC action or supplier credit note on the bill.",
            ));
        }
        let bill = credits(&p.tx, p.company(), &date, Some(&bill_id))?
            .into_iter()
            .next()
            .ok_or(Error::Invalid(
                "Select a purchase bill dated on or before the ITC record.",
            ))?;
        let (kind, filing_period, filing_reference, limit) = if let Some(filing) = &input.filing {
            period_month(filing.period)?;
            let period = filing.period.to_string();
            if period[..7] < bill.bill_date[..7] || filing.period > input.date {
                return Err(Error::Invalid(
                    "The GSTR-3B period must fall between the bill month and the claim date.",
                ));
            }
            let reference = required(
                &filing.reference,
                120,
                "Enter the filed GSTR-3B acknowledgement reference.",
            )?;
            if reference.chars().any(char::is_control) {
                return Err(Error::Invalid(
                    "The filing reference contains invalid characters.",
                ));
            }
            (
                "claim",
                Some(period),
                Some(reference),
                bill.eligible_unclaimed,
            )
        } else {
            ("review", None, None, bill.pending_review)
        };
        let values = input.tax.components();
        if values == [0; 4]
            || values
                .iter()
                .zip(limit.components())
                .any(|(&amount, max)| !(0..=max).contains(&amount))
        {
            return Err(Error::Invalid(
                "Enter a positive ITC amount within the available balance for each tax head.",
            ));
        }
        let written = p.tx.execute(
            "INSERT INTO purchase_itc_records(id,company_id,bill_id,kind,posting_date,filing_period,filing_reference,reference_key,
                 cgst_paise,sgst_paise,utgst_paise,igst_paise,request_json)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
             ON CONFLICT(company_id,bill_id,reference_key) DO NOTHING",
            params![id,p.company(),bill_id,kind,date,filing_period,filing_reference,filing_reference.map(str::to_ascii_uppercase),
                values[0],values[1],values[2],values[3],request.to_string()],
        )?;
        if written == 0 {
            return Err(Error::Invalid(
                "This filing reference is already recorded for the purchase bill.",
            ));
        }
        if input.filing.is_some() {
            let entries: Vec<JournalEntry<'_>> = values
                .into_iter()
                .enumerate()
                .flat_map(|(i, value)| {
                    [
                        (CLAIMED[i], None, value, 0),
                        (reverse_charge::PENDING_ITC[i], None, 0, value),
                    ]
                })
                .collect();
            p.journal(
                &Source {
                    location: None,
                    kind: "itc_claim",
                    id: &id,
                    date: &date,
                },
                &entries,
            )?;
        }
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "create",
                entity_type: if input.filing.is_some() {
                    "itc_claim"
                } else {
                    "itc_review"
                },
                entity_id: &id,
                old: None,
                new: Some(request),
                reason: Some(reason),
            },
        )?;
        p.tx.commit()?;
        Ok(())
    }
}

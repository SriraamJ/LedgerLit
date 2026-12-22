use super::*;
use crate::storage::sales::itc;
use chrono::{FixedOffset, Utc};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
enum Section {
    TaxableOutward,
    NilExempt,
    NonGst,
    ReverseChargeDue,
    InterstateUnregistered,
    ReverseChargeSettled,
    ReviewedRcmItc,
    ReviewedOtherItc,
    ClaimedRcmItc,
    ClaimedOtherItc,
    ItcPendingReview,
    ItcAwaitingRcmPayment,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Origin {
    id: String,
    kind: &'static str,
    number: String,
    date: String,
    party: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Detail {
    section: Section,
    #[serde(flatten)]
    origin: Origin,
    place_of_supply: Option<String>,
    posting_reference: Option<String>,
    amounts: Amounts,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Summary {
    section: Section,
    place_of_supply: Option<String>,
    amounts: Amounts,
    records: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gstr3bReport {
    from: NaiveDate,
    through: NaiveDate,
    filing_month: NaiveDate,
    itc_as_of: NaiveDate,
    frequency: FilingFrequency,
    summary: Vec<Summary>,
    details: Vec<Detail>,
    issues: Vec<PreflightIssue>,
}

#[derive(Default)]
struct WorkingReport {
    totals: BTreeMap<(Section, Option<String>), (Totals, usize)>,
    details: Vec<Detail>,
    issues: Vec<PreflightIssue>,
}

impl WorkingReport {
    fn add(
        &mut self,
        section: Section,
        origin: Origin,
        place: Option<String>,
        posting_reference: Option<String>,
        amounts: Totals,
    ) -> Result<()> {
        let grouping_place = if section == Section::InterstateUnregistered {
            place.clone()
        } else {
            None
        };
        let (total, count) = self.totals.entry((section, grouping_place)).or_default();
        accumulate(total, amounts, 1);
        *count += 1;
        self.details.push(Detail {
            section,
            origin,
            place_of_supply: place,
            posting_reference,
            amounts: Amounts::from_totals(amounts)?,
        });
        Ok(())
    }

    fn outward(&mut self, db: &Connection, company: &str, doc: Document) -> Result<()> {
        if doc.is_note() && !doc.filing_candidate {
            return Ok(());
        }
        if !doc.filing_candidate {
            self.issues.push(doc.issue(
                "unsupported_outward_document",
                None,
                "Check the return treatment for this outward document.",
            ));
            return Ok(());
        }
        let Some(lines) = doc.snapshot["lines"].as_array() else {
            self.issues.push(doc.issue(
                "invalid_outward_lines",
                None,
                "The outward document lines could not be read.",
            ));
            return Ok(());
        };
        let original: Option<Value> = if doc.is_note() {
            db.query_row("SELECT snapshot_json FROM sales_invoices WHERE company_id=?1 AND id=?2 AND deleted_at IS NULL",
                params![company,doc.original_invoice_id], |row| row.get::<_, String>(0))
                .optional()?.and_then(|raw| serde_json::from_str(&raw).ok())
        } else {
            None
        };
        let mut sections: BTreeMap<Section, Totals> = BTreeMap::new();
        let mut all = [0; 5];
        for (index, line) in lines.iter().enumerate() {
            let position = if doc.is_note() {
                line["linePosition"]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
            } else {
                u32::try_from(index + 1).ok()
            };
            let Some(amounts) = totals(line) else {
                self.issues.push(doc.issue(
                    "invalid_outward_amount",
                    position,
                    "Check the posted line amounts.",
                ));
                continue;
            };
            accumulate(&mut all, amounts, 1);
            let source = if doc.is_note() {
                position
                    .and_then(|number| number.checked_sub(1))
                    .and_then(|index| original.as_ref()?.get("lines")?.get(index as usize))
            } else {
                Some(line)
            };
            let section = source.and_then(|source| match source["treatment"].as_str() {
                Some("nil-rated" | "exempt") if !doc.is_note() && amounts[1..] == [0; 4] => {
                    Some(Section::NilExempt)
                }
                Some("non-gst") if !doc.is_note() && amounts[1..] == [0; 4] => {
                    Some(Section::NonGst)
                }
                None if source["gstBps"].as_i64().is_some_and(|rate| rate > 0) => {
                    Some(Section::TaxableOutward)
                }
                _ => None,
            });
            if let Some(section) = section {
                accumulate(sections.entry(section).or_default(), amounts, doc.sign());
            } else {
                self.issues.push(doc.issue(
                    "unclassified_outward_line",
                    position,
                    "Confirm the GST treatment for this line before using the report.",
                ));
            }
        }
        if all[0] != i128::from(doc.net)
            || all[1..].iter().sum::<i128>() != i128::from(doc.tax)
            || all.iter().sum::<i128>() != i128::from(doc.total)
        {
            self.issues.push(doc.issue(
                "outward_totals_mismatch",
                None,
                "The posted document does not reconcile to its lines.",
            ));
        }
        let origin = Origin {
            id: doc.id,
            kind: if doc.kind == "sales_credit_note" {
                "credit"
            } else {
                "sale"
            },
            number: doc.number,
            date: doc.date,
            party: doc.snapshot["customer"]["name"]
                .as_str()
                .unwrap_or("Customer")
                .into(),
        };
        let place = doc.snapshot["placeOfSupply"]
            .as_str()
            .filter(|value| state_code(value).is_ok());
        let unregistered = doc.snapshot["customer"]["gstin"].is_null()
            && doc.snapshot["customer"]["registered"].as_bool() != Some(true);
        for (section, amounts) in sections {
            self.add(
                section,
                origin.clone(),
                place.map(str::to_owned),
                None,
                amounts,
            )?;
            if section == Section::TaxableOutward
                && unregistered
                && place.is_some()
                && doc
                    .supplier_state
                    .as_deref()
                    .is_some_and(|state| Some(state) != place)
            {
                self.add(
                    Section::InterstateUnregistered,
                    origin.clone(),
                    place.map(str::to_owned),
                    None,
                    amounts,
                )?;
            }
        }
        Ok(())
    }
}

fn purchase_rows(
    db: &Connection,
    company: &str,
    sql: &str,
    from: &str,
    through: &str,
    classify: impl Fn(bool) -> Section,
    work: &mut WorkingReport,
) -> Result<()> {
    let mut query = db.prepare(sql)?;
    let mut rows = query.query(params![company, from, through])?;
    while let Some(row) = rows.next()? {
        let origin = Origin {
            id: row.get(0)?,
            kind: "purchase",
            number: row.get(1)?,
            date: row.get(2)?,
            party: row.get(3)?,
        };
        let amounts = [
            row.get::<_, i64>(6)?.into(),
            row.get::<_, i64>(7)?.into(),
            row.get::<_, i64>(8)?.into(),
            row.get::<_, i64>(9)?.into(),
            row.get::<_, i64>(10)?.into(),
        ];
        work.add(classify(row.get(4)?), origin, None, row.get(5)?, amounts)?;
    }
    Ok(())
}

impl Store {
    pub fn gstr3b_working_report(&self, month: NaiveDate) -> Result<Gstr3bReport> {
        let company = self.active_account()?.company_id;
        let db = self.db.unchecked_transaction()?;
        let report =
            Self::gstr3b_report_in_snapshot(&db, &company, month)?.ok_or(Error::Invalid(
                "The GSTR-3B working report requires regular taxpayer status for this period.",
            ))?;
        db.commit()?;
        Ok(report)
    }

    pub(in crate::storage) fn gstr3b_report_in_snapshot(
        db: &Connection,
        company: &str,
        month: NaiveDate,
    ) -> Result<Option<Gstr3bReport>> {
        period_month(month)?;
        let frequency = frequency_for(db, company, month)?;
        let from = if frequency == FilingFrequency::Quarterly {
            quarter_start(month)
        } else {
            month
        };
        let filing_month = if frequency == FilingFrequency::Quarterly {
            from.checked_add_months(Months::new(2)).unwrap()
        } else {
            month
        };
        let through = filing_month
            .checked_add_months(Months::new(1))
            .and_then(|next| next.pred_opt())
            .ok_or(Error::Invalid("Choose a supported filing period."))?;
        let india = FixedOffset::east_opt(19_800).expect("valid India offset");
        let itc_as_of = Utc::now().with_timezone(&india).date_naive();
        let from_text = from.to_string();
        let through_text = through.to_string();
        let registration: Option<String> = db.query_row(
            "SELECT taxpayer_type FROM taxpayer_registrations WHERE company_id=?1 AND effective_on<=?2
             AND deleted_at IS NULL ORDER BY effective_on DESC LIMIT 1",
            params![company,through_text], |row| row.get(0),
        ).optional()?;
        if registration.as_deref() != Some("regular") {
            return Ok(None);
        }
        let mut work = WorkingReport::default();
        for doc in load_documents(db, company, &from_text, &through_text)? {
            work.outward(db, company, doc)?;
        }
        purchase_rows(db, company,
            "SELECT b.id,json_extract(b.snapshot_json,'$.supplierReference'),b.bill_date,
               json_extract(b.snapshot_json,'$.supplier.name'),b.reverse_charge,NULL,b.net_paise,
               json_extract(b.snapshot_json,'$.tax.cgstPaise'),json_extract(b.snapshot_json,'$.tax.sgstPaise'),
               json_extract(b.snapshot_json,'$.tax.utgstPaise'),json_extract(b.snapshot_json,'$.tax.igstPaise')
             FROM purchase_bills b WHERE b.company_id=?1 AND b.bill_date BETWEEN ?2 AND ?3
               AND b.deleted_at IS NULL AND b.reverse_charge=1 AND b.gst_paise>0 ORDER BY b.bill_date,b.id",
            &from_text, &through_text, |_| Section::ReverseChargeDue, &mut work)?;
        purchase_rows(db, company,
            "SELECT b.id,json_extract(b.snapshot_json,'$.supplierReference'),t.posting_date,
                    json_extract(b.snapshot_json,'$.supplier.name'),b.reverse_charge,t.reference,0,
                    a.cgst_paise,a.sgst_paise,a.utgst_paise,a.igst_paise
             FROM rcm_settlement_allocations a JOIN rcm_transactions t ON t.company_id=a.company_id AND t.id=a.settlement_id
             JOIN purchase_bills b ON b.company_id=a.company_id AND b.id=a.bill_id
             WHERE a.company_id=?1 AND t.posting_date BETWEEN ?2 AND ?3 AND b.deleted_at IS NULL
             ORDER BY t.posting_date,b.id,t.id",
            &from_text, &through_text, |_| Section::ReverseChargeSettled, &mut work)?;
        let filing_period = filing_month.to_string();
        purchase_rows(db, company,
            "SELECT b.id,json_extract(b.snapshot_json,'$.supplierReference'),t.posting_date,
                    json_extract(b.snapshot_json,'$.supplier.name'),b.reverse_charge,t.filing_reference,0,
                    t.cgst_paise,t.sgst_paise,t.utgst_paise,t.igst_paise
             FROM purchase_itc_records t JOIN purchase_bills b ON b.company_id=t.company_id AND b.id=t.bill_id
             WHERE t.company_id=?1 AND t.kind='claim' AND t.filing_period=?2 AND t.posting_date<=?3
                 AND b.deleted_at IS NULL ORDER BY t.posting_date,b.id,t.id",
            &filing_period, &itc_as_of.to_string(),
            |rcm| if rcm { Section::ClaimedRcmItc } else { Section::ClaimedOtherItc }, &mut work)?;
        for bill in itc::credits(db, company, &itc_as_of.to_string(), None)? {
            if bill.bill_date > through_text {
                continue;
            }
            let origin = Origin {
                id: bill.id,
                kind: "purchase",
                date: bill.bill_date,
                number: bill.reference,
                party: bill.supplier,
            };
            let reviewed = if bill.reverse_charge {
                Section::ReviewedRcmItc
            } else {
                Section::ReviewedOtherItc
            };
            for (section, tax) in [
                (reviewed, bill.eligible_unclaimed),
                (Section::ItcPendingReview, bill.pending_review),
                (Section::ItcAwaitingRcmPayment, bill.awaiting_rcm_payment),
            ] {
                let [cgst, sgst, utgst, igst] = tax.components();
                if tax.total()? != 0 {
                    work.add(
                        section,
                        origin.clone(),
                        None,
                        None,
                        [0, cgst.into(), sgst.into(), utgst.into(), igst.into()],
                    )?;
                }
            }
        }
        let summary = work
            .totals
            .into_iter()
            .map(|((section, place_of_supply), (amounts, records))| {
                Ok(Summary {
                    section,
                    place_of_supply,
                    records,
                    amounts: Amounts::from_totals(amounts)?,
                })
            })
            .collect::<Result<_>>()?;
        Ok(Some(Gstr3bReport {
            from,
            through,
            filing_month,
            itc_as_of,
            frequency,
            summary,
            details: work.details,
            issues: work.issues,
        }))
    }
}

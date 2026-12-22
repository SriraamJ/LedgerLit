use std::collections::{BTreeMap, HashMap, HashSet};

use super::*;

mod preview;
mod gstr3b;
pub use gstr3b::Gstr3bReport;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreflightInput {
    pub month: NaiveDate,
    pub preceding_aggregate_turnover_paise: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreflightIssue {
    pub code: &'static str,
    pub document_id: Option<String>,
    pub document_number: Option<String>,
    pub line_position: Option<u32>,
    pub message: String,
}

#[derive(Serialize, PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum BuyerGroup {
    Combined,
    B2b,
    B2c,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SummaryRow {
    recipient_group: BuyerGroup,
    hsn_sac: String,
    uqc: String,
    rate_bps: i64,
    quantity_milli: i64,
    amounts: Amounts,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Amounts {
    net_paise: i64,
    cgst_paise: i64,
    sgst_paise: i64,
    utgst_paise: i64,
    igst_paise: i64,
}

type Totals = [i128; 5];
type DocumentKey = (String, String);
type HsnKey = (BuyerGroup, String, String, i64);
type DocumentRates = HashMap<String, BTreeMap<i64, Totals>>;
type Table8 = BTreeMap<&'static str, [i128; 3]>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct IffBookDocument {
    kind: &'static str,
    number: String,
    date: String,
    buyer_gstin: String,
    place_of_supply: Option<String>,
    value_paise: i64,
    rates: Vec<IffBookRate>,
    complete: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct IffBookRate {
    rate_bps: i64,
    taxable_paise: i64,
    igst_paise: i64,
    cgst_paise: i64,
    sgst_paise: i64,
    cess_paise: i64,
}

fn signed_value(value: i128) -> Result<i64> {
    if !(-i128::from(MAX_SAFE_INTEGER)..=i128::from(MAX_SAFE_INTEGER)).contains(&value) {
        return Err(Error::Invalid(
            "A preflight amount exceeds the supported integer range.",
        ));
    }
    Ok(value as i64)
}

impl Amounts {
    fn from_totals(totals: Totals) -> Result<Self> {
        let [net, cgst, sgst, utgst, igst] = totals;
        Ok(Self {
            net_paise: signed_value(net)?,
            cgst_paise: signed_value(cgst)?,
            sgst_paise: signed_value(sgst)?,
            utgst_paise: signed_value(utgst)?,
            igst_paise: signed_value(igst)?,
        })
    }
}

fn accumulate(target: &mut Totals, row: Totals, sign: i128) {
    for (running, value) in target.iter_mut().zip(row) {
        *running += sign * value;
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreflightReport {
    pub month: NaiveDate,
    filing_month: NaiveDate,
    from: NaiveDate,
    through: NaiveDate,
    frequency: FilingFrequency,
    pub taxpayer_type: Option<String>,
    pub documents_reviewed: usize,
    pub cancelled_invoices: usize,
    pub split_b2b_b2c: bool,
    pub minimum_hsn_digits: Option<usize>,
    pub portal_export_available: bool,
    preview_json: Option<String>,
    pub issues: Vec<PreflightIssue>,
    books: Amounts,
    journal: Amounts,
    difference: Amounts,
    filing_candidates: Amounts,
    excluded_from_filing: Amounts,
    hsn_preview: Vec<SummaryRow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    iff_books: Option<Vec<IffBookDocument>>,
}

struct Document {
    id: String,
    kind: String,
    number: String,
    date: String,
    year_id: String,
    original_invoice_id: String,
    filing_candidate: bool,
    net: i64,
    tax: i64,
    total: i64,
    snapshot: Value,
    supplier_state: Option<String>,
    original_tax_invoice_total: Option<i64>,
}

impl Document {
    fn is_note(&self) -> bool {
        self.kind == "sales_credit_note"
    }
    fn sign(&self) -> i128 {
        if self.is_note() {
            -1
        } else {
            1
        }
    }

    fn iff_record(&self, document_rates: &DocumentRates) -> Result<Option<IffBookDocument>> {
        let Some(buyer) = self.snapshot["customer"]["gstin"].as_str() else {
            return Ok(None);
        };
        if !self.filing_candidate
            || (!self.is_note() && self.snapshot["documentType"] != "tax_invoice")
        {
            return Ok(None);
        }
        let mut totals_by_rate = [0; 5];
        let mut rates = Vec::new();
        for (&rate_bps, &amounts) in document_rates.get(&self.id).into_iter().flatten() {
            accumulate(&mut totals_by_rate, amounts, 1);
            let [net, cgst, sgst, utgst, igst] = amounts;
            rates.push(IffBookRate {
                rate_bps,
                taxable_paise: signed_value(net)?,
                igst_paise: signed_value(igst)?,
                cgst_paise: signed_value(cgst)?,
                sgst_paise: signed_value(sgst + utgst)?,
                cess_paise: 0,
            });
        }
        let complete = !rates.is_empty()
            && totals(&self.snapshot) == Some(totals_by_rate)
            && totals_by_rate.iter().sum::<i128>() == i128::from(self.total);
        Ok(Some(IffBookDocument {
            kind: if self.is_note() { "credit" } else { "invoice" },
            number: self.number.clone(),
            date: self.date.clone(),
            buyer_gstin: buyer.to_owned(),
            place_of_supply: self.snapshot["placeOfSupply"].as_str().map(str::to_owned),
            value_paise: self.total,
            rates,
            complete,
        }))
    }

    fn issue(
        &self,
        code: &'static str,
        line: Option<u32>,
        message: impl Into<String>,
    ) -> PreflightIssue {
        PreflightIssue {
            code,
            document_id: Some(self.id.clone()),
            document_number: Some(self.number.clone()),
            line_position: line,
            message: message.into(),
        }
    }
}

fn global_issue(code: &'static str, message: &'static str) -> PreflightIssue {
    PreflightIssue {
        code,
        document_id: None,
        document_number: None,
        line_position: None,
        message: message.into(),
    }
}

fn load_documents(
    db: &Connection,
    company: &str,
    from: &str,
    through: &str,
) -> Result<Vec<Document>> {
    let mut query = db.prepare(
        "SELECT id,'sales_invoice',invoice_number,invoice_date,year_id,id,
            coalesce(json_extract(snapshot_json,'$.documentType') IN ('tax_invoice','invoice_cum_bill_of_supply')
              OR (json_extract(snapshot_json,'$.documentType')='bill_of_supply'
                  AND json_extract(snapshot_json,'$.taxpayerType')='regular'),0),
            net_paise,tax_paise,total_paise,snapshot_json,
            json_extract(snapshot_json,'$.supplierStateCode'),NULL
         FROM sales_invoices s WHERE company_id=?1 AND invoice_date BETWEEN ?2 AND ?3 AND deleted_at IS NULL
           AND NOT EXISTS(SELECT 1 FROM sales_invoice_cancellations c WHERE c.company_id=s.company_id AND c.invoice_id=s.id)
         UNION ALL
         SELECT n.id,'sales_credit_note',n.note_number,n.note_date,n.year_id,n.invoice_id,n.gst_adjustment,
            n.net_paise,n.tax_paise,n.total_paise,n.snapshot_json,
            json_extract(s.snapshot_json,'$.supplierStateCode'),
            CASE WHEN json_extract(s.snapshot_json,'$.documentType') IN ('tax_invoice','invoice_cum_bill_of_supply') THEN s.total_paise END
         FROM sales_credit_notes n LEFT JOIN sales_invoices s ON s.company_id=n.company_id
            AND s.id=n.invoice_id AND s.deleted_at IS NULL
         WHERE n.company_id=?1 AND n.note_date BETWEEN ?2 AND ?3 AND n.deleted_at IS NULL
         ORDER BY 4,3,1",
    )?;
    let mut rows = query.query(params![company, from, through])?;
    let mut documents = Vec::new();
    while let Some(row) = rows.next()? {
        let snapshot: String = row.get(10)?;
        documents.push(Document {
            id: row.get(0)?,
            kind: row.get(1)?,
            number: row.get(2)?,
            date: row.get(3)?,
            year_id: row.get(4)?,
            original_invoice_id: row.get(5)?,
            filing_candidate: row.get(6)?,
            net: row.get(7)?,
            tax: row.get(8)?,
            total: row.get(9)?,
            snapshot: serde_json::from_str(&snapshot)
                .map_err(|_| Error::Invalid("An outward document snapshot is unreadable."))?,
            supplier_state: row.get(11)?,
            original_tax_invoice_total: row.get(12)?,
        });
    }
    Ok(documents)
}

fn load_journal(
    db: &Connection,
    company: &str,
    from: &str,
    through: &str,
) -> Result<HashMap<DocumentKey, BTreeMap<String, Totals>>> {
    let mut query = db.prepare(
        "SELECT CASE WHEN source_type='sales_invoice_cancellation' THEN 'sales_invoice' ELSE source_type END AS document_kind,
                source_id,posting_date,account_code,sum(credit_paise-debit_paise)
         FROM journal_lines WHERE company_id=?1 AND posting_date BETWEEN ?2 AND ?3 AND deleted_at IS NULL
           AND source_type<>'year_end_close'
           AND account_code IN ('sales','output_cgst','output_sgst','output_utgst','output_igst')
         GROUP BY document_kind,source_id,posting_date,account_code",
    )?;
    let mut journal: HashMap<DocumentKey, BTreeMap<String, Totals>> = HashMap::new();
    let mut rows = query.query(params![company, from, through])?;
    while let Some(row) = rows.next()? {
        let code: String = row.get(3)?;
        let column = match code.as_str() {
            "sales" => 0,
            "output_cgst" => 1,
            "output_sgst" => 2,
            "output_utgst" => 3,
            _ => 4,
        };
        let key = (row.get(0)?, row.get(1)?);
        journal
            .entry(key)
            .or_default()
            .entry(row.get(2)?)
            .or_default()[column] = i128::from(row.get::<_, i64>(4)?);
    }
    Ok(journal)
}

fn duplicate_numbers(db: &Connection, company: &str) -> Result<HashSet<(String, String)>> {
    let mut query = db.prepare(
        "SELECT year_id,number FROM (
            SELECT year_id,upper(invoice_number) AS number FROM sales_invoices WHERE company_id=?1
            UNION ALL
            SELECT year_id,upper(note_number) AS number FROM sales_credit_notes WHERE company_id=?1
         ) GROUP BY year_id,number HAVING count(*)>1",
    )?;
    let rows = query.query_map([company], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn totals(snapshot: &Value) -> Option<Totals> {
    let fields = [
        &snapshot["netPaise"],
        &snapshot["tax"]["cgstPaise"],
        &snapshot["tax"]["sgstPaise"],
        &snapshot["tax"]["utgstPaise"],
        &snapshot["tax"]["igstPaise"],
    ];
    let mut result = [0; 5];
    for (index, field) in fields.into_iter().enumerate() {
        let value = field.as_i64()?;
        if !(0..=MAX_SAFE_INTEGER).contains(&value) {
            return None;
        }
        result[index] = i128::from(value);
    }
    Some(result)
}

fn valid_gstin(value: &str, state: Option<&str>) -> bool {
    let Some(prefix) = value.get(..2) else {
        return false;
    };
    prefix.bytes().all(|byte| byte.is_ascii_digit())
        && gstin(value, state.unwrap_or(prefix)).is_ok_and(|normalized| normalized == value)
}

struct Review<'a> {
    db: &'a Connection,
    company: &'a str,
    supplier_gstin: Option<&'a str>,
    from: &'a str,
    through: &'a str,
    rules: rules::Rules,
    issues: Vec<PreflightIssue>,
    summary: BTreeMap<HsnKey, (i128, Totals)>,
    rates: DocumentRates,
    table8: Table8,
}

impl Review<'_> {
    fn document(&mut self, doc: &Document, duplicate: bool) -> Result<Totals> {
        if duplicate {
            self.issues.push(doc.issue(
                "duplicate_document_number",
                None,
                "This document number is used more than once in the same financial year.",
            ));
        }
        if !(1..=16).contains(&doc.number.len())
            || !doc
                .number
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'/'))
        {
            self.issues.push(doc.issue(
                "invalid_document_number",
                None,
                "The document number has an invalid format.",
            ));
        }
        let number_key = if doc.is_note() {
            "noteNumber"
        } else {
            "invoiceNumber"
        };
        if doc.snapshot[number_key].as_str() != Some(doc.number.as_str()) {
            self.issues.push(doc.issue(
                "document_number_mismatch",
                None,
                "The snapshot number differs from the posted document number.",
            ));
        }
        let date_key = if doc.is_note() {
            "noteDate"
        } else {
            "invoiceDate"
        };
        if doc.snapshot[date_key].as_str() != Some(doc.date.as_str())
            || doc.date.as_str() < self.from
            || doc.date.as_str() > self.through
            || doc.date.parse::<NaiveDate>().is_err()
        {
            self.issues.push(doc.issue("document_date_mismatch", None,
                "The posted snapshot date differs from the selected filing period or document date."));
        }
        let invoice_gstin = doc.snapshot["supplierGstin"].as_str();
        if doc.filing_candidate {
            match invoice_gstin {
                None => self.issues.push(doc.issue(
                    "missing_supplier_gstin",
                    None,
                    "The supplier GSTIN is missing.",
                )),
                Some(code)
                    if !valid_gstin(code, doc.supplier_state.as_deref())
                        || Some(code) != self.supplier_gstin =>
                {
                    self.issues.push(doc.issue(
                        "invalid_supplier_gstin",
                        None,
                        "The supplier GSTIN is invalid or differs from the selected company.",
                    ))
                }
                _ => {}
            }
        }
        let buyer = doc.snapshot["customer"]["gstin"].as_str();
        if buyer
            .is_some_and(|code| !valid_gstin(code, doc.snapshot["customer"]["stateCode"].as_str()))
        {
            self.issues.push(doc.issue(
                "invalid_recipient_gstin",
                None,
                "The recipient GSTIN or state code is invalid.",
            ));
        }
        if doc.filing_candidate
            && buyer.is_none()
            && doc.snapshot["customer"]["registered"].as_bool() == Some(true)
        {
            self.issues.push(doc.issue(
                "missing_recipient_gstin",
                None,
                "The registered recipient needs a GSTIN.",
            ));
        }
        let group = if !self.rules.split_b2b_b2c {
            BuyerGroup::Combined
        } else if buyer.is_some() {
            BuyerGroup::B2b
        } else {
            BuyerGroup::B2c
        };

        let mut line_totals = [0; 5];
        let mut valid_lines = true;
        match doc.snapshot["lines"].as_array() {
            Some(lines) if !lines.is_empty() => {
                for (index, line) in lines.iter().enumerate() {
                    let position = if doc.is_note() {
                        line["linePosition"]
                            .as_u64()
                            .and_then(|value| u32::try_from(value).ok())
                    } else {
                        u32::try_from(index + 1).ok()
                    };
                    let Some(amounts) = totals(line) else {
                        self.issues.push(doc.issue(
                            "invalid_line_amount",
                            position,
                            "Line amounts must be nonnegative integer paise.",
                        ));
                        valid_lines = false;
                        continue;
                    };
                    accumulate(&mut line_totals, amounts, 1);
                    if doc.filing_candidate {
                        self.classification(doc, position, group, line, amounts)?;
                    }
                }
            }
            _ => valid_lines = false,
        }
        let header = totals(&doc.snapshot);
        if !valid_lines
            || header != Some(line_totals)
            || i128::from(doc.net) != line_totals[0]
            || i128::from(doc.tax) != line_totals[1..].iter().sum::<i128>()
            || i128::from(doc.total) != line_totals.iter().sum::<i128>()
            || doc.snapshot["totalPaise"].as_i64() != Some(doc.total)
            || doc.snapshot["taxPaise"].as_i64() != Some(doc.tax)
        {
            self.issues.push(doc.issue(
                "document_totals_mismatch",
                None,
                "Header, stored amount, and line totals do not reconcile.",
            ));
        }
        let mut book_amounts = header.unwrap_or(line_totals);
        book_amounts[0] = i128::from(doc.net);
        Ok(book_amounts)
    }

    fn classification(
        &mut self,
        doc: &Document,
        position: Option<u32>,
        group: BuyerGroup,
        line: &Value,
        amounts: Totals,
    ) -> Result<()> {
        let Some(position) = position else {
            self.issues.push(doc.issue(
                "missing_original_line",
                None,
                "The credit note is missing an original invoice line reference.",
            ));
            return Ok(());
        };
        let original = original_codes(self.db, self.company, &doc.original_invoice_id, position)?;
        let Some(codes) = original else {
            self.issues.push(doc.issue(
                "missing_original_line",
                Some(position),
                "The posted invoice line could not be found.",
            ));
            return Ok(());
        };
        let hsn = match codes.hsn_sac.as_deref() {
            None => {
                self.issues.push(doc.issue(
                    "missing_hsn_sac",
                    Some(position),
                    "Add an HSN/SAC classification.",
                ));
                None
            }
            Some(code) if !known_hsn_sac(code) => {
                self.issues.push(doc.issue(
                    "unknown_hsn_sac",
                    Some(position),
                    "The HSN/SAC code is absent from the supplied master.",
                ));
                None
            }
            Some(code)
                if self
                    .rules
                    .minimum_digits
                    .is_some_and(|digits| code.len() < digits) =>
            {
                self.issues.push(doc.issue(
                    "short_hsn_sac",
                    Some(position),
                    "The HSN/SAC code has too few digits for this turnover profile.",
                ));
                None
            }
            code => code,
        };
        let uqc = match codes.uqc.as_deref() {
            None => {
                self.issues.push(doc.issue(
                    "missing_uqc",
                    Some(position),
                    "Add a quantity unit code.",
                ));
                None
            }
            Some(code) if !GOODS_UQC.contains(code) => {
                self.issues.push(doc.issue(
                    "unknown_uqc",
                    Some(position),
                    "The unit code is absent from the goods UQC reference.",
                ));
                None
            }
            code => code,
        };
        let quantity_field = if doc.is_note() {
            "returnedMilli"
        } else {
            "quantityMilli"
        };
        let quantity = line[quantity_field].as_i64().filter(|value| {
            *value <= MAX_SAFE_INTEGER && (*value > 0 || (doc.is_note() && *value == 0))
        });
        if quantity.is_none() {
            self.issues.push(doc.issue(
                "invalid_quantity",
                Some(position),
                "Check the quantity stored in thousandths of a unit.",
            ));
        }
        let line_tax: Option<(Option<i64>, Option<String>)> = self
            .db
            .query_row(
                "SELECT CASE WHEN json_type(snapshot_json,'$.gstBps')='integer'
                         THEN json_extract(snapshot_json,'$.gstBps') END,
                         json_extract(snapshot_json,'$.treatment') FROM sales_lines
             WHERE company_id=?1 AND invoice_id=?2 AND position=?3 AND deleted_at IS NULL",
                params![self.company, doc.original_invoice_id, position],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let (rate, treatment) = line_tax.unwrap_or_default();
        let table8_column = match treatment.as_deref() {
            Some("nil-rated") => Some(0),
            Some("exempt") => Some(1),
            Some("non-gst") => Some(2),
            _ => None,
        };
        if let Some(column) = table8_column {
            if rate != Some(0) || amounts[1..] != [0, 0, 0, 0] || doc.is_note() {
                self.issues.push(doc.issue(
                    "invalid_table_8_line",
                    Some(position),
                    "Verify the tax treatment and GST amounts for this Table 8 line.",
                ));
                return Ok(());
            }
            let interstate =
                doc.supplier_state.as_deref() != doc.snapshot["placeOfSupply"].as_str();
            let registered = doc.snapshot["customer"]["gstin"].is_string();
            let supply = match (interstate, registered) {
                (true, true) => "INTRB2B",
                (true, false) => "INTRB2C",
                (false, true) => "INTRAB2B",
                (false, false) => "INTRAB2C",
            };
            self.table8.entry(supply).or_default()[column] += amounts[0];
        } else if treatment.is_some() || !rate.is_some_and(|rate| (1..=10_000).contains(&rate)) {
            self.issues.push(doc.issue("unverified_gst_rate", Some(position),
                "Verify the GST rate and supply treatment. Zero-rate lines need an explicit classification."));
            return Ok(());
        }
        if let Some(rate) = rate.filter(|_| table8_column.is_none()) {
            accumulate(
                self.rates
                    .entry(doc.id.clone())
                    .or_default()
                    .entry(rate)
                    .or_default(),
                amounts,
                1,
            );
        }
        if let (Some(hsn), Some(uqc), Some(quantity), Some(rate)) = (hsn, uqc, quantity, rate) {
            let (total_quantity, total_value) = self
                .summary
                .entry((group, hsn.into(), uqc.into(), rate))
                .or_default();
            *total_quantity += doc.sign() * i128::from(quantity);
            accumulate(total_value, amounts, doc.sign());
        }
        Ok(())
    }
}

impl Store {
    pub fn gstr1_preflight(&self, input: PreflightInput) -> Result<PreflightReport> {
        let snapshot = self.db.unchecked_transaction()?;
        let report = self.gstr1_preflight_in_snapshot(input, false)?;
        snapshot.commit()?;
        Ok(report)
    }

    pub(in crate::storage) fn gstr1_preflight_in_snapshot(
        &self,
        input: PreflightInput,
        monthly_snapshot: bool,
    ) -> Result<PreflightReport> {
        let user = self.active_account()?;
        period_month(input.month)?;
        if let Some(turnover) = input.preceding_aggregate_turnover_paise {
            amount(i128::from(turnover))?;
        }
        let frequency = frequency_for(&self.db, &user.company_id, input.month)?;
        let quarterly = frequency == FilingFrequency::Quarterly && !monthly_snapshot;
        let start = if quarterly {
            quarter_start(input.month)
        } else {
            input.month
        };
        let filing_month = if quarterly {
            start.checked_add_months(Months::new(2)).unwrap()
        } else {
            input.month
        };
        let end = filing_month
            .checked_add_months(Months::new(1))
            .ok_or(Error::Invalid("Choose a supported filing period."))?
            .pred_opt()
            .unwrap();
        let from = start.to_string();
        let through = end.to_string();
        let db = &self.db;
        let supplier: Option<String> = db.query_row(
            "SELECT gstin FROM companies WHERE id=?1",
            [&user.company_id],
            |row| row.get(0),
        )?;
        let taxpayer: Option<String> = db.query_row(
            "SELECT taxpayer_type FROM taxpayer_registrations WHERE company_id=?1 AND effective_on<=?2
             AND deleted_at IS NULL ORDER BY effective_on DESC LIMIT 1",
            params![user.company_id, through], |row| row.get(0),
        ).optional()?;
        let docs = load_documents(db, &user.company_id, &from, &through)?;
        let cancelled = {
            let mut query = db.prepare(
                "SELECT s.id,s.invoice_number FROM sales_invoice_cancellations c
                 JOIN sales_invoices s ON s.company_id=c.company_id AND s.id=c.invoice_id
                 WHERE c.company_id=?1 AND s.invoice_date BETWEEN ?2 AND ?3",
            )?;
            let rows = query.query_map(params![user.company_id, from, through], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            rows.collect::<rusqlite::Result<BTreeMap<_, _>>>()?
        };
        let mut journal = load_journal(db, &user.company_id, &from, &through)?;
        let rules = rules::for_month(filing_month, input.preceding_aggregate_turnover_paise);
        let mut issues = vec![global_issue(
            "unverified_gstn_schema",
            "GSTN upload JSON requires an official schema verified for this filing period.",
        )];
        if taxpayer.as_deref() != Some("regular") {
            issues.push(global_issue(
                "gstr1_registration_required",
                "GSTR-1 requires regular taxpayer status for the filing period.",
            ));
        } else if !supplier
            .as_deref()
            .is_some_and(|value| valid_gstin(value, None))
        {
            issues.push(global_issue(
                "company_gstin_required",
                "Check the company's GSTIN before preparing GSTR-1.",
            ));
        }
        if monthly_snapshot && frequency == FilingFrequency::Quarterly {
            issues.push(global_issue(
                "quarterly_monthly_reconciliation",
                "Use the GST workspace to generate the full quarter's GSTR-1 preview.",
            ));
        }
        if !rules::for_month(start, None).historical_profile_verified {
            issues.push(global_issue(
                "historical_hsn_profile_unverified",
                "The historic Table 12 rules before May 2021 require verification.",
            ));
        } else if rules.minimum_digits.is_none() {
            issues.push(global_issue(
                "missing_turnover_profile",
                "Enter the preceding financial year's aggregate turnover to check HSN/SAC length.",
            ));
        }
        let duplicates = duplicate_numbers(db, &user.company_id)?;
        let mut review = Review {
            db,
            company: &user.company_id,
            supplier_gstin: supplier.as_deref(),
            from: &from,
            through: &through,
            rules,
            issues,
            summary: BTreeMap::new(),
            rates: HashMap::new(),
            table8: BTreeMap::new(),
        };
        let (mut books, mut ledger, mut draft, mut excluded) = ([0; 5], [0; 5], [0; 5], [0; 5]);
        for doc in &docs {
            let duplicate =
                duplicates.contains(&(doc.year_id.clone(), doc.number.to_ascii_uppercase()));
            let amount = review.document(doc, duplicate)?;
            accumulate(&mut books, amount, doc.sign());
            accumulate(
                if doc.filing_candidate {
                    &mut draft
                } else {
                    &mut excluded
                },
                amount,
                doc.sign(),
            );
            let dates = journal
                .remove(&(doc.kind.clone(), doc.id.clone()))
                .unwrap_or_default();
            let mut journal_amount = [0; 5];
            for (date, posted) in dates {
                accumulate(&mut journal_amount, posted, 1);
                if date != doc.date {
                    review.issues.push(doc.issue(
                        "journal_date_mismatch",
                        None,
                        "The journal date differs from the document date.",
                    ));
                }
            }
            accumulate(&mut ledger, journal_amount, 1);
            if amount.map(|value| value * doc.sign()) != journal_amount {
                review.issues.push(doc.issue(
                    "document_journal_mismatch",
                    None,
                    "The document net or GST components disagree with the journal.",
                ));
            }
        }
        let mut unmatched: Vec<_> = journal.into_iter().collect();
        unmatched.sort_by(|left, right| left.0.cmp(&right.0));
        for ((kind, id), dates) in unmatched {
            let mut net = [0; 5];
            for amounts in dates.values() {
                accumulate(&mut net, *amounts, 1);
            }
            if kind == "sales_invoice" && cancelled.contains_key(&id) && net == [0; 5] {
                continue;
            }
            accumulate(&mut ledger, net, 1);
            review.issues.push(PreflightIssue {
                code: "journal_without_period_document",
                document_id: Some(id),
                document_number: None,
                line_position: None,
                message: format!(
                    "A {kind} journal entry has no outward document in this filing period."
                ),
            });
        }
        let difference = std::array::from_fn(|index| books[index] - ledger[index]);
        let preview_json = if review.rules.historical_profile_verified {
            let has_removed_document: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM sales_invoices WHERE company_id=?1
                 AND invoice_date BETWEEN ?2 AND ?3 AND deleted_at IS NOT NULL
                 UNION ALL SELECT 1 FROM sales_credit_notes WHERE company_id=?1
                 AND note_date BETWEEN ?2 AND ?3 AND deleted_at IS NOT NULL)",
                params![user.company_id, from, through],
                |row| row.get(0),
            )?;
            let blockers = preview::blockers(&docs, &cancelled, has_removed_document);
            review.issues.extend(blockers);
            if review
                .issues
                .iter()
                .all(|issue| issue.code == "unverified_gstn_schema")
            {
                Some(preview::build(
                    filing_month,
                    &review.rules,
                    supplier
                        .as_deref()
                        .ok_or(Error::Invalid("A company GSTIN is required."))?,
                    &docs,
                    &cancelled,
                    &review.summary,
                    &review.rates,
                    &review.table8,
                )?)
            } else {
                None
            }
        } else {
            None
        };
        let mut hsn_preview = Vec::new();
        for ((recipient_group, hsn_sac, uqc, rate_bps), (quantity, amounts)) in review.summary {
            hsn_preview.push(SummaryRow {
                recipient_group,
                hsn_sac,
                uqc,
                rate_bps,
                quantity_milli: signed_value(quantity)?,
                amounts: Amounts::from_totals(amounts)?,
            });
        }
        let iff_books = if quarterly {
            let books = docs
                .iter()
                .map(|doc| doc.iff_record(&review.rates))
                .collect::<Result<Vec<_>>>()?;
            Some(books.into_iter().flatten().collect())
        } else {
            None
        };
        let report = PreflightReport {
            month: input.month,
            filing_month,
            from: start,
            through: end,
            frequency: if quarterly {
                FilingFrequency::Quarterly
            } else {
                FilingFrequency::Monthly
            },
            taxpayer_type: taxpayer,
            documents_reviewed: docs.len(),
            cancelled_invoices: cancelled.len(),
            split_b2b_b2c: review.rules.split_b2b_b2c,
            minimum_hsn_digits: review.rules.minimum_digits,
            portal_export_available: false,
            preview_json,
            issues: review.issues,
            books: Amounts::from_totals(books)?,
            journal: Amounts::from_totals(ledger)?,
            difference: Amounts::from_totals(difference)?,
            filing_candidates: Amounts::from_totals(draft)?,
            excluded_from_filing: Amounts::from_totals(excluded)?,
            hsn_preview,
            iff_books,
        };
        Ok(report)
    }
}

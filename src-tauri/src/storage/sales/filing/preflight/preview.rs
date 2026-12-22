use super::*;

const PREVIEW_VERSION: &str = "GST3.2.2";

fn is_large_consumer(doc: &Document, place: Option<&str>, supplier_state: Option<&str>) -> bool {
    let invoice_total = doc.original_tax_invoice_total.unwrap_or(doc.total);
    doc.snapshot["customer"]["gstin"].as_str().is_none()
        && place != supplier_state
        && original_invoice_date(doc)
            .is_some_and(|date| invoice_total > rules::b2cl_threshold_paise(date))
}

fn original_invoice_date(doc: &Document) -> Option<NaiveDate> {
    doc.snapshot["invoiceDate"].as_str()?.parse().ok()
}

pub(super) fn blockers(
    docs: &[Document],
    cancelled: &BTreeMap<String, String>,
    has_removed_document: bool,
) -> Vec<PreflightIssue> {
    let mut issues = Vec::new();
    if !docs.iter().any(|doc| doc.filing_candidate) && cancelled.is_empty() {
        issues.push(global_issue(
            "preview_empty_period",
            "The preview requires a reportable invoice, credit note or cancellation in the selected month.",
        ));
    }
    for (id, number) in cancelled {
        if invoice_sequence(number).is_none() {
            issues.push(PreflightIssue {
                code: "preview_invalid_sequence",
                document_id: Some(id.clone()),
                document_number: Some(number.clone()),
                line_position: None,
                message: "This cancelled invoice number cannot be placed in a Table 13 range."
                    .into(),
            });
        }
    }
    if has_removed_document {
        issues.push(global_issue(
            "preview_removed_document",
            "The preview cannot report removed documents in Table 13.",
        ));
    }
    for doc in docs {
        if doc.is_note() && !doc.filing_candidate {
            continue;
        }
        let place = doc.snapshot["placeOfSupply"].as_str();
        let supplier_state = doc.supplier_state.as_deref();
        let issue = if !doc.filing_candidate
            || (doc.is_note() && doc.original_tax_invoice_total.is_none())
        {
            Some((
                "preview_unsupported_document",
                "The preview requires a regular tax invoice or a GST credit note linked to one.",
            ))
        } else if original_invoice_date(doc).is_none() {
            Some((
                "preview_invalid_invoice_date",
                "Verify the date of the original invoice.",
            ))
        } else if !place.is_some_and(|value| state_code(value).is_ok())
            || !supplier_state.is_some_and(|value| state_code(value).is_ok())
        {
            Some((
                "preview_missing_place_of_supply",
                "Verify the supplier state and place of supply.",
            ))
        } else if is_large_consumer(doc, place, supplier_state)
            && totals(&doc.snapshot).is_some_and(|amounts| amounts[1..4] != [0, 0, 0])
        {
            Some((
                "preview_b2cl_local_tax",
                "An interstate B2C large invoice or credit note cannot contain CGST, SGST or UTGST.",
            ))
        } else if invoice_sequence(&doc.number).is_none() {
            Some((
                "preview_invalid_sequence",
                "This document number cannot be placed in a Table 13 range.",
            ))
        } else {
            None
        };
        if let Some((code, message)) = issue {
            issues.push(doc.issue(code, None, message));
        }
    }
    issues
}

fn decimal(value: i128, scale: u32) -> Result<serde_json::Number> {
    let value = signed_value(value)?;
    let magnitude = value.unsigned_abs();
    let divisor = 10_u64.pow(scale);
    let sign = if value < 0 { "-" } else { "" };
    let fractional = magnitude % divisor;
    let whole = magnitude / divisor;
    format!("{sign}{whole}.{fractional:0width$}", width = scale as usize)
        .parse()
        .map_err(|_| Error::Invalid("A preview amount could not be represented as a decimal."))
}

fn interstate_tax_fields([net, _, _, _, integrated]: Totals) -> Result<Value> {
    Ok(json!({
        "txval": decimal(net, 2)?,
        "iamt": decimal(integrated, 2)?,
        "csamt": 0
    }))
}

fn tax_fields(totals: Totals) -> Result<Value> {
    let mut fields = interstate_tax_fields(totals)?;
    fields["camt"] = json!(decimal(totals[1], 2)?);
    fields["samt"] = json!(decimal(totals[2] + totals[3], 2)?);
    Ok(fields)
}

fn items(rates: &BTreeMap<i64, Totals>, interstate_only: bool) -> Result<Vec<Value>> {
    rates
        .iter()
        .enumerate()
        .map(|(index, (&rate, &amounts))| {
            let mut fields = if interstate_only {
                interstate_tax_fields(amounts)?
            } else {
                tax_fields(amounts)?
            };
            fields["rt"] = json!(decimal(i128::from(rate), 2)?);
            Ok(json!({"num": index + 1, "itm_det": fields}))
        })
        .collect()
}

fn invoice_sequence(number: &str) -> Option<(&str, u32)> {
    let (prefix, suffix) = number.rsplit_once('/')?;
    if prefix.is_empty() || suffix.len() != 6 || !suffix.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let sequence = suffix.parse().ok()?;
    (sequence > 0).then_some((prefix, sequence))
}

fn ranges<'a>(documents: impl Iterator<Item = (&'a str, bool)>) -> Result<Vec<Value>> {
    let mut series = BTreeMap::<&str, Vec<(u32, &str, bool)>>::new();
    for (number, is_cancelled) in documents {
        let (prefix, sequence) = invoice_sequence(number).ok_or(Error::Invalid(
            "A document number has no supported sequence.",
        ))?;
        series
            .entry(prefix)
            .or_default()
            .push((sequence, number, is_cancelled));
    }
    let mut ranges = Vec::new();
    for invoices in series.values_mut() {
        invoices.sort_unstable();
        for range in invoices.chunk_by(|left, right| left.0 + 1 == right.0) {
            let cancellations = range.iter().filter(|entry| entry.2).count();
            ranges.push(json!({
                "num": ranges.len() + 1, "from": range[0].1, "to": range[range.len() - 1].1,
                "totnum": range.len(), "cancel": cancellations, "net_issue": range.len() - cancellations
            }));
        }
    }
    Ok(ranges)
}

fn documents_issued(docs: &[Document], cancelled: &BTreeMap<String, String>) -> Result<Value> {
    let issued = docs
        .iter()
        .filter(|doc| !doc.is_note())
        .map(|doc| (doc.number.as_str(), false));
    let voided = cancelled.values().map(|number| (number.as_str(), true));
    let credits = docs
        .iter()
        .filter(|doc| doc.is_note() && doc.filing_candidate)
        .map(|doc| (doc.number.as_str(), false));
    let invoices = ranges(issued.chain(voided))?;
    let credit_notes = ranges(credits)?;
    let mut sections = Vec::new();
    if !invoices.is_empty() {
        sections.push(
            json!({"doc_num": 1, "doc_typ": "Invoices for outward supply", "docs": invoices}),
        );
    }
    if !credit_notes.is_empty() {
        sections.push(json!({"doc_num": 5, "doc_typ": "Credit Note", "docs": credit_notes}));
    }
    Ok(json!({"doc_det": sections}))
}

pub(super) fn build(
    month: NaiveDate,
    rules: &rules::Rules,
    gstin: &str,
    docs: &[Document],
    cancelled: &BTreeMap<String, String>,
    summary: &BTreeMap<HsnKey, (i128, Totals)>,
    document_rates: &DocumentRates,
    table8: &Table8,
) -> Result<String> {
    let mut registered = BTreeMap::<&str, Vec<Value>>::new();
    let mut large_consumers = BTreeMap::<&str, Vec<Value>>::new();
    let mut registered_credits = BTreeMap::<&str, Vec<Value>>::new();
    let mut large_consumer_credits = Vec::new();
    let mut consumers = BTreeMap::<(&str, &str, i64), Totals>::new();
    for doc in docs.iter().filter(|doc| doc.filing_candidate) {
        let place = doc.snapshot["placeOfSupply"]
            .as_str()
            .ok_or(Error::Invalid("The place of supply is missing."))?;
        let supplier_state = doc.supplier_state.as_deref();
        // Bills of supply contribute to Tables 8, 12 and 13 through the validated lines.
        let Some(rates) = document_rates.get(&doc.id) else {
            continue;
        };
        let buyer = doc.snapshot["customer"]["gstin"].as_str();
        let large_consumer = is_large_consumer(doc, Some(place), supplier_state);
        if buyer.is_some() || large_consumer {
            let date = doc
                .date
                .parse::<NaiveDate>()
                .map_err(|_| Error::Invalid("A document date has an invalid format."))?
                .format("%d-%m-%Y")
                .to_string();
            let mut fields = json!({"val": decimal(doc.total.into(), 2)?, "itms": items(rates, large_consumer && !doc.is_note())?});
            if doc.is_note() {
                fields["pos"] = json!(place);
                fields["ntty"] = json!("C");
                fields["nt_num"] = json!(doc.number);
                fields["nt_dt"] = json!(date);
                if let Some(buyer) = buyer {
                    fields["inv_typ"] = json!("R");
                    fields["rchrg"] = json!("N");
                    registered_credits.entry(buyer).or_default().push(fields);
                } else {
                    fields["typ"] = json!("B2CL");
                    large_consumer_credits.push(fields);
                }
            } else {
                fields["inum"] = json!(doc.number);
                fields["idt"] = json!(date);
                if let Some(buyer) = buyer {
                    fields["pos"] = json!(place);
                    fields["inv_typ"] = json!("R");
                    fields["rchrg"] = json!("N");
                    registered.entry(buyer).or_default().push(fields);
                } else {
                    large_consumers.entry(place).or_default().push(fields);
                }
            }
        } else {
            let supply = if supplier_state == Some(place) {
                "INTRA"
            } else {
                "INTER"
            };
            for (&rate, &amounts) in rates {
                accumulate(
                    consumers.entry((place, supply, rate)).or_default(),
                    amounts,
                    doc.sign(),
                );
            }
        }
    }
    let mut payload = json!({ "gstin": gstin, "fp": month.format("%m%Y").to_string(), "version": PREVIEW_VERSION, "hash": "hash" });
    if !table8.is_empty() {
        let rows = table8
            .iter()
            .map(|(supply, [nil, exempt, non_gst])| {
                Ok(json!({
                    "sply_ty": supply, "nil_amt": decimal(*nil, 2)?,
                    "expt_amt": decimal(*exempt, 2)?, "ngsup_amt": decimal(*non_gst, 2)?,
                }))
            })
            .collect::<Result<Vec<_>>>()?;
        payload["nil"] = json!({"inv": rows});
    }
    if !registered.is_empty() {
        payload["b2b"] = json!(registered
            .into_iter()
            .map(|(buyer, invoices)| json!({"ctin": buyer, "inv": invoices}))
            .collect::<Vec<_>>());
    }
    if !large_consumers.is_empty() {
        payload["b2cl"] = json!(large_consumers
            .into_iter()
            .map(|(place, invoices)| json!({"pos": place, "inv": invoices}))
            .collect::<Vec<_>>());
    }
    if !registered_credits.is_empty() {
        payload["cdnr"] = json!(registered_credits
            .into_iter()
            .map(|(buyer, notes)| json!({"ctin": buyer, "nt": notes}))
            .collect::<Vec<_>>());
    }
    if !large_consumer_credits.is_empty() {
        payload["cdnur"] = json!(large_consumer_credits);
    }
    if !consumers.is_empty() {
        let rows = consumers
            .into_iter()
            .map(|((place, supply, rate), amounts)| {
                let mut fields = tax_fields(amounts)?;
                fields["pos"] = json!(place);
                fields["sply_ty"] = json!(supply);
                fields["typ"] = json!("OE");
                fields["rt"] = json!(decimal(rate.into(), 2)?);
                Ok(fields)
            })
            .collect::<Result<Vec<_>>>()?;
        payload["b2cs"] = json!(rows);
    }
    let (mut combined, mut b2b, mut b2c) = (Vec::new(), Vec::new(), Vec::new());
    for ((group, code, uqc, rate), (quantity, amounts)) in summary {
        let rows = match group {
            BuyerGroup::B2b => &mut b2b,
            BuyerGroup::B2c => &mut b2c,
            BuyerGroup::Combined => &mut combined,
        };
        let mut fields = tax_fields(*amounts)?;
        fields["num"] = json!(rows.len() + 1);
        fields["hsn_sc"] = json!(code);
        fields["uqc"] = json!(uqc);
        fields["rt"] = json!(decimal((*rate).into(), 2)?);
        fields["qty"] = json!(decimal(*quantity, 3)?);
        fields["desc"] = json!("");
        rows.push(fields);
    }
    payload["hsn"] = if rules.split_b2b_b2c {
        json!({"hsn_b2b": b2b, "hsn_b2c": b2c})
    } else {
        json!({"data": combined})
    };
    payload["doc_issue"] = documents_issued(docs, cancelled)?;
    serde_json::to_string_pretty(&payload)
        .map_err(|_| Error::Invalid("Could not serialize the GSTR-1 preview."))
}

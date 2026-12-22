use serde_json::Number;

use super::filing::{goods_codes, original_codes, Codes};
use super::*;

// INV-01 v1.1 stores rupee amounts as decimals. Keep calculations in the posted integer units.
const MAX_PAISE: i64 = 99_999_999_999_999;
const MAX_QUANTITY_MILLI: i64 = 9_999_999_999_999;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Address {
    address1: String,
    address2: String,
    city: String,
    pin: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EInvoiceInput {
    invoice_id: Uuid,
    seller: Address,
    buyer: Address,
    buyer_legal_name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EInvoiceReview {
    issues: Vec<String>,
    notes: Vec<String>,
    json: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PostedInvoice {
    invoice_number: String,
    invoice_date: NaiveDate,
    document_type: String,
    taxpayer_type: String,
    supplier_gstin: Option<String>,
    supplier_name: Option<String>,
    supplier_state_code: String,
    place_of_supply: String,
    customer: Recipient,
    net_paise: i64,
    tax_paise: i64,
    total_paise: i64,
    tax: Tax,
    lines: Vec<InvoiceLine>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Recipient {
    state_code: String,
    gstin: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InvoiceLine {
    product_name: String,
    quantity_milli: i64,
    unit_price_paise: i64,
    discount_paise: i64,
    gst_bps: i64,
    net_paise: i64,
    tax: Tax,
}

fn checked_text<'a>(input: &'a str, max_chars: usize, message: &'static str) -> Result<&'a str> {
    let text = input.trim();
    if text.is_empty() || text.chars().count() > max_chars || text.chars().any(char::is_control) {
        return Err(Error::Invalid(message));
    }
    Ok(text)
}

fn party(name: &str, gstin: &str, state: &str, address: &Address) -> Result<Value> {
    let legal_name = checked_text(name, 100, "Enter a legal name of up to 100 characters.")?;
    let address1 = checked_text(
        &address.address1,
        100,
        "Enter address line 1 of up to 100 characters.",
    )?;
    let city = checked_text(
        &address.city,
        50,
        "Enter a city or town of up to 50 characters.",
    )?;
    let pin = address.pin.trim();
    if pin.len() != 6 || pin.starts_with('0') || !pin.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(Error::Invalid("Enter a six-digit PIN code."));
    }
    let mut result = json!({
        "Gstin": gstin, "LglNm": legal_name, "Addr1": address1, "Loc": city,
        "Pin": pin.parse::<u32>().expect("validated PIN"), "Stcd": state
    });
    if !address.address2.trim().is_empty() {
        result["Addr2"] = json!(checked_text(
            &address.address2,
            100,
            "Use up to 100 characters for address line 2."
        )?);
    }
    Ok(result)
}

fn decimal(value: i64, scale: u32, maximum: i64) -> Result<Number> {
    if !(0..=maximum).contains(&value) {
        return Err(Error::Invalid(
            "A quantity or amount is outside the INV-01 range.",
        ));
    }
    let divisor = 10_i64.pow(scale);
    format!(
        "{}.{:0width$}",
        value / divisor,
        value % divisor,
        width = scale as usize
    )
    .parse()
    .map_err(|_| Error::Invalid("A value could not be represented in the e-invoice."))
}

fn rupees(paise: i64) -> Result<Number> {
    decimal(paise, 2, MAX_PAISE)
}

fn item(
    line: &InvoiceLine,
    codes: Option<Codes>,
    position: usize,
    interstate: bool,
) -> Result<Value> {
    let codes = codes.ok_or(Error::Invalid(
        "Saved invoice line classifications are missing.",
    ))?;
    let hsn = codes.hsn_sac.as_deref().ok_or(Error::Invalid(
        "Add the HSN to the posted line’s filing classification.",
    ))?;
    let uqc = codes.uqc.as_deref().ok_or(Error::Invalid(
        "Add the UQC to the posted line’s filing classification.",
    ))?;
    let (hsn, uqc) = goods_codes(hsn, uqc)?;
    if !matches!(hsn.len(), 4 | 6 | 8) {
        return Err(Error::Invalid(
            "Use a valid four-, six- or eight-digit goods HSN.",
        ));
    }
    if line.quantity_milli <= 0 || line.net_paise < 0 || !(1..=10_000).contains(&line.gst_bps) {
        return Err(Error::Invalid(
            "Enter a positive quantity and GST rate with a non-negative taxable value.",
        ));
    }
    let gross = scaled(line.quantity_milli, line.unit_price_paise, 1_000)?;
    if gross.checked_sub(line.discount_paise) != Some(line.net_paise) {
        return Err(Error::Invalid(
            "Quantity, unit price and discount do not reconcile to the posted taxable value.",
        ));
    }
    let local = if line.tax.utgst_paise > 0 {
        LocalTax::Utgst
    } else {
        LocalTax::Sgst
    };
    if line.tax.amounts() != line_tax(line.net_paise, line.gst_bps, interstate, local)?.amounts() {
        return Err(Error::Invalid(
            "The posted tax components disagree with the GST rate or place of supply.",
        ));
    }
    let description = checked_text(
        &line.product_name,
        300,
        "The item description exceeds the supported length.",
    )?;
    Ok(json!({
        "SlNo": position.to_string(), "PrdDesc": description, "IsServc": "N", "HsnCd": hsn,
        "Qty": decimal(line.quantity_milli, 3, MAX_QUANTITY_MILLI)?, "Unit": uqc,
        "UnitPrice": rupees(line.unit_price_paise)?, "TotAmt": rupees(gross)?,
        "Discount": rupees(line.discount_paise)?, "AssAmt": rupees(line.net_paise)?,
        "GstRt": decimal(line.gst_bps, 2, 10_000)?, "IgstAmt": rupees(line.tax.igst_paise)?,
        "CgstAmt": rupees(line.tax.cgst_paise)?, "SgstAmt": rupees(add(line.tax.sgst_paise, line.tax.utgst_paise)?)?,
        "TotItemVal": rupees(add(line.net_paise, tax_total(&line.tax)?)?)?
    }))
}

fn tax_total(tax: &Tax) -> Result<i64> {
    tax.amounts()
        .into_iter()
        .try_fold(0, |sum, (_, component)| add(sum, component))
}

fn posted_gstin(value: &Option<String>, state: &str, message: &'static str) -> Result<String> {
    state_code(state).map_err(|_| Error::Invalid(message))?;
    gstin(value.as_deref().ok_or(Error::Invalid(message))?, state)
        .map_err(|_| Error::Invalid(message))
}

fn invoice_number_supported(number: &str) -> bool {
    !number.is_empty()
        && number.len() <= 16
        && number
            .bytes()
            .next()
            .is_some_and(|first| first.is_ascii_uppercase() || (b'1'..=b'9').contains(&first))
        && number.bytes().all(|byte| {
            byte.is_ascii_uppercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'/')
        })
}

impl Store {
    pub fn einvoice_review(&self, input: EInvoiceInput) -> Result<EInvoiceReview> {
        let db = self.db.unchecked_transaction()?;
        let user = self.active_account()?;
        let snapshot = self.sales_invoice(input.invoice_id)?;
        if snapshot.get("cancellation").is_some() {
            return Err(Error::Invalid(
                "This invoice has been cancelled in LedgerLit.",
            ));
        }
        let invoice: PostedInvoice = serde_json::from_value(snapshot).map_err(|_| {
            Error::Invalid(
                "The posted invoice is missing a required field. Review the saved invoice details.",
            )
        })?;
        if invoice.document_type != "tax_invoice"
            || invoice.taxpayer_type != "regular"
            || invoice.customer.gstin.is_none()
        {
            return Err(Error::Invalid(
                "E-invoice drafts are available for posted domestic B2B tax invoices.",
            ));
        }
        let mut issues = Vec::new();
        let mut collect = |label: &str, result: Result<Value>| match result {
            Ok(value) => Some(value),
            Err(error) => {
                issues.push(format!("{label} · {error}"));
                None
            }
        };
        let seller = collect(
            "Seller",
            (|| {
                let gstin = posted_gstin(
                    &invoice.supplier_gstin,
                    &invoice.supplier_state_code,
                    "The posted seller GSTIN or state code is invalid.",
                )?;
                party(
                    invoice.supplier_name.as_deref().unwrap_or_default(),
                    &gstin,
                    &invoice.supplier_state_code,
                    &input.seller,
                )
            })(),
        );
        let buyer = collect(
            "Buyer",
            (|| {
                let gstin = posted_gstin(
                    &invoice.customer.gstin,
                    &invoice.customer.state_code,
                    "The posted buyer GSTIN or state code is invalid.",
                )?;
                let mut fields = party(
                    &input.buyer_legal_name,
                    &gstin,
                    &invoice.customer.state_code,
                    &input.buyer,
                )?;
                fields["Pos"] = json!(invoice.place_of_supply);
                Ok(fields)
            })(),
        );
        let mut notes = Vec::new();
        let mut items = Vec::with_capacity(invoice.lines.len());
        let interstate = invoice.supplier_state_code != invoice.place_of_supply;
        let id = input.invoice_id.to_string();
        for (index, line) in invoice.lines.iter().enumerate() {
            let position = index + 1;
            let codes = original_codes(&db, &user.company_id, &id, position as u32)?;
            if let Some(value) = collect(
                &format!("Line {position}"),
                item(line, codes, position, interstate),
            ) {
                if value["HsnCd"].as_str().is_some_and(|code| code.len() == 4) {
                    notes.push(format!("Line {position} uses a four-digit HSN. Check which HSN length applies to your turnover before upload."));
                }
                items.push(value);
            }
        }
        if !invoice_number_supported(&invoice.invoice_number) {
            issues.push("The posted invoice number must use up to 16 capital letters, digits, hyphens or slashes and begin with a letter or non-zero digit.".into());
        }
        let first = invoice.invoice_date.year() - i32::from(invoice.invoice_date.month() < 4);
        let april = |year| {
            NaiveDate::from_ymd_opt(year, 4, 1)
                .expect("a posted date has a representable financial year")
        };
        let duplicate: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sales_invoices
             WHERE company_id=?1 AND id<>?2 AND upper(invoice_number)=upper(?3) AND invoice_date>=?4 AND invoice_date<?5)",
            params![user.company_id,id,invoice.invoice_number,april(first).to_string(),april(first + 1).to_string()],
            |row| row.get(0),
        )?;
        if duplicate {
            issues.push("Another invoice in the Indian financial year has this number.".into());
        }
        if state_code(&invoice.place_of_supply).is_err() {
            issues.push("The posted place-of-supply code is invalid.".into());
        }
        if invoice.supplier_gstin == invoice.customer.gstin {
            issues.push("Seller and buyer GSTIN must be different.".into());
        }
        if invoice.lines.is_empty() {
            issues.push("The invoice has no saved lines.".into());
        }
        let totals = match invoice_totals(&invoice) {
            Ok(totals) => Some(totals),
            Err(reason) => {
                issues.push(reason.to_string());
                None
            }
        };
        let json = if issues.is_empty() {
            let invoice = json!({
                "Version": "1.1",
                "TranDtls": {"TaxSch": "GST", "SupTyp": "B2B", "RegRev": "N", "IgstOnIntra": "N"},
                "DocDtls": {"Typ": "INV", "No": invoice.invoice_number, "Dt": invoice.invoice_date.format("%d/%m/%Y").to_string()},
                "SellerDtls": seller, "BuyerDtls": buyer,
                "ItemList": items, "ValDtls": totals,
            });
            let json = serde_json::to_string_pretty(&[invoice])
                .expect("validated invoice fields serialize");
            if json.len() > 1_000_000 {
                issues.push("The draft exceeds the IRIS bulk-upload size limit.".into());
                None
            } else {
                Some(json)
            }
        } else {
            None
        };
        db.commit()?;
        Ok(EInvoiceReview {
            issues,
            notes,
            json,
        })
    }
}

fn invoice_totals(invoice: &PostedInvoice) -> Result<Value> {
    let mut tax = Tax::default();
    let mut net = 0;
    for line in &invoice.lines {
        tax.add(&line.tax)?;
        net = add(net, line.net_paise)?;
    }
    if net != invoice.net_paise
        || tax.amounts() != invoice.tax.amounts()
        || tax_total(&tax)? != invoice.tax_paise
        || add(net, invoice.tax_paise)? != invoice.total_paise
    {
        return Err(Error::Invalid(
            "The invoice totals disagree with the posted lines and tax components.",
        ));
    }
    Ok(json!({
        "AssVal": rupees(net)?, "IgstVal": rupees(tax.igst_paise)?, "CgstVal": rupees(tax.cgst_paise)?,
        "SgstVal": rupees(add(tax.sgst_paise, tax.utgst_paise)?)?, "TotInvVal": rupees(invoice.total_paise)?
    }))
}

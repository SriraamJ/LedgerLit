use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};

#[derive(Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum DocumentTemplate {
    #[default]
    Classic,
    Signature,
    Minimal,
}

#[derive(Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InvoiceDesign {
    display_name: String,
    logo: Option<String>,
    bank_name: String,
    account_name: String,
    account_number: String,
    ifsc: String,
    #[serde(default)]
    invoice_template: DocumentTemplate,
    #[serde(default)]
    quotation_template: DocumentTemplate,
}

fn clean(value: &mut String, length: usize) -> Result<()> {
    *value = value.trim().to_owned();
    if value.len() > length || value.chars().any(char::is_control) {
        return Err(Error::Invalid(
            "An invoice design field is too long or contains invalid characters.",
        ));
    }
    Ok(())
}

fn valid_logo(value: &str) -> bool {
    let Some(encoded) = value.strip_prefix("data:image/png;base64,") else {
        return false;
    };
    if encoded.len() > 350_000 {
        return false;
    }
    let Ok(bytes) = STANDARD.decode(encoded) else {
        return false;
    };
    if bytes.len() < 33 || &bytes[..16] != b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" {
        return false;
    }
    bytes[16..24]
        .chunks_exact(4)
        .all(|part| (1..=512).contains(&u32::from_be_bytes(part.try_into().unwrap())))
}

pub(in crate::storage) fn invoice_design(db: &Connection, company: &str) -> Result<InvoiceDesign> {
    let raw: Option<String> = db
        .query_row(
            "SELECT settings_json FROM invoice_designs WHERE company_id=?1",
            [company],
            |row| row.get(0),
        )
        .optional()?;
    raw.map(|raw| {
        serde_json::from_str(&raw)
            .map_err(|_| Error::Invalid("The saved invoice design could not be read."))
    })
    .transpose()
    .map(Option::unwrap_or_default)
}

impl InvoiceDesign {
    fn audit_fields(&self) -> Value {
        let last_four = self
            .account_number
            .get(self.account_number.len().saturating_sub(4)..)
            .unwrap_or_default();
        json!({"displayName":self.display_name,"logoPresent":self.logo.is_some(),"bankName":self.bank_name,
            "accountName":self.account_name,"accountEnding":last_four,"ifsc":self.ifsc,
            "invoiceTemplate":self.invoice_template,"quotationTemplate":self.quotation_template})
    }
}

impl Store {
    pub fn save_invoice_design(&mut self, mut input: InvoiceDesign) -> Result<()> {
        clean(&mut input.display_name, 140)?;
        clean(&mut input.bank_name, 100)?;
        clean(&mut input.account_name, 140)?;
        clean(&mut input.account_number, 34)?;
        clean(&mut input.ifsc, 11)?;
        input.ifsc.make_ascii_uppercase();
        let bank_fields = [
            &input.bank_name,
            &input.account_name,
            &input.account_number,
            &input.ifsc,
        ];
        if bank_fields.iter().any(|field| !field.is_empty())
            && (bank_fields.iter().any(|field| field.is_empty())
                || !input.account_number.bytes().all(|b| b.is_ascii_digit())
                || !matches!(input.ifsc.as_bytes(), [a,b,c,d,b'0', rest @ ..]
                    if rest.len() == 6 && [*a,*b,*c,*d].iter().all(u8::is_ascii_uppercase) && rest.iter().all(u8::is_ascii_alphanumeric)))
        {
            return Err(Error::Invalid(
                "Enter all four bank fields, a numeric account number, and an 11-character IFSC.",
            ));
        }
        if input.logo.as_deref().is_some_and(|logo| !valid_logo(logo)) {
            return Err(Error::Invalid("Choose a supported company logo."));
        }
        let p = self.begin_posting()?;
        let previous = invoice_design(&p.tx, p.company())?;
        if previous == input {
            return Ok(());
        }
        p.tx.execute(
            "INSERT INTO invoice_designs(company_id,settings_json) VALUES(?1,?2)
                      ON CONFLICT(company_id) DO UPDATE SET settings_json=excluded.settings_json",
            params![p.company(), json!(input).to_string()],
        )?;
        append_audit(
            &p.tx,
            &p.owner,
            &p.stamp,
            p.device,
            AuditChange {
                action: "update",
                entity_type: "invoice_design",
                entity_id: p.company(),
                old: Some(previous.audit_fields()),
                new: Some(input.audit_fields()),
                reason: None,
            },
        )?;
        p.tx.commit()?;
        Ok(())
    }
}

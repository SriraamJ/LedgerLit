use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use chrono::{Datelike, NaiveDate, SecondsFormat, Utc};
use rand_core::OsRng;

use crate::storage::{Error, Result};

pub fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub fn required<'a>(value: &'a str, max: usize, message: &'static str) -> Result<&'a str> {
    let value = value.trim();
    if value.is_empty() || value.len() > max {
        return Err(Error::Invalid(message));
    }
    Ok(value)
}

pub fn period_month(month: NaiveDate) -> Result<()> {
    if month.day() != 1
        || !(2017..=9999).contains(&month.year())
        || (month.year() == 2017 && month.month() < 7)
    {
        return Err(Error::Invalid(
            "Use the first day of a filing month from July 2017 onward.",
        ));
    }
    Ok(())
}

const GSTIN_ALPHABET: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";

pub fn gstin(raw: &str, state: &str) -> Result<String> {
    let result = raw.trim().to_ascii_uppercase();
    let code = result.as_bytes();
    let valid = code.len() == 15
        && &code[..2] == state.as_bytes()
        && code[2..7].iter().all(u8::is_ascii_uppercase)
        && code[7..11].iter().all(u8::is_ascii_digit)
        && code[11].is_ascii_uppercase()
        && GSTIN_ALPHABET[1..].contains(&code[12])
        && code[13] == b'Z'
        && GSTIN_ALPHABET.contains(&code[14]);
    if !valid {
        return Err(Error::Invalid(
            "Enter a GSTIN in the expected format for the selected state.",
        ));
    }

    let sum: usize = code[..14]
        .iter()
        .rev()
        .enumerate()
        .map(|(index, digit)| {
            let value = GSTIN_ALPHABET
                .iter()
                .position(|candidate| candidate == digit)
                .expect("GSTIN characters were validated");
            let product = value * if index % 2 == 0 { 2 } else { 1 };
            product / 36 + product % 36
        })
        .sum();
    if code[14] != GSTIN_ALPHABET[(36 - sum % 36) % 36] {
        return Err(Error::Invalid("The GSTIN checksum is incorrect."));
    }
    Ok(result)
}

pub fn hash_credential(credential: &str, pin_allowed: bool) -> Result<String> {
    let is_pin = credential.bytes().all(|byte| byte.is_ascii_digit());
    let min = if pin_allowed && is_pin { 6 } else { 8 };
    if credential.chars().count() < min || credential.len() > 256 || credential.trim().is_empty() {
        return Err(Error::Invalid(if pin_allowed {
            "Enter a password of at least eight characters or a PIN of at least six digits."
        } else {
            "Enter a password of at least eight characters."
        }));
    }
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(credential.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|_| Error::CredentialHash)
}

pub fn verify_credential(credential: &str, hash: &str) -> bool {
    credential.len() <= 256
        && PasswordHash::new(hash).is_ok_and(|hash| {
            Argon2::default()
                .verify_password(credential.as_bytes(), &hash)
                .is_ok()
        })
}

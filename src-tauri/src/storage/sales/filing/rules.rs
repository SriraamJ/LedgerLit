use chrono::NaiveDate;

// Recheck the applicable GSTN advisory and notification before enabling a filing schema.
const FIVE_CRORE_PAISE: i64 = 5_000_000_000;

pub(super) fn b2cl_threshold_paise(invoice_date: NaiveDate) -> i64 {
    let threshold_change = NaiveDate::from_ymd_opt(2024, 8, 1).unwrap();
    if invoice_date < threshold_change {
        25_000_000
    } else {
        10_000_000
    }
}

pub(super) struct Rules {
    pub split_b2b_b2c: bool,
    pub historical_profile_verified: bool,
    pub minimum_digits: Option<usize>,
}

pub(super) fn for_month(month: NaiveDate, turnover: Option<i64>) -> Rules {
    let digit_profile_start = NaiveDate::from_ymd_opt(2021, 5, 1).unwrap();
    let split_start = NaiveDate::from_ymd_opt(2025, 5, 1).unwrap();
    let historical_profile_verified = month >= digit_profile_start;
    Rules {
        split_b2b_b2c: month >= split_start,
        historical_profile_verified,
        minimum_digits: turnover
            .filter(|_| historical_profile_verified)
            .map(|turnover| if turnover > FIVE_CRORE_PAISE { 6 } else { 4 }),
    }
}

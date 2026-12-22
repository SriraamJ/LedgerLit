use super::sales::MAX_SAFE_INTEGER;
use super::*;
use chrono::Datelike;

mod party_statement;
pub mod business_analytics;
pub use party_statement::{PartyKind, PartyStatement};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountClass {
    Asset,
    Liability,
    Equity,
    Revenue,
    CostOfSales,
    Expense,
}

impl AccountClass {
    fn natural_balance(self, debit_balance: i128) -> i128 {
        match self {
            Self::Liability | Self::Equity | Self::Revenue => -debit_balance,
            _ => debit_balance,
        }
    }
}

fn account(code: &str) -> Result<(AccountClass, &'static str)> {
    use AccountClass::*;
    let definition = match code {
        "cash" => (Asset, "Cash"),
        "bank" => (Asset, "Bank"),
        "gst_cash_cgst" => (Asset, "GST cash ledger — CGST"),
        "gst_cash_sgst" => (Asset, "GST cash ledger — SGST"),
        "gst_cash_utgst" => (Asset, "GST cash ledger — UTGST"),
        "gst_cash_igst" => (Asset, "GST cash ledger — IGST"),
        "trade_receivables" => (Asset, "Trade receivables"),
        "supplier_credits_receivable" => (Asset, "Supplier credits receivable"),
        "inventory" => (Asset, "Inventory"),
        "input_cgst_pending" => (Asset, "Input CGST pending"),
        "input_sgst_pending" => (Asset, "Input SGST pending"),
        "input_utgst_pending" => (Asset, "Input UTGST pending"),
        "input_igst_pending" => (Asset, "Input IGST pending"),
        "input_cgst_claimed" => (Asset, "Input CGST claimed"),
        "input_sgst_claimed" => (Asset, "Input SGST claimed"),
        "input_utgst_claimed" => (Asset, "Input UTGST claimed"),
        "input_igst_claimed" => (Asset, "Input IGST claimed"),
        "rcm_cgst_pending_payment" => (Asset, "Reverse-charge CGST pending payment"),
        "rcm_sgst_pending_payment" => (Asset, "Reverse-charge SGST pending payment"),
        "rcm_utgst_pending_payment" => (Asset, "Reverse-charge UTGST pending payment"),
        "rcm_igst_pending_payment" => (Asset, "Reverse-charge IGST pending payment"),
        "trade_payables" => (Liability, "Trade payables"),
        "purchase_return_cost_difference" => (Expense, "Purchase return cost difference"),
        "customer_refunds_payable" => (Liability, "Customer refunds payable"),
        "customer_advances" => (Liability, "Customer advances"),
        "output_cgst" => (Liability, "Output CGST"),
        "output_sgst" => (Liability, "Output SGST"),
        "output_utgst" => (Liability, "Output UTGST"),
        "output_igst" => (Liability, "Output IGST"),
        "rcm_cgst_payable" => (Liability, "Reverse-charge CGST payable"),
        "rcm_sgst_payable" => (Liability, "Reverse-charge SGST payable"),
        "rcm_utgst_payable" => (Liability, "Reverse-charge UTGST payable"),
        "rcm_igst_payable" => (Liability, "Reverse-charge IGST payable"),
        "opening_equity" => (Equity, "Opening equity"),
        "retained_earnings" => (Equity, "Retained earnings"),
        "sales" => (Revenue, "Sales"),
        "cost_of_goods_sold" => (CostOfSales, "Cost of goods sold"),
        "stock_adjustments" => (Expense, "Stock adjustments"),
        _ => {
            return Err(Error::Invalid(
                "The journal contains an unclassified account.",
            ))
        }
    };
    Ok(definition)
}

pub(super) fn value(paise: i128) -> Result<i64> {
    let limit = i128::from(MAX_SAFE_INTEGER);
    if !(-limit..=limit).contains(&paise) {
        return Err(Error::Invalid(
            "A report amount exceeds the supported integer range.",
        ));
    }
    Ok(paise as i64)
}

fn validate_date(date: NaiveDate) -> Result<()> {
    period_month(date.with_day(1).expect("every month has a first day"))
}

fn validate_range(from: NaiveDate, through: NaiveDate) -> Result<()> {
    validate_date(from)?;
    validate_date(through)?;
    if from > through {
        return Err(Error::Invalid(
            "The report start date must be on or before its end date.",
        ));
    }
    Ok(())
}

pub(super) struct JournalBalance {
    pub(super) code: String,
    pub(super) name: &'static str,
    pub(super) class: AccountClass,
    pub(super) opening: i128,
    pub(super) debit: i128,
    pub(super) credit: i128,
}

impl JournalBalance {
    fn movement(&self) -> i128 {
        self.debit - self.credit
    }
    pub(super) fn closing(&self) -> i128 {
        self.opening + self.movement()
    }

    fn statement_row(&self, debit_balance: i128) -> Result<StatementRow> {
        Ok(StatementRow {
            account_code: self.code.clone(),
            account_name: self.name,
            account_class: self.class,
            amount_paise: value(self.class.natural_balance(debit_balance))?,
        })
    }
}

pub(super) fn journal_balances(
    db: &Connection,
    company: &str,
    from: NaiveDate,
    through: NaiveDate,
    include_closing_entries: bool,
) -> Result<Vec<JournalBalance>> {
    let mut query = db.prepare(
        "SELECT account_code,
          sum(CASE WHEN posting_date<?2 THEN debit_paise-credit_paise ELSE 0 END),
          sum(CASE WHEN posting_date>=?2 THEN debit_paise ELSE 0 END),
          sum(CASE WHEN posting_date>=?2 THEN credit_paise ELSE 0 END)
         FROM journal_lines WHERE company_id=?1 AND posting_date<=?3 AND deleted_at IS NULL
          AND (?4 OR source_type<>'year_end_close')
         GROUP BY account_code",
    )?;
    let mut rows = query.query(params![
        company,
        from.to_string(),
        through.to_string(),
        include_closing_entries
    ])?;
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        let code: String = row.get(0)?;
        let (class, name) = account(&code)?;
        result.push(JournalBalance {
            code,
            name,
            class,
            opening: i128::from(row.get::<_, i64>(1)?),
            debit: i128::from(row.get::<_, i64>(2)?),
            credit: i128::from(row.get::<_, i64>(3)?),
        });
    }
    result.sort_by(|left, right| (left.class, &left.code).cmp(&(right.class, &right.code)));
    Ok(result)
}

#[derive(Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DebitCredit {
    pub debit_paise: i64,
    pub credit_paise: i64,
}

impl DebitCredit {
    fn from_values(debit: i128, credit: i128) -> Result<Self> {
        Ok(Self {
            debit_paise: value(debit)?,
            credit_paise: value(credit)?,
        })
    }

    pub(super) fn from_balance(balance: i128) -> Result<Self> {
        Self::from_values(balance.max(0), (-balance).max(0))
    }

    fn equal(&self) -> bool {
        self.debit_paise == self.credit_paise
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrialBalanceRow {
    pub account_code: String,
    pub account_name: &'static str,
    pub account_class: AccountClass,
    pub opening: DebitCredit,
    pub movement: DebitCredit,
    pub closing: DebitCredit,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrialBalance {
    pub from: NaiveDate,
    pub through: NaiveDate,
    pub rows: Vec<TrialBalanceRow>,
    pub opening: DebitCredit,
    pub movement: DebitCredit,
    pub closing: DebitCredit,
    pub balanced: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatementRow {
    pub account_code: String,
    pub account_name: &'static str,
    pub account_class: AccountClass,
    pub amount_paise: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfitAndLoss {
    pub from: NaiveDate,
    pub through: NaiveDate,
    pub rows: Vec<StatementRow>,
    pub revenue_paise: i64,
    pub cost_of_sales_paise: i64,
    pub gross_profit_paise: i64,
    pub expenses_paise: i64,
    pub net_profit_paise: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BalanceSheet {
    pub as_of: NaiveDate,
    pub rows: Vec<StatementRow>,
    pub assets_paise: i64,
    pub liabilities_paise: i64,
    pub equity_paise: i64,
    pub accumulated_earnings_paise: i64,
    pub liabilities_and_equity_paise: i64,
    pub difference_paise: i64,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MoneyAccount {
    Cash,
    Bank,
}

impl MoneyAccount {
    fn code(self) -> &'static str {
        match self {
            Self::Cash => "cash",
            Self::Bank => "bank",
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoneyBookRow {
    pub journal_line_id: String,
    pub posting_date: String,
    pub source_type: String,
    pub source_id: String,
    pub reference: Option<String>,
    pub receipts_paise: i64,
    pub payments_paise: i64,
    pub running_balance_paise: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoneyBook {
    pub account: MoneyAccount,
    pub from: NaiveDate,
    pub through: NaiveDate,
    pub opening_paise: i64,
    pub receipts_paise: i64,
    pub payments_paise: i64,
    pub closing_paise: i64,
    pub entry_count: i64,
    pub rows: Vec<MoneyBookRow>,
}

impl Store {
    pub fn trial_balance(&self, from: NaiveDate, through: NaiveDate) -> Result<TrialBalance> {
        let user = self.active_account()?;
        validate_range(from, through)?;
        let balances = journal_balances(&self.db, &user.company_id, from, through, true)?;
        let mut opening_debit = 0;
        let mut opening_credit = 0;
        let mut period_debit = 0;
        let mut period_credit = 0;
        let mut closing_debit = 0;
        let mut closing_credit = 0;
        let mut rows = Vec::with_capacity(balances.len());
        for balance in balances {
            let closing = balance.closing();
            opening_debit += balance.opening.max(0);
            opening_credit += (-balance.opening).max(0);
            period_debit += balance.debit;
            period_credit += balance.credit;
            closing_debit += closing.max(0);
            closing_credit += (-closing).max(0);
            rows.push(TrialBalanceRow {
                account_code: balance.code,
                account_name: balance.name,
                account_class: balance.class,
                opening: DebitCredit::from_balance(balance.opening)?,
                movement: DebitCredit::from_values(balance.debit, balance.credit)?,
                closing: DebitCredit::from_balance(closing)?,
            });
        }
        let opening = DebitCredit::from_values(opening_debit, opening_credit)?;
        let movement = DebitCredit::from_values(period_debit, period_credit)?;
        let closing = DebitCredit::from_values(closing_debit, closing_credit)?;
        Ok(TrialBalance {
            from,
            through,
            rows,
            balanced: opening.equal() && movement.equal() && closing.equal(),
            opening,
            movement,
            closing,
        })
    }

    pub fn profit_and_loss(&self, from: NaiveDate, through: NaiveDate) -> Result<ProfitAndLoss> {
        let user = self.active_account()?;
        validate_range(from, through)?;
        let balances = journal_balances(&self.db, &user.company_id, from, through, false)?;
        let mut rows = Vec::new();
        let (mut revenue, mut costs, mut expenses) = (0, 0, 0);
        for balance in balances {
            let movement = balance.movement();
            if movement == 0 {
                continue;
            }
            match balance.class {
                AccountClass::Revenue => revenue -= movement,
                AccountClass::CostOfSales => costs += movement,
                AccountClass::Expense => expenses += movement,
                _ => continue,
            }
            rows.push(balance.statement_row(movement)?);
        }
        Ok(ProfitAndLoss {
            from,
            through,
            rows,
            revenue_paise: value(revenue)?,
            cost_of_sales_paise: value(costs)?,
            gross_profit_paise: value(revenue - costs)?,
            expenses_paise: value(expenses)?,
            net_profit_paise: value(revenue - costs - expenses)?,
        })
    }

    pub fn balance_sheet(&self, as_of: NaiveDate) -> Result<BalanceSheet> {
        let user = self.active_account()?;
        validate_date(as_of)?;
        // Start the movement on the cutoff day, then combine it with every earlier posting.
        let balances = journal_balances(&self.db, &user.company_id, as_of, as_of, true)?;
        let mut rows = Vec::new();
        let (mut assets, mut liabilities, mut equity, mut earnings) = (0, 0, 0, 0);
        for balance in balances {
            let closing = balance.closing();
            if closing == 0 {
                continue;
            }
            match balance.class {
                AccountClass::Asset => assets += closing,
                AccountClass::Liability => liabilities -= closing,
                AccountClass::Equity => equity -= closing,
                AccountClass::Revenue | AccountClass::CostOfSales | AccountClass::Expense => {
                    earnings -= closing;
                    continue;
                }
            }
            rows.push(balance.statement_row(closing)?);
        }
        if earnings != 0 {
            rows.push(StatementRow {
                account_code: "accumulated_earnings".into(),
                account_name: "Accumulated earnings",
                account_class: AccountClass::Equity,
                amount_paise: value(earnings)?,
            });
        }
        let equity = equity + earnings;
        let liabilities_and_equity = liabilities + equity;
        Ok(BalanceSheet {
            as_of,
            rows,
            assets_paise: value(assets)?,
            liabilities_paise: value(liabilities)?,
            equity_paise: value(equity)?,
            accumulated_earnings_paise: value(earnings)?,
            liabilities_and_equity_paise: value(liabilities_and_equity)?,
            difference_paise: value(assets - liabilities_and_equity)?,
        })
    }

    pub fn money_book(
        &self,
        account: MoneyAccount,
        from: NaiveDate,
        through: NaiveDate,
        limit: u32,
        offset: u32,
    ) -> Result<MoneyBook> {
        if !(1..=200).contains(&limit) {
            return Err(Error::Invalid(
                "Request between 1 and 200 money book entries at a time.",
            ));
        }
        self.query_money_book(account, from, through, i64::from(limit), offset)
    }

    pub fn money_book_export(
        &self,
        account: MoneyAccount,
        from: NaiveDate,
        through: NaiveDate,
    ) -> Result<MoneyBook> {
        self.query_money_book(account, from, through, -1, 0)
    }

    fn query_money_book(
        &self,
        account: MoneyAccount,
        from: NaiveDate,
        through: NaiveDate,
        limit: i64,
        offset: u32,
    ) -> Result<MoneyBook> {
        let user = self.active_account()?;
        validate_range(from, through)?;
        // Calculate totals and running balances over the complete period before applying pagination.
        let mut query = self.db.prepare(
            "WITH opening AS (
                SELECT coalesce(sum(debit_paise-credit_paise),0) AS amount FROM journal_lines
                WHERE company_id=?1 AND account_code=?2 AND posting_date<?3 AND deleted_at IS NULL
             ), period AS (
                SELECT id,posting_date,created_at,source_type,source_id,debit_paise,credit_paise
                FROM journal_lines WHERE company_id=?1 AND account_code=?2
                AND posting_date BETWEEN ?3 AND ?4 AND deleted_at IS NULL
             ), totals AS (
                SELECT coalesce(sum(debit_paise),0) AS receipts,coalesce(sum(credit_paise),0) AS payments,
                       count(*) AS entry_count FROM period
             ), page AS (
                SELECT *,sum(debit_paise-credit_paise) OVER (
                    ORDER BY posting_date,created_at,id ROWS UNBOUNDED PRECEDING
                ) AS running_change
                FROM period ORDER BY posting_date,created_at,id LIMIT ?5 OFFSET ?6
             )
             SELECT opening.amount,totals.receipts,totals.payments,totals.entry_count,
                    page.id,page.posting_date,page.source_type,page.source_id,coalesce(CASE WHEN page.source_type='payment_reversal' THEN 'Payment reversal' || coalesce(' · ' || p.reference,'') ELSE p.reference END,
                      'Refund ' || n.note_number || coalesce(' · ' || r.reference,''),
                      CASE WHEN a.id IS NOT NULL THEN coalesce(a.reference,'Customer advance') END,
                      'GST cash deposit · ' || g.reference,
                      'Supplier refund · ' || sn.reference || coalesce(' · ' || ss.reference,'')),
                    page.debit_paise,page.credit_paise,page.running_change
             FROM opening CROSS JOIN totals LEFT JOIN page ON 1=1
             LEFT JOIN payments p ON p.company_id=?1 AND page.source_type IN ('payment','payment_reversal') AND p.id=page.source_id
             LEFT JOIN customer_refunds r ON r.company_id=?1 AND page.source_type='customer_refund' AND r.id=page.source_id
             LEFT JOIN sales_credit_notes n ON n.company_id=r.company_id AND n.id=r.credit_note_id
             LEFT JOIN customer_advances a ON a.company_id=?1 AND page.source_type='customer_advance' AND a.id=page.source_id
             LEFT JOIN rcm_transactions g ON g.company_id=?1 AND page.source_type='gst_cash_deposit' AND g.id=page.source_id
             LEFT JOIN supplier_credit_settlements ss ON ss.company_id=?1 AND page.source_type='supplier_credit_settlement' AND ss.id=page.source_id
             LEFT JOIN purchase_credit_notes sn ON sn.company_id=ss.company_id AND sn.id=ss.credit_note_id
             ORDER BY page.posting_date,page.created_at,page.id",
        )?;
        let mut results = query.query(params![
            user.company_id,
            account.code(),
            from.to_string(),
            through.to_string(),
            limit,
            offset
        ])?;
        let mut book = MoneyBook {
            account,
            from,
            through,
            opening_paise: 0,
            receipts_paise: 0,
            payments_paise: 0,
            closing_paise: 0,
            entry_count: 0,
            rows: Vec::new(),
        };
        if let Some(row) = results.next()? {
            let opening = i128::from(row.get::<_, i64>(0)?);
            let receipts = i128::from(row.get::<_, i64>(1)?);
            let payments = i128::from(row.get::<_, i64>(2)?);
            book.opening_paise = value(opening)?;
            book.receipts_paise = value(receipts)?;
            book.payments_paise = value(payments)?;
            book.closing_paise = value(opening + receipts - payments)?;
            book.entry_count = row.get(3)?;
            let mut current = Some(row);
            while let Some(entry) = current {
                if let Some(id) = entry.get::<_, Option<String>>(4)? {
                    book.rows.push(MoneyBookRow {
                        journal_line_id: id,
                        posting_date: entry.get(5)?,
                        source_type: entry.get(6)?,
                        source_id: entry.get(7)?,
                        reference: entry.get(8)?,
                        receipts_paise: value(i128::from(entry.get::<_, i64>(9)?))?,
                        payments_paise: value(i128::from(entry.get::<_, i64>(10)?))?,
                        running_balance_paise: value(
                            opening + i128::from(entry.get::<_, i64>(11)?),
                        )?,
                    });
                }
                current = results.next()?;
            }
        }
        Ok(book)
    }
}

CREATE TABLE payment_reversals (
    payment_id TEXT NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    reversal_date TEXT NOT NULL,
    reason TEXT NOT NULL CHECK(length(trim(reason)) > 0),
    created_at TEXT NOT NULL,
    actor_user_id TEXT NOT NULL,
    device_id TEXT NOT NULL,
    PRIMARY KEY (company_id,payment_id),
    FOREIGN KEY(company_id,payment_id) REFERENCES payments(company_id,id),
    FOREIGN KEY(company_id,actor_user_id) REFERENCES company_users(company_id,id)
) STRICT;

CREATE TRIGGER payment_reversal_no_update BEFORE UPDATE ON payment_reversals
BEGIN SELECT RAISE(ABORT,'Payment reversals are append-only'); END;
CREATE TRIGGER payment_reversal_no_delete BEFORE DELETE ON payment_reversals
BEGIN SELECT RAISE(ABORT,'Payment reversals are append-only'); END;

ALTER TABLE journal_lines RENAME TO prior_journal_lines;

CREATE TABLE journal_lines (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    source_type TEXT NOT NULL CHECK(source_type IN ('opening_stock','sales_invoice','purchase_bill','payment','sales_credit_note','stock_adjustment','sales_invoice_cancellation','customer_refund','customer_advance','customer_advance_application','year_end_close','gst_cash_deposit','rcm_settlement','itc_claim','purchase_credit_note','party_opening_balance','supplier_credit_settlement','purchase_bill_cancellation','payment_reversal')),
    source_id TEXT NOT NULL,
    posting_date TEXT NOT NULL,
    account_code TEXT NOT NULL,
    party_id TEXT,
    supplier_id TEXT,
    debit_paise INTEGER NOT NULL CHECK(debit_paise>=0),
    credit_paise INTEGER NOT NULL CHECK(credit_paise>=0),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK(version>=1),
    device_id TEXT NOT NULL,
    deleted_at TEXT,
    CHECK((debit_paise=0)<>(credit_paise=0)),
    CHECK(party_id IS NULL OR supplier_id IS NULL),
    FOREIGN KEY(company_id,party_id) REFERENCES customers(company_id,id),
    FOREIGN KEY(company_id,supplier_id) REFERENCES suppliers(company_id,id)
) STRICT;

INSERT INTO journal_lines SELECT * FROM prior_journal_lines ORDER BY rowid;
DROP TABLE prior_journal_lines;

CREATE INDEX journal_by_date ON journal_lines(company_id,posting_date);
CREATE INDEX journal_by_source ON journal_lines(company_id,source_type,source_id);
CREATE INDEX journal_by_supplier ON journal_lines(company_id,supplier_id,posting_date)
    WHERE supplier_id IS NOT NULL;
CREATE INDEX journal_active_by_account_date ON journal_lines(company_id,account_code,posting_date,created_at,id)
    WHERE deleted_at IS NULL;

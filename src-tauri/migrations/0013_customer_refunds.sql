CREATE TABLE customer_refunds (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    credit_note_id TEXT NOT NULL,
    refund_date TEXT NOT NULL,
    mode TEXT NOT NULL CHECK(mode IN ('cash','bank')),
    amount_paise INTEGER NOT NULL CHECK(amount_paise>0),
    reference TEXT,
    reason TEXT NOT NULL CHECK(length(trim(reason)) BETWEEN 1 AND 1000),
    created_at TEXT NOT NULL,
    device_id TEXT NOT NULL,
    FOREIGN KEY(company_id,credit_note_id) REFERENCES sales_credit_notes(company_id,id)
) STRICT;

CREATE INDEX customer_refunds_by_note ON customer_refunds(company_id,credit_note_id);
CREATE TRIGGER customer_refunds_no_update BEFORE UPDATE ON customer_refunds
BEGIN SELECT RAISE(ABORT,'Posted refunds are immutable'); END;
CREATE TRIGGER customer_refunds_no_delete BEFORE DELETE ON customer_refunds
BEGIN SELECT RAISE(ABORT,'Posted refunds are immutable'); END;
CREATE TRIGGER customer_refunds_no_replace BEFORE INSERT ON customer_refunds
WHEN EXISTS(SELECT 1 FROM customer_refunds WHERE id=NEW.id)
BEGIN SELECT RAISE(ABORT,'Posted refunds are immutable'); END;

ALTER TABLE journal_lines RENAME TO prior_journal_lines;

CREATE TABLE journal_lines (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    source_type TEXT NOT NULL CHECK(source_type IN ('opening_stock','sales_invoice','purchase_bill','payment','sales_credit_note','stock_adjustment','sales_invoice_cancellation','customer_refund')),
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

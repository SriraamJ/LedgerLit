CREATE TABLE purchase_itc_records (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    bill_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('review','claim')),
    posting_date TEXT NOT NULL,
    filing_period TEXT,
    filing_reference TEXT,
    reference_key TEXT,
    cgst_paise INTEGER NOT NULL CHECK(cgst_paise >= 0),
    sgst_paise INTEGER NOT NULL CHECK(sgst_paise >= 0),
    utgst_paise INTEGER NOT NULL CHECK(utgst_paise >= 0),
    igst_paise INTEGER NOT NULL CHECK(igst_paise >= 0),
    request_json TEXT NOT NULL CHECK(json_valid(request_json)),
    CHECK(cgst_paise > 0 OR sgst_paise > 0 OR utgst_paise > 0 OR igst_paise > 0),
    CHECK((kind='claim' AND filing_period IS NOT NULL AND filing_reference IS NOT NULL AND reference_key IS NOT NULL)
       OR (kind='review' AND filing_period IS NULL AND filing_reference IS NULL AND reference_key IS NULL)),
    UNIQUE(company_id,bill_id,reference_key),
    FOREIGN KEY(company_id,bill_id) REFERENCES purchase_bills(company_id,id)
) STRICT;

CREATE INDEX purchase_itc_by_bill_date ON purchase_itc_records(company_id,bill_id,posting_date);

ALTER TABLE journal_lines RENAME TO prior_journal_lines;

CREATE TABLE journal_lines (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    source_type TEXT NOT NULL CHECK(source_type IN ('opening_stock','sales_invoice','purchase_bill','payment','sales_credit_note','stock_adjustment','sales_invoice_cancellation','customer_refund','customer_advance','customer_advance_application','year_end_close','gst_cash_deposit','rcm_settlement','itc_claim')),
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

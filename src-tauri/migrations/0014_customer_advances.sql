CREATE TABLE customer_advances (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    customer_id TEXT NOT NULL,
    receipt_date TEXT NOT NULL,
    mode TEXT NOT NULL CHECK(mode IN ('cash','bank')),
    amount_paise INTEGER NOT NULL CHECK(amount_paise>0),
    reference TEXT,
    request_json TEXT NOT NULL CHECK(json_valid(request_json)),
    created_at TEXT NOT NULL,
    device_id TEXT NOT NULL,
    UNIQUE(company_id,id),
    FOREIGN KEY(company_id,customer_id) REFERENCES customers(company_id,id)
) STRICT;

CREATE TABLE customer_advance_applications (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    advance_id TEXT NOT NULL,
    invoice_id TEXT NOT NULL,
    application_date TEXT NOT NULL,
    amount_paise INTEGER NOT NULL CHECK(amount_paise>0),
    request_json TEXT NOT NULL CHECK(json_valid(request_json)),
    created_at TEXT NOT NULL,
    device_id TEXT NOT NULL,
    FOREIGN KEY(company_id,advance_id) REFERENCES customer_advances(company_id,id),
    FOREIGN KEY(company_id,invoice_id) REFERENCES sales_invoices(company_id,id)
) STRICT;

CREATE INDEX customer_advances_by_customer ON customer_advances(company_id,customer_id,receipt_date);
CREATE INDEX advance_applications_by_advance ON customer_advance_applications(company_id,advance_id,application_date);
CREATE INDEX advance_applications_by_invoice ON customer_advance_applications(company_id,invoice_id,application_date);

ALTER TABLE journal_lines RENAME TO prior_journal_lines;

CREATE TABLE journal_lines (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    source_type TEXT NOT NULL CHECK(source_type IN ('opening_stock','sales_invoice','purchase_bill','payment','sales_credit_note','stock_adjustment','sales_invoice_cancellation','customer_refund','customer_advance','customer_advance_application')),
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

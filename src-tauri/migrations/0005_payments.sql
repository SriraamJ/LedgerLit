CREATE TABLE payments (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    customer_id TEXT,
    supplier_id TEXT,
    payment_date TEXT NOT NULL CHECK(date(payment_date,'+0 days') IS payment_date),
    mode TEXT NOT NULL CHECK(mode IN ('cash','bank')),
    reference TEXT,
    total_paise INTEGER NOT NULL CHECK(total_paise>0),
    request_json TEXT NOT NULL CHECK(json_valid(request_json)),
    snapshot_json TEXT NOT NULL CHECK(json_valid(snapshot_json)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK(version>=1),
    device_id TEXT NOT NULL,
    deleted_at TEXT,
    UNIQUE(company_id,id),
    CHECK((customer_id IS NULL)<>(supplier_id IS NULL)),
    FOREIGN KEY(company_id,customer_id) REFERENCES customers(company_id,id),
    FOREIGN KEY(company_id,supplier_id) REFERENCES suppliers(company_id,id)
) STRICT;

CREATE TABLE payment_allocations (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    payment_id TEXT NOT NULL,
    sales_invoice_id TEXT,
    purchase_bill_id TEXT,
    amount_paise INTEGER NOT NULL CHECK(amount_paise>0),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK(version>=1),
    device_id TEXT NOT NULL,
    deleted_at TEXT,
    CHECK((sales_invoice_id IS NULL)<>(purchase_bill_id IS NULL)),
    FOREIGN KEY(company_id,payment_id) REFERENCES payments(company_id,id),
    FOREIGN KEY(company_id,sales_invoice_id) REFERENCES sales_invoices(company_id,id),
    FOREIGN KEY(company_id,purchase_bill_id) REFERENCES purchase_bills(company_id,id)
) STRICT;

CREATE UNIQUE INDEX allocation_invoice_per_payment
    ON payment_allocations(company_id,payment_id,sales_invoice_id)
    WHERE sales_invoice_id IS NOT NULL;
CREATE UNIQUE INDEX allocation_bill_per_payment
    ON payment_allocations(company_id,payment_id,purchase_bill_id)
    WHERE purchase_bill_id IS NOT NULL;
CREATE INDEX allocations_by_invoice ON payment_allocations(company_id,sales_invoice_id)
    WHERE sales_invoice_id IS NOT NULL AND deleted_at IS NULL;
CREATE INDEX allocations_by_bill ON payment_allocations(company_id,purchase_bill_id)
    WHERE purchase_bill_id IS NOT NULL AND deleted_at IS NULL;
CREATE INDEX payments_by_date ON payments(company_id,payment_date);

CREATE TRIGGER payment_no_delete
BEFORE DELETE ON payments
BEGIN
    SELECT RAISE(ABORT, 'Payments must be retained');
END;

CREATE TRIGGER payment_no_replace
BEFORE INSERT ON payments
WHEN EXISTS (SELECT 1 FROM payments WHERE id=NEW.id)
BEGIN
    SELECT RAISE(ABORT, 'A payment with this identity already exists');
END;

ALTER TABLE journal_lines RENAME TO prior_journal_lines;

CREATE TABLE journal_lines (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    source_type TEXT NOT NULL CHECK(source_type IN ('opening_stock','sales_invoice','purchase_bill','payment')),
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

INSERT INTO journal_lines (
    id, company_id, source_type, source_id, posting_date, account_code, party_id, supplier_id,
    debit_paise, credit_paise, created_at, updated_at, version, device_id, deleted_at
)
SELECT id, company_id, source_type, source_id, posting_date, account_code, party_id, supplier_id,
       debit_paise, credit_paise, created_at, updated_at, version, device_id, deleted_at
FROM prior_journal_lines;

DROP TABLE prior_journal_lines;

CREATE INDEX journal_by_date ON journal_lines(company_id, posting_date);
CREATE INDEX journal_by_source ON journal_lines(company_id, source_type, source_id);
CREATE INDEX journal_by_supplier ON journal_lines(company_id, supplier_id, posting_date)
    WHERE supplier_id IS NOT NULL;

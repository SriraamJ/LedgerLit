CREATE TABLE customers (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    name TEXT NOT NULL,
    state_code TEXT NOT NULL,
    gstin TEXT,
    billing_address TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK(version>=1),
    device_id TEXT NOT NULL,
    deleted_at TEXT,
    UNIQUE(company_id, id)
) STRICT;

CREATE TABLE products (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    name TEXT NOT NULL,
    sale_price_paise INTEGER NOT NULL CHECK(sale_price_paise>=0),
    gst_bps INTEGER NOT NULL CHECK(gst_bps BETWEEN 0 AND 10000),
    opening_date TEXT NOT NULL,
    opening_milli INTEGER NOT NULL CHECK(opening_milli>=0),
    opening_unit_cost_paise INTEGER NOT NULL CHECK(opening_unit_cost_paise>=0),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK(version>=1),
    device_id TEXT NOT NULL,
    deleted_at TEXT,
    UNIQUE(company_id, id)
) STRICT;

CREATE TABLE invoice_series (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    year_id TEXT NOT NULL,
    prefix TEXT NOT NULL,
    next_number INTEGER NOT NULL DEFAULT 1 CHECK(next_number>=1),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK(version>=1),
    device_id TEXT NOT NULL,
    deleted_at TEXT,
    UNIQUE(company_id, year_id, prefix),
    UNIQUE(company_id, year_id, id),
    FOREIGN KEY(company_id,year_id) REFERENCES financial_years(company_id,id)
) STRICT;

CREATE TABLE sales_invoices (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    year_id TEXT NOT NULL,
    series_id TEXT NOT NULL,
    customer_id TEXT NOT NULL,
    invoice_number TEXT NOT NULL CHECK(length(invoice_number) BETWEEN 1 AND 16),
    invoice_date TEXT NOT NULL,
    request_json TEXT NOT NULL CHECK(json_valid(request_json)),
    snapshot_json TEXT NOT NULL CHECK(json_valid(snapshot_json)),
    net_paise INTEGER NOT NULL CHECK(net_paise>=0),
    tax_paise INTEGER NOT NULL CHECK(tax_paise>=0),
    total_paise INTEGER NOT NULL CHECK(total_paise=net_paise+tax_paise),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK(version>=1),
    device_id TEXT NOT NULL,
    deleted_at TEXT,
    UNIQUE(company_id, year_id, invoice_number),
    UNIQUE(company_id, id),
    FOREIGN KEY(company_id,year_id,series_id) REFERENCES invoice_series(company_id,year_id,id),
    FOREIGN KEY(company_id,customer_id) REFERENCES customers(company_id,id)
) STRICT;

CREATE TABLE sales_lines (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    invoice_id TEXT NOT NULL,
    product_id TEXT NOT NULL,
    position INTEGER NOT NULL CHECK(position>=1),
    quantity_milli INTEGER NOT NULL CHECK(quantity_milli>0),
    snapshot_json TEXT NOT NULL CHECK(json_valid(snapshot_json)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK(version>=1),
    device_id TEXT NOT NULL,
    deleted_at TEXT,
    UNIQUE(company_id, invoice_id, position),
    FOREIGN KEY(company_id,invoice_id) REFERENCES sales_invoices(company_id,id),
    FOREIGN KEY(company_id,product_id) REFERENCES products(company_id,id)
) STRICT;

CREATE TABLE stock_movements (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    product_id TEXT NOT NULL,
    source_type TEXT NOT NULL CHECK(source_type IN ('opening_stock', 'sales_invoice')),
    source_id TEXT NOT NULL,
    movement_date TEXT NOT NULL,
    quantity_milli INTEGER NOT NULL CHECK(quantity_milli<>0),
    value_paise INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK(version>=1),
    device_id TEXT NOT NULL,
    deleted_at TEXT,
    CHECK((source_type='opening_stock' AND quantity_milli>0 AND value_paise>=0) OR (source_type='sales_invoice' AND quantity_milli<0 AND value_paise<=0)),
    FOREIGN KEY(company_id,product_id) REFERENCES products(company_id,id)
) STRICT;

CREATE TABLE journal_lines (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    source_type TEXT NOT NULL CHECK(source_type IN ('opening_stock', 'sales_invoice')),
    source_id TEXT NOT NULL,
    posting_date TEXT NOT NULL,
    account_code TEXT NOT NULL,
    party_id TEXT,
    debit_paise INTEGER NOT NULL CHECK(debit_paise>=0),
    credit_paise INTEGER NOT NULL CHECK(credit_paise>=0),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK(version>=1),
    device_id TEXT NOT NULL,
    deleted_at TEXT,
    CHECK((debit_paise=0)<>(credit_paise=0)),
    FOREIGN KEY(company_id,party_id) REFERENCES customers(company_id,id)
) STRICT;

CREATE INDEX sales_by_date ON sales_invoices(company_id, invoice_date);
CREATE INDEX stock_by_product_date ON stock_movements(company_id, product_id, movement_date);
CREATE INDEX journal_by_date ON journal_lines(company_id, posting_date);
CREATE INDEX journal_by_source ON journal_lines(company_id, source_type, source_id);

CREATE TRIGGER sales_invoice_no_delete
BEFORE DELETE ON sales_invoices
BEGIN
    SELECT RAISE(ABORT, 'Sales invoices must be retained');
END;

CREATE TRIGGER sales_invoice_no_replace
BEFORE INSERT ON sales_invoices
WHEN EXISTS (
    SELECT 1 FROM sales_invoices
    WHERE id = NEW.id OR (
        company_id = NEW.company_id AND year_id = NEW.year_id AND invoice_number = NEW.invoice_number
    )
)
BEGIN
    SELECT RAISE(ABORT, 'A sales invoice with this identity already exists');
END;

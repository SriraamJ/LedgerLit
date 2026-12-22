CREATE TABLE sales_invoice_cancellations (
    invoice_id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    cancellation_date TEXT NOT NULL,
    reason TEXT NOT NULL CHECK(length(trim(reason)) BETWEEN 1 AND 1000),
    restored_value_paise INTEGER NOT NULL CHECK(restored_value_paise>=0),
    created_at TEXT NOT NULL,
    actor_user_id TEXT NOT NULL,
    device_id TEXT NOT NULL,
    FOREIGN KEY(company_id,invoice_id) REFERENCES sales_invoices(company_id,id),
    FOREIGN KEY(company_id,actor_user_id) REFERENCES company_users(company_id,id)
) STRICT;

CREATE TRIGGER sales_invoice_cancellations_no_update BEFORE UPDATE ON sales_invoice_cancellations
BEGIN SELECT RAISE(ABORT,'Invoice cancellations are immutable'); END;
CREATE TRIGGER sales_invoice_cancellations_no_delete BEFORE DELETE ON sales_invoice_cancellations
BEGIN SELECT RAISE(ABORT,'Invoice cancellations are immutable'); END;
CREATE TRIGGER sales_invoice_cancellations_no_replace BEFORE INSERT ON sales_invoice_cancellations
WHEN EXISTS(SELECT 1 FROM sales_invoice_cancellations WHERE invoice_id=NEW.invoice_id)
BEGIN SELECT RAISE(ABORT,'Invoice cancellations are immutable'); END;

ALTER TABLE stock_movements RENAME TO prior_stock_movements;
ALTER TABLE journal_lines RENAME TO prior_journal_lines;

CREATE TABLE stock_movements (id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    product_id TEXT NOT NULL,
    lot_id TEXT,
    sale_line_id TEXT,
    return_of_movement_id TEXT,
    source_type TEXT NOT NULL CHECK(source_type IN ('opening_stock','sales_invoice','purchase_bill','sales_credit_note','stock_adjustment','stock_transfer','sales_invoice_cancellation')),
    source_id TEXT NOT NULL,
    movement_date TEXT NOT NULL,
    quantity_milli INTEGER NOT NULL CHECK(quantity_milli<>0),
    value_paise INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK(version>=1),
    device_id TEXT NOT NULL,
    deleted_at TEXT,
    UNIQUE(company_id,id),
    CHECK((source_type='sales_invoice' AND quantity_milli<0 AND value_paise<=0)
          OR (source_type<>'sales_invoice' AND quantity_milli>0 AND value_paise>=0)
          OR (source_type IN ('stock_adjustment','stock_transfer') AND quantity_milli<0 AND value_paise<=0)),
    FOREIGN KEY(company_id,product_id) REFERENCES products(company_id,id),
    FOREIGN KEY(company_id,lot_id) REFERENCES stock_lots(company_id,id),
    FOREIGN KEY(company_id,sale_line_id) REFERENCES sales_lines(company_id,id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(company_id,return_of_movement_id) REFERENCES stock_movements(company_id,id)
) STRICT;

CREATE TABLE journal_lines (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    source_type TEXT NOT NULL CHECK(source_type IN ('opening_stock','sales_invoice','purchase_bill','payment','sales_credit_note','stock_adjustment','sales_invoice_cancellation')),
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

INSERT INTO stock_movements SELECT * FROM prior_stock_movements ORDER BY rowid;
INSERT INTO journal_lines SELECT * FROM prior_journal_lines ORDER BY rowid;

DROP TABLE prior_stock_movements;
DROP TABLE prior_journal_lines;

CREATE INDEX stock_by_product_date ON stock_movements(company_id,product_id,movement_date);
CREATE INDEX stock_by_source ON stock_movements(company_id,source_type,source_id,product_id);
CREATE INDEX stock_by_sale_line ON stock_movements(company_id,sale_line_id) WHERE sale_line_id IS NOT NULL;
CREATE INDEX stock_by_return_issue ON stock_movements(company_id,return_of_movement_id) WHERE return_of_movement_id IS NOT NULL;
CREATE INDEX journal_by_date ON journal_lines(company_id,posting_date);
CREATE INDEX journal_by_source ON journal_lines(company_id,source_type,source_id);
CREATE INDEX journal_by_supplier ON journal_lines(company_id,supplier_id,posting_date)
    WHERE supplier_id IS NOT NULL;
CREATE INDEX journal_active_by_account_date ON journal_lines(company_id,account_code,posting_date,created_at,id)
    WHERE deleted_at IS NULL;

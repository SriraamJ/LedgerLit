ALTER TABLE invoice_series ADD COLUMN document_kind TEXT NOT NULL DEFAULT 'sale'
    CHECK(document_kind IN ('sale','credit_note'));

CREATE UNIQUE INDEX sales_line_company_id ON sales_lines(company_id,id);

CREATE TABLE sales_credit_notes (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    invoice_id TEXT NOT NULL,
    year_id TEXT NOT NULL,
    series_id TEXT NOT NULL,
    note_number TEXT NOT NULL CHECK(length(note_number) BETWEEN 1 AND 16),
    note_date TEXT NOT NULL,
    gst_adjustment INTEGER NOT NULL CHECK(gst_adjustment IN (0,1)),
    net_paise INTEGER NOT NULL CHECK(net_paise>=0),
    tax_paise INTEGER NOT NULL CHECK(tax_paise>=0),
    total_paise INTEGER NOT NULL CHECK(total_paise=net_paise+tax_paise),
    receivable_credit_paise INTEGER NOT NULL CHECK(receivable_credit_paise BETWEEN 0 AND total_paise),
    request_json TEXT NOT NULL CHECK(json_valid(request_json)),
    snapshot_json TEXT NOT NULL CHECK(json_valid(snapshot_json)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK(version>=1),
    device_id TEXT NOT NULL,
    deleted_at TEXT,
    UNIQUE(company_id,id),
    UNIQUE(company_id,year_id,note_number),
    FOREIGN KEY(company_id,invoice_id) REFERENCES sales_invoices(company_id,id),
    FOREIGN KEY(company_id,year_id,series_id) REFERENCES invoice_series(company_id,year_id,id)
) STRICT;

CREATE TABLE sales_credit_note_lines (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    note_id TEXT NOT NULL,
    sale_line_id TEXT NOT NULL,
    returned_milli INTEGER NOT NULL CHECK(returned_milli>=0),
    net_paise INTEGER NOT NULL CHECK(net_paise>=0),
    snapshot_json TEXT NOT NULL CHECK(json_valid(snapshot_json)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK(version>=1),
    device_id TEXT NOT NULL,
    deleted_at TEXT,
    UNIQUE(company_id,note_id,sale_line_id),
    FOREIGN KEY(company_id,note_id) REFERENCES sales_credit_notes(company_id,id),
    FOREIGN KEY(company_id,sale_line_id) REFERENCES sales_lines(company_id,id)
) STRICT;

CREATE INDEX credit_notes_by_invoice ON sales_credit_notes(company_id,invoice_id,note_date);
CREATE INDEX credit_note_lines_by_sale ON sales_credit_note_lines(company_id,sale_line_id);

CREATE TRIGGER credit_note_no_delete
BEFORE DELETE ON sales_credit_notes
BEGIN
    SELECT RAISE(ABORT, 'Credit notes must be retained');
END;

CREATE TRIGGER credit_note_no_replace
BEFORE INSERT ON sales_credit_notes
WHEN EXISTS (
    SELECT 1 FROM sales_credit_notes WHERE id=NEW.id OR
      (company_id=NEW.company_id AND year_id=NEW.year_id AND note_number=NEW.note_number)
)
BEGIN
    SELECT RAISE(ABORT, 'A credit note with this identity already exists');
END;

ALTER TABLE stock_movements RENAME TO prior_stock_movements;
ALTER TABLE journal_lines RENAME TO prior_journal_lines;

CREATE TABLE stock_movements (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    product_id TEXT NOT NULL,
    lot_id TEXT,
    sale_line_id TEXT,
    return_of_movement_id TEXT,
    source_type TEXT NOT NULL CHECK(source_type IN ('opening_stock','sales_invoice','purchase_bill','sales_credit_note')),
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
          OR (source_type<>'sales_invoice' AND quantity_milli>0 AND value_paise>=0)),
    FOREIGN KEY(company_id,product_id) REFERENCES products(company_id,id),
    FOREIGN KEY(company_id,lot_id) REFERENCES stock_lots(company_id,id),
    FOREIGN KEY(company_id,sale_line_id) REFERENCES sales_lines(company_id,id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(company_id,return_of_movement_id) REFERENCES stock_movements(company_id,id)
) STRICT;

CREATE TABLE journal_lines (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    source_type TEXT NOT NULL CHECK(source_type IN ('opening_stock','sales_invoice','purchase_bill','payment','sales_credit_note')),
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

INSERT INTO stock_movements (
    id,company_id,product_id,lot_id,source_type,source_id,movement_date,quantity_milli,value_paise,
    created_at,updated_at,version,device_id,deleted_at
)
SELECT id,company_id,product_id,lot_id,source_type,source_id,movement_date,quantity_milli,value_paise,
       created_at,updated_at,version,device_id,deleted_at
FROM prior_stock_movements ORDER BY rowid;

INSERT INTO journal_lines (
    id,company_id,source_type,source_id,posting_date,account_code,party_id,supplier_id,debit_paise,credit_paise,
    created_at,updated_at,version,device_id,deleted_at
)
SELECT id,company_id,source_type,source_id,posting_date,account_code,party_id,supplier_id,debit_paise,credit_paise,
       created_at,updated_at,version,device_id,deleted_at
FROM prior_journal_lines;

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

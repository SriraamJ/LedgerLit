ALTER TABLE stock_movements RENAME TO prior_stock_movements;
ALTER TABLE journal_lines RENAME TO prior_journal_lines;

CREATE TABLE suppliers (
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
    UNIQUE(company_id,id)
) STRICT;

CREATE TABLE purchase_bills (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    year_id TEXT NOT NULL,
    supplier_id TEXT NOT NULL,
    reference_key TEXT NOT NULL,
    bill_date TEXT NOT NULL,
    reverse_charge INTEGER NOT NULL CHECK(reverse_charge IN (0,1)),
    request_json TEXT NOT NULL CHECK(json_valid(request_json)),
    snapshot_json TEXT NOT NULL CHECK(json_valid(snapshot_json)),
    net_paise INTEGER NOT NULL CHECK(net_paise>=0),
    gst_paise INTEGER NOT NULL CHECK(gst_paise>=0),
    payable_paise INTEGER NOT NULL CHECK(payable_paise=net_paise+CASE reverse_charge WHEN 1 THEN 0 ELSE gst_paise END),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK(version>=1),
    device_id TEXT NOT NULL,
    deleted_at TEXT,
    UNIQUE(company_id,id),
    UNIQUE(company_id,supplier_id,year_id,reference_key),
    FOREIGN KEY(company_id,year_id) REFERENCES financial_years(company_id,id),
    FOREIGN KEY(company_id,supplier_id) REFERENCES suppliers(company_id,id)
) STRICT;

CREATE TABLE purchase_lines (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    bill_id TEXT NOT NULL,
    product_id TEXT NOT NULL,
    position INTEGER NOT NULL CHECK(position>=1),
    quantity_milli INTEGER NOT NULL CHECK(quantity_milli>0),
    itc_status TEXT NOT NULL CHECK(itc_status IN ('eligible','ineligible','blocked')),
    snapshot_json TEXT NOT NULL CHECK(json_valid(snapshot_json)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK(version>=1),
    device_id TEXT NOT NULL,
    deleted_at TEXT,
    UNIQUE(company_id,id),
    UNIQUE(company_id,bill_id,position),
    FOREIGN KEY(company_id,bill_id) REFERENCES purchase_bills(company_id,id),
    FOREIGN KEY(company_id,product_id) REFERENCES products(company_id,id)
) STRICT;

CREATE TABLE stock_lots (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    product_id TEXT NOT NULL,
    purchase_line_id TEXT,
    received_on TEXT NOT NULL,
    receipt_sequence INTEGER NOT NULL CHECK(receipt_sequence>=1),
    received_milli INTEGER NOT NULL CHECK(received_milli>0),
    received_value_paise INTEGER NOT NULL CHECK(received_value_paise>=0),
    remaining_milli INTEGER NOT NULL CHECK(remaining_milli BETWEEN 0 AND received_milli),
    remaining_value_paise INTEGER NOT NULL CHECK(remaining_value_paise BETWEEN 0 AND received_value_paise),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK(version>=1),
    device_id TEXT NOT NULL,
    deleted_at TEXT,
    UNIQUE(company_id,id),
    UNIQUE(company_id,product_id,receipt_sequence),
    UNIQUE(company_id,purchase_line_id),
    CHECK(remaining_milli>0 OR remaining_value_paise=0),
    FOREIGN KEY(company_id,product_id) REFERENCES products(company_id,id),
    FOREIGN KEY(company_id,purchase_line_id) REFERENCES purchase_lines(company_id,id)
) STRICT;

CREATE TABLE stock_movements (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    product_id TEXT NOT NULL,
    lot_id TEXT,
    source_type TEXT NOT NULL CHECK(source_type IN ('opening_stock','sales_invoice','purchase_bill')),
    source_id TEXT NOT NULL,
    movement_date TEXT NOT NULL,
    quantity_milli INTEGER NOT NULL CHECK(quantity_milli<>0),
    value_paise INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK(version>=1),
    device_id TEXT NOT NULL,
    deleted_at TEXT,
    CHECK((source_type IN ('opening_stock','purchase_bill') AND quantity_milli>0 AND value_paise>=0)
          OR (source_type='sales_invoice' AND quantity_milli<0 AND value_paise<=0)),
    FOREIGN KEY(company_id,product_id) REFERENCES products(company_id,id),
    FOREIGN KEY(company_id,lot_id) REFERENCES stock_lots(company_id,id)
) STRICT;

CREATE TABLE journal_lines (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    source_type TEXT NOT NULL CHECK(source_type IN ('opening_stock','sales_invoice','purchase_bill')),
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

-- Existing products had one opening lot. Carry forward the remaining book value
-- from their ledger without restating prior transactions or cost of goods sold.
INSERT INTO stock_lots (
    id, company_id, product_id, received_on, receipt_sequence, received_milli,
    received_value_paise, remaining_milli, remaining_value_paise, created_at, updated_at, device_id
)
SELECT p.id, p.company_id, p.id, p.opening_date, 1, p.opening_milli,
       sum(CASE WHEN m.source_type='opening_stock' THEN m.value_paise ELSE 0 END),
       sum(m.quantity_milli), sum(m.value_paise), p.created_at, p.updated_at, p.device_id
FROM products p
JOIN prior_stock_movements m ON m.company_id=p.company_id AND m.product_id=p.id AND m.deleted_at IS NULL
WHERE p.opening_milli>0
GROUP BY p.company_id,p.id;

INSERT INTO stock_movements (
    id, company_id, product_id, lot_id, source_type, source_id, movement_date,
    quantity_milli, value_paise, created_at, updated_at, version, device_id, deleted_at
)
SELECT m.id, m.company_id, m.product_id, l.id, m.source_type, m.source_id, m.movement_date,
       m.quantity_milli, m.value_paise, m.created_at, m.updated_at, m.version, m.device_id, m.deleted_at
FROM prior_stock_movements m
LEFT JOIN stock_lots l ON l.company_id=m.company_id AND l.product_id=m.product_id;

INSERT INTO journal_lines (
    id, company_id, source_type, source_id, posting_date, account_code, party_id,
    debit_paise, credit_paise, created_at, updated_at, version, device_id, deleted_at
)
SELECT id, company_id, source_type, source_id, posting_date, account_code, party_id,
       debit_paise, credit_paise, created_at, updated_at, version, device_id, deleted_at
FROM prior_journal_lines;

DROP TABLE prior_stock_movements;
DROP TABLE prior_journal_lines;

CREATE INDEX stock_by_product_date ON stock_movements(company_id, product_id, movement_date);
CREATE INDEX stock_fifo ON stock_lots(company_id, product_id, received_on, receipt_sequence)
    WHERE remaining_milli>0 AND deleted_at IS NULL;
CREATE INDEX journal_by_date ON journal_lines(company_id, posting_date);
CREATE INDEX journal_by_source ON journal_lines(company_id, source_type, source_id);
CREATE INDEX journal_by_supplier ON journal_lines(company_id, supplier_id, posting_date)
    WHERE supplier_id IS NOT NULL;
CREATE INDEX purchases_by_date ON purchase_bills(company_id, bill_date);
CREATE UNIQUE INDEX active_supplier_gstin ON suppliers(company_id, gstin)
    WHERE gstin IS NOT NULL AND deleted_at IS NULL;

CREATE TRIGGER purchase_bill_no_delete
BEFORE DELETE ON purchase_bills
BEGIN
    SELECT RAISE(ABORT, 'Purchase bills must be retained');
END;

CREATE TRIGGER purchase_bill_no_replace
BEFORE INSERT ON purchase_bills
WHEN EXISTS (
    SELECT 1 FROM purchase_bills
    WHERE id=NEW.id OR (company_id=NEW.company_id AND supplier_id=NEW.supplier_id
        AND year_id=NEW.year_id AND reference_key=NEW.reference_key)
)
BEGIN
    SELECT RAISE(ABORT, 'A purchase bill with this identity already exists');
END;

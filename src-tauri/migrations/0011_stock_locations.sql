CREATE TABLE stock_locations (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    name TEXT NOT NULL COLLATE NOCASE CHECK(length(trim(name)) BETWEEN 1 AND 100 AND name<>'Main'),
    created_at TEXT NOT NULL,
    UNIQUE(company_id,name)
) STRICT;

-- NULL means the company's Main location, including all historical lots.
ALTER TABLE stock_lots ADD COLUMN location_id TEXT REFERENCES stock_locations(id);
CREATE INDEX stock_fifo_location ON stock_lots(company_id,product_id,location_id,received_on,receipt_sequence)
    WHERE remaining_milli>0 AND deleted_at IS NULL;

ALTER TABLE stock_movements RENAME TO prior_stock_movements;
CREATE TABLE stock_movements (id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    product_id TEXT NOT NULL,
    lot_id TEXT,
    sale_line_id TEXT,
    return_of_movement_id TEXT,
    source_type TEXT NOT NULL CHECK(source_type IN ('opening_stock','sales_invoice','purchase_bill','sales_credit_note','stock_adjustment','stock_transfer')),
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

INSERT INTO stock_movements SELECT * FROM prior_stock_movements ORDER BY rowid;
DROP TABLE prior_stock_movements;

CREATE INDEX stock_by_product_date ON stock_movements(company_id,product_id,movement_date);
CREATE INDEX stock_by_source ON stock_movements(company_id,source_type,source_id,product_id);
CREATE INDEX stock_by_sale_line ON stock_movements(company_id,sale_line_id) WHERE sale_line_id IS NOT NULL;
CREATE INDEX stock_by_return_issue ON stock_movements(company_id,return_of_movement_id) WHERE return_of_movement_id IS NOT NULL;

CREATE TABLE stock_transfers (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    product_id TEXT NOT NULL,
    from_location_id TEXT REFERENCES stock_locations(id),
    to_location_id TEXT REFERENCES stock_locations(id),
    transfer_date TEXT NOT NULL,
    quantity_milli INTEGER NOT NULL CHECK(quantity_milli>0),
    value_paise INTEGER NOT NULL CHECK(value_paise>=0),
    reason TEXT NOT NULL,
    request_json TEXT NOT NULL CHECK(json_valid(request_json)),
    snapshot_json TEXT NOT NULL CHECK(json_valid(snapshot_json)),
    created_at TEXT NOT NULL,
    CHECK(from_location_id IS NOT to_location_id),
    FOREIGN KEY(company_id,product_id) REFERENCES products(company_id,id)
) STRICT;

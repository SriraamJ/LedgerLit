CREATE TABLE draft_purchase_order_requests (
    company_id TEXT NOT NULL REFERENCES companies(id),
    id TEXT NOT NULL,
    request_json TEXT NOT NULL CHECK(json_valid(request_json)),
    result_json TEXT NOT NULL CHECK(json_valid(result_json)),
    PRIMARY KEY(company_id,id)
) STRICT;

CREATE TABLE draft_purchase_orders (
    company_id TEXT NOT NULL REFERENCES companies(id),
    id TEXT NOT NULL,
    number INTEGER NOT NULL CHECK(number>0),
    supplier_id TEXT NOT NULL,
    location_id TEXT REFERENCES stock_locations(id),
    created_on TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    revision INTEGER NOT NULL DEFAULT 1 CHECK(revision>0),
    notes TEXT NOT NULL DEFAULT '',
    lines_json TEXT NOT NULL CHECK(json_valid(lines_json) AND json_array_length(lines_json)>0),
    discarded_at TEXT,
    PRIMARY KEY(company_id,id),
    UNIQUE(company_id,number),
    FOREIGN KEY(company_id,supplier_id) REFERENCES suppliers(company_id,id)
) STRICT;

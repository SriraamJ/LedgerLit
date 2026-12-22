CREATE TABLE warehouse_stock_counts (
    company_id TEXT NOT NULL REFERENCES companies(id),
    id TEXT NOT NULL,
    number INTEGER NOT NULL CHECK(number>0),
    location_id TEXT REFERENCES stock_locations(id),
    created_on TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    revision INTEGER NOT NULL DEFAULT 1 CHECK(revision>0),
    review_json TEXT CHECK(review_json IS NULL OR json_valid(review_json)),
    posted_on TEXT,
    discarded_at TEXT,
    PRIMARY KEY(company_id,id),
    UNIQUE(company_id,number),
    CHECK(posted_on IS NULL OR (review_json IS NOT NULL AND discarded_at IS NULL))
) STRICT;

CREATE TABLE warehouse_stock_count_lines (
    company_id TEXT NOT NULL,
    count_id TEXT NOT NULL,
    product_id TEXT NOT NULL,
    adjustment_id TEXT NOT NULL,
    expected_milli INTEGER NOT NULL CHECK(expected_milli>=0),
    expected_value_paise INTEGER NOT NULL CHECK(expected_value_paise>=0),
    last_movement_id TEXT,
    counted_milli INTEGER CHECK(counted_milli>=0),
    unit_cost_paise INTEGER CHECK(unit_cost_paise>=0),
    PRIMARY KEY(company_id,count_id,product_id),
    FOREIGN KEY(company_id,count_id) REFERENCES warehouse_stock_counts(company_id,id),
    FOREIGN KEY(company_id,product_id) REFERENCES products(company_id,id)
) STRICT;

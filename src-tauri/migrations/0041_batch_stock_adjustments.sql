CREATE TABLE batch_stock_adjustment_runs (
    company_id TEXT NOT NULL REFERENCES companies(id),
    id TEXT NOT NULL,
    request_json TEXT NOT NULL CHECK(json_valid(request_json)),
    result_json TEXT NOT NULL CHECK(json_valid(result_json)),
    PRIMARY KEY(company_id,id)
) STRICT;

CREATE INDEX stock_movements_by_lot ON stock_movements(company_id,lot_id)
    WHERE lot_id IS NOT NULL AND deleted_at IS NULL;

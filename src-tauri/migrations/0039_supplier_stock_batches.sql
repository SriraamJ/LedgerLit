CREATE TABLE supplier_stock_batches (
    company_id TEXT NOT NULL,
    purchase_line_id TEXT PRIMARY KEY NOT NULL,
    supplier_batch_number TEXT,
    expiry_date TEXT,
    CHECK(supplier_batch_number IS NOT NULL OR expiry_date IS NOT NULL),
    CHECK(supplier_batch_number IS NULL OR length(trim(supplier_batch_number)) BETWEEN 1 AND 100),
    CHECK(expiry_date IS NULL OR length(expiry_date)=10),
    FOREIGN KEY(company_id,purchase_line_id) REFERENCES purchase_lines(company_id,id)
) STRICT;

ALTER TABLE stock_lots ADD COLUMN supplier_batch_line_id TEXT REFERENCES supplier_stock_batches(purchase_line_id);

CREATE INDEX supplier_batches_by_expiry ON supplier_stock_batches(company_id,expiry_date)
    WHERE expiry_date IS NOT NULL;
CREATE INDEX stock_on_hand_by_supplier_batch ON stock_lots(company_id,supplier_batch_line_id,location_id)
    WHERE supplier_batch_line_id IS NOT NULL AND remaining_milli>0 AND deleted_at IS NULL;

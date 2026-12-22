ALTER TABLE products ADD COLUMN barcode TEXT
    CHECK(barcode IS NULL OR length(barcode) BETWEEN 1 AND 128);

CREATE UNIQUE INDEX products_active_barcode
    ON products(company_id, barcode)
    WHERE barcode IS NOT NULL AND deleted_at IS NULL;

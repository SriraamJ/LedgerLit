ALTER TABLE products ADD COLUMN minimum_stock_milli INTEGER
    CHECK (minimum_stock_milli IS NULL OR minimum_stock_milli BETWEEN 0 AND 9007199254740991);

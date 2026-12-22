CREATE TABLE product_margin_settings (
    company_id TEXT PRIMARY KEY NOT NULL REFERENCES companies(id),
    minimum_bps INTEGER NOT NULL CHECK(minimum_bps BETWEEN 0 AND 10000)
) STRICT;

CREATE TABLE purchase_receipt_costs (
    company_id TEXT NOT NULL,
    lot_id TEXT NOT NULL,
    amount_paise INTEGER NOT NULL CHECK(amount_paise BETWEEN 0 AND 9007199254740991),
    description TEXT NOT NULL,
    PRIMARY KEY(company_id, lot_id),
    FOREIGN KEY(company_id, lot_id) REFERENCES stock_lots(company_id, id)
) STRICT;

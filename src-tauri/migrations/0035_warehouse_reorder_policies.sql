CREATE TABLE warehouse_reorder_policies (
    company_id TEXT NOT NULL REFERENCES companies(id),
    id TEXT NOT NULL,
    product_id TEXT NOT NULL,
    location_id TEXT REFERENCES stock_locations(id),
    minimum_milli INTEGER CHECK(minimum_milli >= 0),
    supplier_id TEXT,
    lead_days INTEGER CHECK(lead_days IS NULL OR (lead_days BETWEEN 0 AND 365 AND supplier_id IS NOT NULL)),
    PRIMARY KEY(company_id,id),
    FOREIGN KEY(company_id,product_id) REFERENCES products(company_id,id),
    FOREIGN KEY(company_id,supplier_id) REFERENCES suppliers(company_id,id)
) STRICT;

CREATE UNIQUE INDEX warehouse_reorder_policy_identity
ON warehouse_reorder_policies(company_id,product_id,coalesce(location_id,''));

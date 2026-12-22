CREATE TABLE party_opening_balances (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    customer_id TEXT,
    supplier_id TEXT,
    opening_date TEXT NOT NULL,
    reference TEXT NOT NULL,
    amount_paise INTEGER NOT NULL CHECK(amount_paise>0),
    CHECK((customer_id IS NULL)<>(supplier_id IS NULL)),
    UNIQUE(company_id,id),
    UNIQUE(company_id,customer_id),
    UNIQUE(company_id,supplier_id),
    FOREIGN KEY(company_id,customer_id) REFERENCES customers(company_id,id),
    FOREIGN KEY(company_id,supplier_id) REFERENCES suppliers(company_id,id)
) STRICT;

CREATE TABLE opening_balance_allocations (
    company_id TEXT NOT NULL,
    payment_id TEXT NOT NULL,
    balance_id TEXT NOT NULL,
    amount_paise INTEGER NOT NULL CHECK(amount_paise>0),
    PRIMARY KEY (company_id,payment_id,balance_id),
    FOREIGN KEY(company_id,payment_id) REFERENCES payments(company_id,id),
    FOREIGN KEY(company_id,balance_id) REFERENCES party_opening_balances(company_id,id)
) STRICT;

CREATE INDEX opening_allocations_by_balance ON opening_balance_allocations(company_id,balance_id);

CREATE TABLE local_backup_schedule (
    company_id TEXT PRIMARY KEY NOT NULL REFERENCES companies(id),
    interval_days INTEGER NOT NULL CHECK(interval_days IN (1,7)),
    enabled INTEGER NOT NULL CHECK(enabled IN (0,1))
) STRICT;

CREATE TABLE stock_activity_settings (
    company_id TEXT PRIMARY KEY NOT NULL REFERENCES companies(id),
    inactivity_days INTEGER NOT NULL CHECK(inactivity_days BETWEEN 1 AND 3650)
) STRICT;

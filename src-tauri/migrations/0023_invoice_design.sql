CREATE TABLE invoice_designs (
    company_id TEXT PRIMARY KEY NOT NULL REFERENCES companies(id),
    settings_json TEXT NOT NULL CHECK(json_valid(settings_json))
) STRICT;

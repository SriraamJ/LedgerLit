CREATE TABLE gst_filing_records (
    company_id TEXT NOT NULL REFERENCES companies(id),
    form TEXT NOT NULL CHECK(form IN ('gstr1','gstr3b')),
    period_start TEXT NOT NULL,
    filing_month TEXT NOT NULL,
    reference TEXT NOT NULL,
    reference_key TEXT NOT NULL,
    filed_on TEXT NOT NULL,
    reopened_at TEXT,
    figures_json TEXT CHECK(figures_json IS NULL OR json_valid(figures_json)),
    PRIMARY KEY (company_id,form,filing_month),
    UNIQUE (company_id,form,reference_key),
    CHECK((form='gstr1' AND figures_json IS NULL) OR (form='gstr3b' AND figures_json IS NOT NULL))
) STRICT;

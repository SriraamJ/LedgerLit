CREATE TABLE gstr1_filing_frequencies (
    company_id TEXT NOT NULL REFERENCES companies(id),
    quarter_start TEXT NOT NULL,
    frequency TEXT NOT NULL CHECK(frequency IN ('monthly','quarterly')),
    PRIMARY KEY (company_id, quarter_start)
) STRICT;

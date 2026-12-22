ALTER TABLE products ADD COLUMN filing_hsn TEXT;
ALTER TABLE products ADD COLUMN filing_uqc TEXT;

CREATE TABLE sales_line_filing_classifications (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    sale_line_id TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK(revision>=1),
    hsn TEXT NOT NULL,
    uqc TEXT NOT NULL,
    reason TEXT NOT NULL CHECK(length(trim(reason))>0),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL CHECK(updated_at=created_at),
    version INTEGER NOT NULL DEFAULT 1 CHECK(version=1),
    device_id TEXT NOT NULL,
    deleted_at TEXT CHECK(deleted_at IS NULL),
    UNIQUE(company_id,sale_line_id,revision),
    FOREIGN KEY(company_id,sale_line_id) REFERENCES sales_lines(company_id,id)
) STRICT;

CREATE TRIGGER filing_classification_no_update
BEFORE UPDATE ON sales_line_filing_classifications
BEGIN
    SELECT RAISE(ABORT, 'Filing classifications are append-only');
END;

CREATE TRIGGER filing_classification_no_delete
BEFORE DELETE ON sales_line_filing_classifications
BEGIN
    SELECT RAISE(ABORT, 'Filing classifications are append-only');
END;

CREATE TRIGGER filing_classification_no_replace
BEFORE INSERT ON sales_line_filing_classifications
WHEN EXISTS (SELECT 1 FROM sales_line_filing_classifications WHERE id=NEW.id OR
    (company_id=NEW.company_id AND sale_line_id=NEW.sale_line_id AND revision=NEW.revision))
BEGIN
    SELECT RAISE(ABORT, 'Filing classifications are append-only');
END;

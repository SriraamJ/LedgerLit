CREATE TABLE document_corrections (
    company_id TEXT NOT NULL REFERENCES companies(id),
    kind TEXT NOT NULL CHECK(kind IN ('sale','purchase')),
    original_id TEXT NOT NULL,
    replacement_id TEXT NOT NULL,
    review_json TEXT NOT NULL,
    review_token TEXT NOT NULL,
    PRIMARY KEY(company_id,kind,original_id),
    UNIQUE(company_id,kind,replacement_id),
    CHECK(original_id<>replacement_id)
) STRICT;

CREATE TRIGGER document_correction_no_update BEFORE UPDATE ON document_corrections
BEGIN SELECT RAISE(ABORT,'Document corrections are append-only'); END;
CREATE TRIGGER document_correction_no_delete BEFORE DELETE ON document_corrections
BEGIN SELECT RAISE(ABORT,'Document corrections are append-only'); END;

CREATE TABLE transaction_drafts (
    company_id TEXT NOT NULL REFERENCES companies(id),
    id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('sale', 'purchase')),
    party_name TEXT NOT NULL,
    document_date TEXT NOT NULL,
    reference TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    form_json TEXT NOT NULL CHECK (json_valid(form_json) AND json_type(form_json) = 'object'),
    revision INTEGER NOT NULL DEFAULT 1 CHECK (revision >= 1),
    PRIMARY KEY (company_id, id)
) STRICT;

CREATE INDEX transaction_drafts_by_kind
ON transaction_drafts(company_id, kind, updated_at DESC);

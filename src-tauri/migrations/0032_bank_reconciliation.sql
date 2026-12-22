CREATE TABLE bank_statement_lines (
    id TEXT NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies(id),
    posting_date TEXT NOT NULL,
    amount_paise INTEGER NOT NULL CHECK(amount_paise<>0),
    description TEXT NOT NULL,
    reference TEXT NOT NULL,
    occurrence INTEGER NOT NULL CHECK(occurrence>0),
    PRIMARY KEY(company_id,id),
    UNIQUE(company_id,posting_date,amount_paise,description,reference,occurrence)
) STRICT;

CREATE INDEX bank_statement_by_date ON bank_statement_lines(company_id,posting_date,id);
CREATE UNIQUE INDEX reconciliation_journal_identity ON journal_lines(company_id,id);

CREATE TABLE bank_matches (
    company_id TEXT NOT NULL,
    statement_id TEXT NOT NULL,
    journal_id TEXT NOT NULL,
    PRIMARY KEY(company_id,statement_id),
    UNIQUE(company_id,journal_id),
    FOREIGN KEY(company_id,statement_id) REFERENCES bank_statement_lines(company_id,id),
    FOREIGN KEY(company_id,journal_id) REFERENCES journal_lines(company_id,id)
) STRICT;

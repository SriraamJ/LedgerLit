CREATE INDEX journal_active_by_account_date
    ON journal_lines(company_id,account_code,posting_date,created_at,id)
    WHERE deleted_at IS NULL;

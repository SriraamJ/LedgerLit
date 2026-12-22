ALTER TABLE company_users ADD COLUMN owner_recovery_hash TEXT
    CHECK (owner_recovery_hash IS NULL OR role = 'owner');

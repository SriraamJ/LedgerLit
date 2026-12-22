CREATE TABLE companies (
    id TEXT PRIMARY KEY NOT NULL,
    legal_name TEXT NOT NULL CHECK (length(trim(legal_name)) > 0),
    trade_name TEXT,
    gstin TEXT CHECK (gstin IS NULL OR length(gstin) = 15),
    pan TEXT GENERATED ALWAYS AS (substr(gstin, 3, 10)) STORED,
    state_code TEXT NOT NULL CHECK (state_code GLOB '[0-9][0-9]'),
    address_json TEXT NOT NULL CHECK (json_valid(address_json) AND json_type(address_json) = 'object'),
    bank_details_json TEXT CHECK (
        bank_details_json IS NULL OR (json_valid(bank_details_json) AND json_type(bank_details_json) = 'object')
    ),
    logo BLOB,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
    device_id TEXT NOT NULL,
    deleted_at TEXT,
    CHECK (gstin IS NULL OR substr(gstin, 1, 2) = state_code)
) STRICT;

CREATE TABLE company_users (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies (id),
    display_name TEXT NOT NULL CHECK (length(trim(display_name)) > 0),
    role TEXT NOT NULL CHECK (role IN ('owner', 'auditor')),
    credential_hash TEXT NOT NULL CHECK (length(credential_hash) > 0),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
    device_id TEXT NOT NULL,
    deleted_at TEXT,
    UNIQUE (company_id, id)
) STRICT;

CREATE UNIQUE INDEX company_one_active_owner
    ON company_users (company_id)
    WHERE role = 'owner' AND deleted_at IS NULL;

CREATE TABLE taxpayer_registrations (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies (id),
    effective_on TEXT NOT NULL CHECK (date(effective_on, '+0 days') IS effective_on),
    taxpayer_type TEXT NOT NULL CHECK (taxpayer_type IN ('regular', 'composition', 'unregistered')),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
    device_id TEXT NOT NULL,
    deleted_at TEXT
) STRICT;

-- The latest active entry on or before the document date provides its taxpayer type.
CREATE UNIQUE INDEX taxpayer_registration_by_company_date
    ON taxpayer_registrations (company_id, effective_on)
    WHERE deleted_at IS NULL;

CREATE TABLE financial_years (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies (id),
    starts_on TEXT NOT NULL CHECK (date(starts_on, 'start of month') IS starts_on),
    ends_before TEXT NOT NULL CHECK (date(starts_on, '+12 months') IS ends_before),
    closed_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
    device_id TEXT NOT NULL,
    deleted_at TEXT,
    UNIQUE (company_id, id)
) STRICT;

CREATE INDEX financial_year_by_company_start
    ON financial_years (company_id, starts_on)
    WHERE deleted_at IS NULL;

CREATE TRIGGER financial_year_prevent_overlap_insert
BEFORE INSERT ON financial_years
WHEN NEW.deleted_at IS NULL AND EXISTS (
    SELECT 1 FROM financial_years
    WHERE company_id = NEW.company_id AND deleted_at IS NULL
      AND starts_on < NEW.ends_before AND ends_before > NEW.starts_on
)
BEGIN
    SELECT RAISE(ABORT, 'Financial years must not overlap');
END;

CREATE TRIGGER financial_year_prevent_overlap_update
BEFORE UPDATE OF company_id, starts_on, ends_before, deleted_at ON financial_years
WHEN NEW.deleted_at IS NULL AND EXISTS (
    SELECT 1 FROM financial_years
    WHERE company_id = NEW.company_id AND id <> OLD.id AND deleted_at IS NULL
      AND starts_on < NEW.ends_before AND ends_before > NEW.starts_on
)
BEGIN
    SELECT RAISE(ABORT, 'Financial years must not overlap');
END;

CREATE TABLE filing_periods (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies (id),
    starts_on TEXT NOT NULL CHECK (date(starts_on, 'start of month') IS starts_on),
    gstr1_exported_at TEXT,
    gstr1_filed_at TEXT,
    locked_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
    device_id TEXT NOT NULL,
    deleted_at TEXT CHECK (deleted_at IS NULL),
    UNIQUE (company_id, starts_on),
    CHECK (gstr1_filed_at IS NULL OR gstr1_exported_at IS NOT NULL),
    CHECK (locked_at IS NULL OR gstr1_filed_at IS NOT NULL)
) STRICT;

CREATE TRIGGER filing_period_preserve_record
BEFORE DELETE ON filing_periods
BEGIN
    SELECT RAISE(ABORT, 'Filing period records must be retained');
END;

CREATE TRIGGER filing_period_preserve_identity
BEFORE UPDATE OF id, company_id, starts_on ON filing_periods
WHEN NEW.id IS NOT OLD.id OR NEW.company_id IS NOT OLD.company_id OR NEW.starts_on IS NOT OLD.starts_on
BEGIN
    SELECT RAISE(ABORT, 'Filing period identity cannot change');
END;

CREATE TRIGGER filing_period_require_lock_on_first_filing
BEFORE UPDATE OF gstr1_filed_at ON filing_periods
WHEN OLD.gstr1_filed_at IS NULL AND NEW.gstr1_filed_at IS NOT NULL AND NEW.locked_at IS NULL
BEGIN
    SELECT RAISE(ABORT, 'Marking a period filed requires locking it');
END;

CREATE TRIGGER filing_period_prevent_replacement
BEFORE INSERT ON filing_periods
WHEN EXISTS (
    SELECT 1 FROM filing_periods
    WHERE id = NEW.id OR (company_id = NEW.company_id AND starts_on = NEW.starts_on)
)
BEGIN
    SELECT RAISE(ABORT, 'Filing period already exists');
END;

CREATE TABLE audit_events (
    id TEXT PRIMARY KEY NOT NULL,
    company_id TEXT NOT NULL REFERENCES companies (id),
    actor_user_id TEXT NOT NULL,
    action TEXT NOT NULL CHECK (
        action IN ('create', 'update', 'cancel', 'delete', 'export', 'file', 'lock', 'unlock')
    ),
    entity_type TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    old_values_json TEXT CHECK (old_values_json IS NULL OR json_valid(old_values_json)),
    new_values_json TEXT CHECK (new_values_json IS NULL OR json_valid(new_values_json)),
    reason TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL CHECK (updated_at = created_at),
    version INTEGER NOT NULL DEFAULT 1 CHECK (version = 1),
    device_id TEXT NOT NULL,
    deleted_at TEXT CHECK (deleted_at IS NULL),
    FOREIGN KEY (company_id, actor_user_id) REFERENCES company_users (company_id, id),
    CHECK (action <> 'unlock' OR (reason IS NOT NULL AND length(trim(reason)) > 0))
) STRICT;

CREATE INDEX audit_by_company_and_time ON audit_events (company_id, created_at, id);
CREATE INDEX audit_by_entity ON audit_events (company_id, entity_type, entity_id, created_at);

CREATE TRIGGER audit_prevent_update
BEFORE UPDATE ON audit_events
BEGIN
    SELECT RAISE(ABORT, 'Audit events are append-only');
END;

CREATE TRIGGER audit_prevent_delete
BEFORE DELETE ON audit_events
BEGIN
    SELECT RAISE(ABORT, 'Audit events are append-only');
END;

-- Guard against INSERT OR REPLACE even when recursive triggers are disabled.
CREATE TRIGGER audit_prevent_replacement
BEFORE INSERT ON audit_events
WHEN EXISTS (SELECT 1 FROM audit_events WHERE id = NEW.id)
BEGIN
    SELECT RAISE(ABORT, 'Audit events are append-only');
END;

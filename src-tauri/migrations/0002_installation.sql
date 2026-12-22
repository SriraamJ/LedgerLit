CREATE TABLE installation (
    id TEXT PRIMARY KEY NOT NULL CHECK (id = device_id),
    singleton INTEGER NOT NULL DEFAULT 1 UNIQUE CHECK (singleton = 1),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
    device_id TEXT NOT NULL,
    deleted_at TEXT CHECK (deleted_at IS NULL)
) STRICT;

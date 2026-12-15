-- mail.db migration 55: folder rules that sort incoming inbox mail into
-- folders automatically on this device, in `position` order per account.

CREATE TABLE rules (
    id                INTEGER PRIMARY KEY,
    account_id        TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    name              TEXT NOT NULL,
    enabled           INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    match_mode        TEXT NOT NULL CHECK (match_mode IN ('all', 'any')),
    conditions_json   TEXT NOT NULL,
    target_mailbox_id INTEGER NOT NULL REFERENCES mailboxes (id) ON DELETE CASCADE,
    mark_read         INTEGER NOT NULL DEFAULT 0 CHECK (mark_read IN (0, 1)),
    position          INTEGER NOT NULL,
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL
) STRICT;

CREATE INDEX rules_by_account ON rules (account_id, position, id);

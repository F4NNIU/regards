-- mail.db migration 57: a hold reason for signatures (ADR-0021, amended).
--
-- An agent may suggest a signature, a change to one, its deletion, or which
-- signature addresses start with. It always waits for the person.

-- SQLite cannot change a CHECK constraint in place, so the table is rebuilt
-- as migration 33 did; nothing references it.
CREATE TABLE holds_new (
    id            INTEGER PRIMARY KEY,
    created_at    INTEGER NOT NULL,
    expires_at    INTEGER NOT NULL,
    session       TEXT NOT NULL,
    client        TEXT NOT NULL,
    account_id    TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    method        TEXT NOT NULL,
    params        TEXT NOT NULL,
    description   TEXT NOT NULL,
    reason        TEXT NOT NULL CHECK (reason IN ('sending', 'bulk', 'delete', 'voice', 'note', 'signature')),
    draft_id      INTEGER,
    draft_version INTEGER,
    status        TEXT NOT NULL DEFAULT 'pending'
                  CHECK (status IN ('pending', 'approved', 'rejected', 'failed')),
    decided_at    INTEGER,
    result        TEXT,
    error         TEXT
) STRICT;

INSERT INTO holds_new (id, created_at, expires_at, session, client, account_id, method, params, description,
                       reason, draft_id, draft_version, status, decided_at, result, error)
SELECT id, created_at, expires_at, session, client, account_id, method, params, description,
       reason, draft_id, draft_version, status, decided_at, result, error
FROM holds;

DROP TABLE holds;
ALTER TABLE holds_new RENAME TO holds;

CREATE INDEX holds_pending ON holds (expires_at) WHERE status = 'pending';

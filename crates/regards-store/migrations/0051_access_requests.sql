-- mail.db migration 51: an agent asks for access (ADR-0012 §2). Every
-- account is closed to agents until its owner opens it; an agent that finds
-- none open can ask, and the person answers in the app: they choose which
-- accounts to open, at what level, or decline. After a day it expires.
--
-- - `app`: the app the agent runs in, as it named itself (MCP), if it did.
-- - `level`: what it asks for: read, triage or send.
-- - `address`: the account it named, as it wrote it, if it named one. It may
--   be no account here: the agent is told the same either way.
-- - `reason`: why, in the agent's words, shown to the person as such.
-- - `granted`: the accounts the person opened (JSON array of ids), once granted.
-- - `id` never comes back once its request is deleted: an old id, kept by
--   the app or an agent, never names a newer request.

CREATE TABLE access_requests (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    session    TEXT NOT NULL,
    client     TEXT NOT NULL,
    app        TEXT,
    level      TEXT NOT NULL CHECK (level IN ('read', 'triage', 'send')),
    address    TEXT,
    reason     TEXT,
    status     TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'granted', 'declined')),
    decided_at INTEGER,
    granted    TEXT
) STRICT;

CREATE INDEX access_requests_pending ON access_requests (expires_at) WHERE status = 'pending';

-- A notice for it: about no account in particular, so `account_id` may now be
-- empty. SQLite cannot change a column or a CHECK constraint in place, so the
-- table is rebuilt; nothing references it.
CREATE TABLE notices_new (
    id          INTEGER PRIMARY KEY,
    account_id  TEXT REFERENCES accounts (id) ON DELETE CASCADE,
    kind        TEXT NOT NULL CHECK (kind IN ('snooze_ended', 'reminder_due', 'send_held', 'send_failed',
                                              'send_uncertain', 'agent_asks', 'agent_sending',
                                              'agent_wants_access')),
    message_id  INTEGER REFERENCES messages (id) ON DELETE SET NULL,
    outbox_id   INTEGER,
    people_json TEXT NOT NULL DEFAULT '[]',
    subject     TEXT NOT NULL DEFAULT '',
    created_at  INTEGER NOT NULL,
    shown       INTEGER NOT NULL DEFAULT 0 CHECK (shown IN (0, 1))
) STRICT;

INSERT INTO notices_new (id, account_id, kind, message_id, outbox_id, people_json, subject, created_at, shown)
SELECT id, account_id, kind, message_id, outbox_id, people_json, subject, created_at, shown FROM notices;

DROP TABLE notices;
ALTER TABLE notices_new RENAME TO notices;

CREATE INDEX notices_unshown ON notices (id) WHERE shown = 0;
CREATE INDEX notices_by_age ON notices (created_at);

-- mail.db migration 58: a sent message whose copy for the Sent folder keeps
-- failing is kept for the person, never dropped unseen (#494).
--
-- - `copy_failed`: sent, but every try to put the copy in Sent was refused;
--   the message waits in the Outbox, with why (`last_error`), until the
--   person tries again or lets it go.
-- - `copy_attempts`: the tries the server answered and refused, counted apart
--   from `attempts` (the sending tries), so a send that needed retries does not
--   leave the copy fewer.
-- - A new notice, `copy_failed`: tells the person.
--
-- SQLite cannot change a CHECK constraint in place, so both tables are
-- rebuilt. Nothing references either one, so dropping the old ones is safe
-- with foreign keys on.

CREATE TABLE outbox_new (
    id               INTEGER PRIMARY KEY,
    account_id       TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    draft_id         INTEGER REFERENCES drafts (id) ON DELETE SET NULL,
    message_id       TEXT NOT NULL,
    subject          TEXT NOT NULL,
    recipients_json  TEXT NOT NULL,
    envelope_from    TEXT NOT NULL,
    envelope_to      TEXT NOT NULL,
    mime             BLOB NOT NULL,
    mime_sha256      TEXT NOT NULL,
    state            TEXT NOT NULL CHECK (state IN ('queued', 'held', 'handed_off', 'sending', 'sent', 'copy_failed',
                                                    'failed', 'uncertain')),
    executor         TEXT NOT NULL DEFAULT 'device' CHECK (executor IN ('device', 'provider', 'self_hosted', 'send_service')),
    send_at          INTEGER,
    undo_until       INTEGER NOT NULL,
    next_attempt_at  INTEGER NOT NULL,
    attempts         INTEGER NOT NULL DEFAULT 0,
    copy_attempts    INTEGER NOT NULL DEFAULT 0,
    last_error       TEXT,
    server_reply     TEXT,
    sent_at          INTEGER,
    copied           INTEGER NOT NULL DEFAULT 0 CHECK (copied IN (0, 1)),
    answering        INTEGER REFERENCES messages (id) ON DELETE SET NULL,
    created_at       INTEGER NOT NULL,
    by_agent         INTEGER NOT NULL DEFAULT 0 CHECK (by_agent IN (0, 1))
) STRICT;

INSERT INTO outbox_new (id, account_id, draft_id, message_id, subject, recipients_json, envelope_from, envelope_to,
                        mime, mime_sha256, state, executor, send_at, undo_until, next_attempt_at, attempts,
                        last_error, server_reply, sent_at, copied, answering, created_at, by_agent)
SELECT id, account_id, draft_id, message_id, subject, recipients_json, envelope_from, envelope_to,
       mime, mime_sha256, state, executor, send_at, undo_until, next_attempt_at, attempts,
       last_error, server_reply, sent_at, copied, answering, created_at, by_agent
FROM outbox;

DROP TABLE outbox;
ALTER TABLE outbox_new RENAME TO outbox;

CREATE INDEX outbox_by_state ON outbox (state, next_attempt_at);
CREATE UNIQUE INDEX outbox_one_per_draft ON outbox (draft_id) WHERE draft_id IS NOT NULL;

CREATE TABLE notices_new (
    id          INTEGER PRIMARY KEY,
    account_id  TEXT REFERENCES accounts (id) ON DELETE CASCADE,
    kind        TEXT NOT NULL CHECK (kind IN ('snooze_ended', 'reminder_due', 'send_held', 'send_failed',
                                              'send_uncertain', 'copy_failed', 'agent_asks', 'agent_sending',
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

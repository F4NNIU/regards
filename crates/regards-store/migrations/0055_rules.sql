-- mail.db migration 55: folder rules (#359). They sort new inbox mail into a
-- folder on this device, in `position` order per account: the first that
-- matches wins.

CREATE TABLE rules (
    id                INTEGER PRIMARY KEY,
    account_id        TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    name              TEXT NOT NULL,
    enabled           INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    -- 'all' or 'any'. Not checked here, so that a later version can add one:
    -- a rule this version cannot read is left out, not an error.
    match_mode        TEXT NOT NULL,
    conditions_json   TEXT NOT NULL,
    -- NULL once the folder is gone (deleted, or renamed in webmail, which is
    -- a folder gone and a new one here): the rule waits for another.
    target_mailbox_id INTEGER REFERENCES mailboxes (id) ON DELETE SET NULL,
    mark_read         INTEGER NOT NULL DEFAULT 0 CHECK (mark_read IN (0, 1)),
    position          INTEGER NOT NULL,
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL
) STRICT;

CREATE INDEX rules_by_account ON rules (account_id, position, id);
CREATE INDEX rules_by_target ON rules (target_mailbox_id);

-- Messages (by Message-ID) a rule sorted: not sorted again, so one put back
-- in the inbox (undo, or by hand here or on another device) stays there.
CREATE TABLE rule_sorted (
    account_id  TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    message_id  TEXT NOT NULL,
    sorted_at   INTEGER NOT NULL,
    PRIMARY KEY (account_id, message_id)
) STRICT, WITHOUT ROWID;

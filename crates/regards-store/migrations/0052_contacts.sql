-- mail.db migration 52: contacts read from the person's CardDAV server
-- (ADR-0022), read-only.
--
-- `contact_sources`: a mail account's contacts server, at most one.
-- - `url`: where Regards found it (what the person typed, or discovered).
-- - `home_url`: where its address books are, once found; found again when
--   it stops answering.
-- - `username`; the password is the account's mail password, or its own
--   in the vault (`own_password`).
-- - `last_sync_at`, `last_error`: the last pass, for Settings.
-- - `needs_password`: the server refused the login; no more tries until
--   the person enters it again (some servers lock out after failures).
--
-- `address_books`: the books found there, each used or not (`enabled`).
-- - `ctag`, `sync_token`: how its changes were last told (RFC 6578, or
--   the CalendarServer ctag).
-- - `sync_refused`: it does not offer sync-collection, or refused a token
--   without saying why: list ETags instead, without asking again.
--
-- `contacts`: one card each, as the server sent it (`card`), with what
-- Regards shows of it: `phones` and `categories` are JSON arrays,
-- `photo` its picture (JPEG, PNG, GIF or WebP; never a link).
-- `contact_emails`: each card's addresses, in lower case, in its order.

CREATE TABLE contact_sources (
    account_id     TEXT PRIMARY KEY REFERENCES accounts (id) ON DELETE CASCADE,
    url            TEXT NOT NULL,
    home_url       TEXT,
    username       TEXT NOT NULL,
    own_password   INTEGER NOT NULL DEFAULT 0,
    created_at     INTEGER NOT NULL,
    last_sync_at   INTEGER,
    last_error     TEXT,
    needs_password INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE TABLE address_books (
    id           INTEGER PRIMARY KEY,
    account_id   TEXT NOT NULL REFERENCES contact_sources (account_id) ON DELETE CASCADE,
    url          TEXT NOT NULL,
    name         TEXT,
    enabled      INTEGER NOT NULL DEFAULT 1,
    ctag         TEXT,
    sync_token   TEXT,
    sync_refused INTEGER NOT NULL DEFAULT 0,
    UNIQUE (account_id, url)
) STRICT;

CREATE TABLE contacts (
    id           INTEGER PRIMARY KEY,
    book_id      INTEGER NOT NULL REFERENCES address_books (id) ON DELETE CASCADE,
    href         TEXT NOT NULL,
    etag         TEXT,
    uid          TEXT,
    kind         TEXT NOT NULL DEFAULT 'individual'
                 CHECK (kind IN ('individual', 'group', 'organization', 'location')),
    name         TEXT,
    nickname     TEXT,
    organization TEXT,
    title        TEXT,
    phones       TEXT NOT NULL DEFAULT '[]',
    categories   TEXT NOT NULL DEFAULT '[]',
    photo        BLOB,
    photo_type   TEXT,
    card         TEXT NOT NULL,
    UNIQUE (book_id, href)
) STRICT;

CREATE TABLE contact_emails (
    contact_id INTEGER NOT NULL REFERENCES contacts (id) ON DELETE CASCADE,
    position   INTEGER NOT NULL,
    address    TEXT NOT NULL,
    label      TEXT,
    PRIMARY KEY (contact_id, position)
) STRICT, WITHOUT ROWID;

CREATE INDEX contact_emails_by_address ON contact_emails (address);

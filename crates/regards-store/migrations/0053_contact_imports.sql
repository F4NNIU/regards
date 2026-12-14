-- mail.db migration 53: contacts imported from a .vcf file (ADR-0022), for
-- people whose provider has no contacts server Regards can use: exported
-- from Google Contacts, Outlook or a phone.
--
-- An address book no longer needs a contacts server. An imported one
-- (`imported_at` set) belongs to its account alone: it is never synced, and
-- it stays when the server is disconnected. Its `url` is `file:` and the
-- file's name, so importing a file of the same name again replaces its cards.
--
-- SQLite cannot change a foreign key in place, so the table is rebuilt.
-- Dropping it deletes the cards synced so far (foreign keys are on): each
-- book's ctag and token are cleared, and the next pass fetches them all again.

DELETE FROM contacts;

CREATE TABLE address_books_new (
    id           INTEGER PRIMARY KEY,
    account_id   TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    url          TEXT NOT NULL,
    name         TEXT,
    enabled      INTEGER NOT NULL DEFAULT 1,
    ctag         TEXT,
    sync_token   TEXT,
    sync_refused INTEGER NOT NULL DEFAULT 0,
    imported_at  INTEGER,
    UNIQUE (account_id, url)
) STRICT;

INSERT INTO address_books_new (id, account_id, url, name, enabled, sync_refused)
SELECT id, account_id, url, name, enabled, sync_refused FROM address_books;

DROP TABLE address_books;
ALTER TABLE address_books_new RENAME TO address_books;

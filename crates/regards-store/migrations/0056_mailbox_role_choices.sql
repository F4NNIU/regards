-- mail.db migration 56: the folder the person chose for a role (Settings ›
-- Accounts › Folders: Sent, Drafts, Trash, Archive or Junk), by its name on
-- the server. Without a row, the role goes to the folder the server marks
-- or names so. A chosen folder the server no longer lists is passed over
-- until it is back.

CREATE TABLE mailbox_role_choices (
    account_id  TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    role        TEXT NOT NULL,
    remote_name BLOB NOT NULL,
    PRIMARY KEY (account_id, role)
) STRICT;

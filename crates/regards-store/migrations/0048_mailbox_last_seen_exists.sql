-- mail.db migration 48: how many messages a folder held when it was last
-- synced (its `EXISTS`). The folders' sweep asks the server for the count
-- with STATUS, without opening the folder: one that answers with what is
-- recorded here, and with the same UIDVALIDITY, UIDNEXT and highest modseq,
-- has not changed and is not opened at all.

ALTER TABLE mailboxes ADD COLUMN last_seen_exists INTEGER;

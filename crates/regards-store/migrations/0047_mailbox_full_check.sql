-- mail.db migration 47: when a folder was last fully checked for deletions
-- (every UID listed). A folder whose UIDNEXT did not move and whose EXISTS
-- still matches what is stored here is quiet: it is not searched again until
-- a full check is due.

ALTER TABLE mailboxes ADD COLUMN last_full_check_at INTEGER;

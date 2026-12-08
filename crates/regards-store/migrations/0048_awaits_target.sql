-- mail.db migration 48: a message the server moved without saying under which
-- UID (no COPYUID) stays shown in its target until the target's sync brings
-- it, instead of being dropped at once (#353). 1 while it waits.

ALTER TABLE messages ADD COLUMN awaits_target INTEGER NOT NULL DEFAULT 0;

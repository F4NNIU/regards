-- mail.db migration 62: which messages a held change is about.
--
-- As JSON the daemon reads: each one's sender, subject and folder when the
-- agent asked, for the person to see, and its Message-ID, to check that it
-- is still that message when the change runs. NULL for other holds.
ALTER TABLE holds ADD COLUMN about TEXT;

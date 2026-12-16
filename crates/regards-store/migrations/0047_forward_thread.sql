-- mail.db migration 47: a forward stays in its original's conversation (it
-- carries the original's Message-ID in References) until its subject is changed; then it
-- starts a conversation of its own (#348). 1 while it stays.

ALTER TABLE drafts ADD COLUMN forward_thread INTEGER NOT NULL DEFAULT 0;

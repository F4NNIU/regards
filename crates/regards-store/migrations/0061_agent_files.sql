-- mail.db migration 61: files agents add to drafts (ADR-0023 §8–§10).
--
-- Where a file an agent added came from, as JSON the daemon reads; NULL for
-- a file the person added. A draft carrying one waits for the person's
-- approval to be sent, and is not copied to the server's Drafts folder.
ALTER TABLE draft_attachments ADD COLUMN agent_origin TEXT;
-- The bytes agents have uploaded to the draft, files taken off since
-- included: they have a quota.
ALTER TABLE drafts ADD COLUMN agent_upload_bytes INTEGER NOT NULL DEFAULT 0;

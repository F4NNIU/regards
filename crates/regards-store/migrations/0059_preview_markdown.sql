-- mail.db migration 59: previews read again where their text was Markdown.
--
-- Mail sent from Markdown templates writes its text version in Markdown, and
-- the preview showed the marks: `[Acme](https://…) # Confirm your address`.
-- Previews now read a plain-text part as Markdown. `preview_stale` marks the
-- rows whose stored preview carries such marks: the backfill reads their
-- details again, which clears it. Their preview and paperclip stay meanwhile.
-- Marking a preview that was not Markdown only costs reading it again.

ALTER TABLE messages ADD COLUMN preview_stale INTEGER;

UPDATE messages SET preview_stale = 1
WHERE instr(preview, '](') > 0
   OR instr(preview, '# ') > 0
   OR instr(preview, '*') > 0
   OR instr(preview, '__') > 0
   OR instr(preview, '`') > 0
   OR instr(preview, '---') > 0
   OR instr(preview, '===') > 0;

CREATE INDEX messages_preview_stale ON messages (mailbox_id) WHERE preview_stale = 1;

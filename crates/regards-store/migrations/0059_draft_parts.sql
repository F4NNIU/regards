-- mail.db migration 59: what a draft was made of, recorded when it is made
-- (ADR-0023 §5), as JSON; NULL for drafts made before.
--
-- The text of the signature and quote below its words and how many blocks
-- they took, so what an agent wrote is told from them whatever the
-- person's editor does to their markup; the signature's name; whose
-- message it quotes or forwards.
ALTER TABLE drafts ADD COLUMN parts TEXT;

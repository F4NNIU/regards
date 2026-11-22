-- mail.db migration 49: what happened to a draft's automatic copy. JSON with
-- "added" (the copy actually put in, taken back on a later move) and
-- "declined" (copies the person removed by hand, never added back silently).
-- NULL: the empty state. Keeping the added copy means a real recipient with
-- the same address is never taken back; keeping the declined ones means one
-- account's refusal does not block another account's own copy.

ALTER TABLE drafts ADD COLUMN auto_copy_json TEXT;

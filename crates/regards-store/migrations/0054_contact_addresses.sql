-- mail.db migration 54: a contact's postal addresses, as JSON like its
-- phones ([{"value": "…", "label": "home"}]). NULL for a card stored before
-- this migration: its addresses are read from its card until it syncs again.
ALTER TABLE contacts ADD COLUMN addresses TEXT;

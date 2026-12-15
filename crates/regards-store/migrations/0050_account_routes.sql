-- mail.db migration 50: declared account routes, and the identity the
-- composer offers. Mail written to an identity of another account and
-- delivered into this account's mailbox (a forwarder, say) is answered and
-- forwarded from the identity it was written to without asking, but only
-- because the person declared that pair: header evidence never switches the
-- account on its own.

CREATE TABLE account_routes (
    id                  INTEGER PRIMARY KEY,
    -- The account whose mailbox holds the mail.
    holding_account_id  TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    -- The identity, of another account, the mail was written to and goes
    -- out from.
    identity_id         INTEGER NOT NULL REFERENCES identities (id) ON DELETE CASCADE,
    created_at          INTEGER NOT NULL
) STRICT;

CREATE UNIQUE INDEX account_routes_one ON account_routes (holding_account_id, identity_id);

-- The identity the composer offers to switch to, while nobody has chosen
-- it ("offer, don't switch"): cleared when the draft changes identity.
ALTER TABLE drafts ADD COLUMN offer_identity_id INTEGER REFERENCES identities (id) ON DELETE SET NULL;

# ADR-0021: Several signatures, one default per address

- **Status:** Accepted (2026-10-22, after a reviewed prototype)
- **Date:** 2026-10-22
- **Deciders:** Project owner

## Context

Today each identity (each address an account sends as) has one plain-text signature (migration 0016):

- **Where it goes.** The daemon adds it when it creates a draft, below what is written and above a quote (`compose::signature_block`).
- **Changing address.** Sending a draft from another address swaps the old address's signature for the new one's. The daemon swaps it in plain-text drafts (`compose::swap_signature`), the composer in formatted ones (`swapSignatureHtml`).
- **Editing.** It is edited in Settings › Accounts › Addresses & signatures, next to the name and address.

People keep several signatures: a formal one, a short one for replies, one in English, one for a team address. The owner uses a mail client that offers exactly that:

- a list of signatures;
- one default per account;
- a way to switch signature from inside a message.

The owner asked for the same, and approved a prototype of it (alongside ADR-0020).

## Decision

1. **Signatures are a list of their own**, kept in a `signatures` table:
   - each has a name (for the person only) and a plain-text body, at most 5,000 characters;
   - they belong to the person, not to an account, so one signature can serve several addresses.
2. **Each identity has one default signature, or none**, kept as `identities.signature_id`.
   - It goes into new mail, replies and forwards from that address.
   - Deleting a signature leaves the addresses that used it with none.
3. **The migration keeps what people have.** Each identity's non-empty signature becomes a signature named after the address, and that identity's default. Identical texts become one signature. The old `identities.signature` column goes.
4. **Drafts work as today**, with the default in place of the old field:
   - the daemon adds the identity's default signature when it creates a draft;
   - changing address swaps the old address's default for the new one's, with the same swap rules.
5. **Switching inside a message.** The composer shows which signature the message has, and lets the person:
   - step to the previous or next one;
   - pick one from a list;
   - choose *No signature*;
   - open the signature settings.

   The swap uses the same rules as changing address: the old text is replaced where it is, or the new one goes above the quote. When a saved draft is opened again, its signature is recognised by its text.
6. **Plain text, for now.** Formatting (bold, links, a logo) needs an HTML body and HTML-aware swapping. It is left for later, and the editor's toolbar comes with it.
7. **Protocol:**
   - `signature.list`, `signature.save` and `signature.remove` are `ui` only;
   - `identity.save` takes `signature_id` in place of the signature text;
   - identity results keep a read-only `signature` field: the default's text, so the composer and the daemon swap as before.

   Agents don't manage signatures. Their drafts get the default, as the person's do. (Since 2026-12-17 they may read and suggest them: see the second amendment.)
8. **Where it shows:**
   - **Settings › Signatures** (under Composer until 2026-12-17; see the amendment below):
     - *Default signatures*, with one choice per address;
     - *All signatures*, with one row per signature, each opening its editor (name, text, *Delete*, *Save*);
     - *New signature* at the top right.
   - **Settings › Accounts › Addresses** keeps the name and address, without the signature text.

## Amendment (2026-12-17)

Signatures were hard to find two clicks deep under Composer. They now have their own row in Settings, and Ctrl+K finds them by name. The page lists each account with its addresses and the signature each adds, then every signature, as Spark lays out its settings lists. The editor ticks the addresses a signature is the default for, and takes pasted HTML. The composer's signature menu ends with *New signature…* and *Edit signatures…*, and a small bar on the signature in the message switches it (§5). Formatted signatures came with PR #252, in place of §6.

## Amendment: agents suggest signatures (2026-12-17)

Agents may now help with signatures, as they do with a voice ([ADR-0020](0020-voice-and-notes.md)). This replaces the last line of §7.

- **Reading** (`signature.list`, *Read*): an agent sees the addresses of the accounts open to it, each with the signature it starts with, and only the signatures those addresses use. Any other signature is not there for it.
- **Suggesting** (`signature.suggest`, *Triage*): a new signature, a change, a deletion, or which signature addresses start with (none for no signature). From an agent it **always waits** for the person, as a `signature` hold (migration `0057_signature_holds.sql`). Its HTML is sanitised and its addresses checked before it waits, so the person sees what would be kept. Every account it touches must allow triage.
- **The person decides:** the suggestion shows beside the signature it replaces, as it will look in a message. They may change its name, text and addresses before approving (`hold.approve` takes the edited `signature`). Nothing changes before they approve.
- `signature.save` and `signature.remove` stay `ui` only.
- **Tools:** `signatures` and `suggest_signature` in the CLI and MCP server. The skill tells agents that drafts get the signature by themselves.

## Amendment: laid-out signatures (2026-12-17)

The owner wants signatures that look professional, as signature makers lay them out: a round logo beside the text, a coloured line between, links in a brand colour without underline. Written HTML (`sanitize_outgoing`, `sanitize_signature`) now keeps, each checked strictly:
- **Tables:** a width, collapsed borders.
- **Cells:** a width, alignment, padding up to 48 px, a solid line along a side, a background.
- **Pictures:** rounded corners.
- **Links:** a colour, and no underline.
- **Text:** sizes from 10 to 32 px, letter spacing, capitals.

The app's CSP allows no inline styles, so the editor marks them with `data-` attributes, like colours (`mailLayout.ts`). It shows them through rules it adds to a style sheet of its own, for the values in use. A table that came without lines (`border` absent or `0`) is laid out: it goes out without lines, and while writing only a faint outline shows where it ends. A table made in the composer keeps its lines. Paragraphs in cells go out without margins, as the composer shows them.

## Amendment: formatted signatures go into drafts whole (2026-12-20)

Until now the daemon put a signature's text into every new draft, and the composer swapped in the formatted one, with its pictures, only in a draft it had just started. An agent's drafts, and any draft opened later from Drafts, kept the text alone, while the composer ticked the signature as if it were there. Sent as it was, such a draft went out without the logo.

- **The daemon** gives a new draft (`draft.create`, `draft.reply`, `draft.forward`) its address's formatted signature in its formatted version, above any quote or forwarded message, with the signature's text in the plain one. The signature's pictures become the draft's own images (`cid:`, attached inline), as a pasted image would.
- **A plain edit** (`draft.update` without `html`, as an agent's `edit` gives the whole text) that keeps a formatted signature's text in lines of its own keeps the signature formatted: the formatted version is made from the text around it, its pictures the same ones. Only the signatures the draft's account's addresses use are looked for, those an agent able to edit it can read.
- **The composer** shows the formatted signature in place of its text alone in any draft it opens (one made before this), and swaps a signature in whichever form the text holds, so a second copy never goes below the first.

## Alternatives considered

- **Keep one signature per address.** Nothing to build, but no formal and short versions, and a signature written again for each alias. Rejected.
- **Signatures kept per account.** Each account's list would stay separate, but the same signature would have to be written again for each account. Rejected: one list, with defaults per address.
- **Separate defaults for new mail and for replies.** It was in the first prototype. One default plus switching in the message proved simpler. Rejected for now.
- **Formatted signatures now.** Wanted eventually, but they change how signatures are swapped in drafts. Left for a later step (§6).

## Consequences

- **Store:** a `signatures` table, `identities.signature_id`, and the migration of existing signatures.
- **Daemon:**
  - the signature methods;
  - `identity.save` and identity results change;
  - draft creation and `draft.set_from` read the default.
- **App:**
  - the Signatures page;
  - the address editor loses its signature box;
  - the composer gets the signature switcher.
- **Preview mock:** the mock follows the new methods.
- **Small PRs, in order:** store and daemon; TS API and composer; settings screens.

## References

- [ADR-0020](0020-voice-and-notes.md) (voice and notes, the same prototype)
- Migration `0016_identities.sql`; `compose::signature_block` and `compose::swap_signature`

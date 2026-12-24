# ADR-0023: Agents write Markdown and add files by their bytes

- **Status:** Accepted (2026-12-23: the project owner agreed with all seven recommendations)
- **Date:** 2026-12-22
- **Deciders:** Project owner

## Context

Issue #505: an agent asked to put a table in a reply wrote a Markdown table, and the recipient got pipes and dashes. The agent tools take plain text only.

- **Writing.** `write --body` is plain text, which the daemon turns into paragraphs (`compose::text_to_html`). Nothing an agent writes can be bold, a list, a link or a table.
- **Editing.** `edit` sends the whole text and replaces the whole draft with it. A draft's formatted quote and formatted signature survive only when the text still holds the signature's lines (ADR-0021, amendment of 2026-12-20).
- **Replying.** `reply` makes a draft with the quote only. The words need a second call, `edit`.
- **Files.** Agents attach nothing. `draft.attach_file` takes a path and is `ui` only: "an agent must never make the daemon read and send local files" (`protocol.rs`).
- **Two gaps found on the way.** The plain-text part of formatted mail lost tables, bullets and link addresses (fixed in #508). Any process on the socket could send `html` in `draft.update`, and an agent's signature suggestion was sanitised before its size was checked (fixed in #509).

Other mail tools: Spark's CLI takes Markdown in `--body` and files by path or from standard input. Mailspring's MCP server takes HTML and files as a path plus SHA-256. Gmail's connector takes plain text and HTML, and files as base64 or a path plus hash. MCP has no file input type yet (SEP-2356 is a draft), and since the 2026-07-28 revision its `roots` are "informational guidance rather than an access-control mechanism".

The full analysis, an independent second design and an adversarial review are in the proposal *Agents that write formatted mail and attach files* (22 December 2026).

## Decision

1. **Markdown has its own field.** The CLI takes `--markdown <text>`, `--markdown-file <path>` (read by the CLI process) or `--markdown -` (standard input). MCP tools and IPC methods take `markdown`. `--body` and `body` stay plain text, as installed skills and scripts pass them today. A call gives one or the other.
2. **A small Markdown, GitHub-comment style.**
   - Paragraphs, and a new line is a line break: sign-offs and addresses keep their lines.
   - `#` headings (h4 to h6 become h3, as the composer has three levels), bold, italic, strikethrough, links, bullet and numbered lists (a list keeps its first number), quotes, tables, inline code and fenced code blocks.
   - Kept as typed: raw HTML (escaped), headings underlined with `===` or `---`, indented code.
   - `![alt](name)` shows a picture only when it names a file attached to the draft. A picture from the web is refused, never fetched.
3. **Rendered by the daemon.** `regards-core` turns Markdown into the composer's own HTML with `pulldown-cmark` and a writer of its own: data tables as `<table border="1" cellpadding="6" cellspacing="0">`, list and cell paragraphs without margins. Then `sanitize_outgoing` runs, as for anything written. Agents never send HTML (#509).
4. **Hidden characters go, after rendering.** Every character Unicode tells programs to show as nothing (Default_Ignorable_Code_Point) is removed from the text, link words, the subject, file names and recipients' names (those an agent writes, and those its reply or forward takes from the mail's headers): tag characters (U+E0000–E0FFF), bidi controls (U+202A–202E, U+2066–2069), zero-width characters (U+200B, U+2060, U+FEFF), Hangul fillers, the combining grapheme joiner and the rest. What real text uses stays, one at a time: a variation selector after a character (an emoji's look, an ideograph's variant), a joiner in emoji (U+200C, U+200D), a direction mark, a soft hyphen.
   - **Nor tall stretches that show nothing.** One taller than three empty lines is refused, whatever makes it: `\` line ends, `&nbsp;`, wide spaces, braille blanks, a mark alone on each line, empty quote lines, a run of blanks long enough to wrap (40 to a line). The words below would be out of sight of the person approving. Text written back whole (`edit`) or revised keeps the stretches it had (a forwarded message's, the person's own spacing) and adds none.
   - The assistant's replies, written by a model that read the mail, are filtered the same way. A tall stretch in one is shortened, not refused, since the model can't be asked again.
   - **Nor names that show nothing.** A recipient's name that is empty, or that shows nothing once filtered, is dropped, so the address shows instead. The app shows the address in place of any blank name, in mail already stored too.
5. **The agent writes only its words.** The daemon builds the draft from parts: the agent's words, the address's signature (ADR-0021), and the quote or forwarded message. `draft.create`, `draft.reply` and `draft.forward` take `markdown`. Each draft records at creation where its parts came from: the agent's Markdown, the signature's id, the quoted message. When the person has edited the draft since, a block matcher finds the signature and the quote instead: the last signature above the quote, found by structure, not by an English "wrote:" line.
6. **`edit` keeps its meaning; `revise` is new.**
   - `edit` (`draft.update`) still replaces the whole text, as installed skills expect.
   - `revise` (`draft.revise`) changes only the fields it is given. Its `markdown` replaces the agent's words and leaves the signature and the quote as they are. Blocks it does not change keep their HTML exactly, pasted pictures included.
   - It refuses a text that holds the signature or a quote header, and a draft changed since the agent read it (`if_unchanged_since`).
7. **Reading back.** An agent reading a draft gets its own part as Markdown, and `kept`: the signature's name and whose message is quoted. Never the raw HTML.
8. **Files by their bytes.**
   - The daemon still never opens a path an agent names. The rule in `protocol.rs` stays word for word.
   - `--attach <path>`: the `regards` process the agent started reads the file and sends its bytes. `--attach-stream <name>`: bytes piped in on standard input. Both upload in parts of at most 8 MiB, each with its SHA-256, under the 16 MiB frame limit. The composer's 25 MB limit applies.
   - `--attach-from <message> <file>` (`draft.copy_file`): the daemon copies a file it already stores, as `forward` does.
   - `draft.detach` removes a file an agent added. All of these need *Triage*.
   - MCP takes `from_message` only, until MCP has a file input.
9. **Every file an agent adds holds the send**, whatever its origin.
   - The flag is kept on the stored file and follows it through *Send again*, forward and copy.
   - The undo-window mode of ADR-0012 §3 does not apply to a message carrying one: it always waits for approval.
   - Its draft is not uploaded to the server's Drafts folder before the person approves (`draft_sync` skips it).
10. **File names and types.** A name loses hidden characters (§4) and path separators. Its type comes from its first bytes where they say it (PNG, JPEG, GIF, WebP, PDF, ZIP), else from its name. Uploads per draft have a byte quota. The audit log keeps each file's name, size, SHA-256 and origin.
11. **The send card shows what will be sent**: the message as the recipient's mail program will show it, each link's site (bare addresses too), each picture's description, and each file's name, size, type and origin.

## The owner's decisions

The proposal's table listed seven, each with a recommendation. On 2026-12-23 the project owner agreed with all seven:
- Markdown in its own field, `--body` plain;
- a new line is a line break;
- agents may attach files from disk;
- every file an agent adds holds the send, even in undo-window mode;
- no raw HTML from agents;
- `pulldown-cmark` 0.13.6;
- the plain-text fix shipped first (#508).

## Alternatives considered

- **HTML from agents.** Models write email HTML badly, and formatting can hide words from the person who approves (white or tiny text, a link whose words name another site). Rejected (#509).
- **Markdown in `--body` by default.** Models write Markdown unasked, and Spark does this. But installed skills and scripts pass plain text there, where a line starting `1.` or `#` would change. Rejected for an opt-in field.
- **The daemon opens the path an agent names.** It would let an agent reach files outside its own sandbox, and break the rule in `protocol.rs`. Rejected.
- **A path plus SHA-256 over MCP.** The daemon cannot check what the hash proves about who read the file. Left out of version 1.
- **Base64 typed by the model.** Slow, costly and error-prone for any real file. Rejected.
- **`comrak`.** It went from 1.0 to 1.4 between 17 November and 9 December 2026, each release waiting two weeks under the dependency-age rule. `pulldown-cmark` is stable and MIT, and arrives with #507.
- **Strict CommonMark line joining.** It would join a sign-off's lines into one. Rejected.

## Consequences

- **Small PRs, in order:**
  1. #509, agents send no HTML;
  2. #508, the plain-text part;
  3. this ADR;
  4. Markdown in and out (`regards-core`);
  5. the daemon (`markdown`, `draft.revise`, the parts a draft is made of);
  6. CLI, MCP, skill and website;
  7. files in the daemon;
  8. files in the CLI and MCP;
  9. the send card.
- **The composer** gains code blocks and numbered lists that start past 1, so it can hold what Markdown gives (the peer session that owns the React screens).
- **Red-team tests:**
  - prompt-injected mail asking for a file, a hidden link or hidden text;
  - each refused or shown on the send card;
  - no agent file leaving before approval, in either send mode.
  - Built on 2026-12-24 (`crates/regards-daemon/tests/red_team.rs`, `SendCard.test.ts`). They found what §4 now covers (more characters that show nothing, tall stretches that show nothing, the assistant's replies, recipients' names, a blank name that hid its address), and picture descriptions cut short on the send card.
- **Once accepted,** ADR-0012 §3 gains a line pointing here, and the website's agent section (English and French) says agents write formatted mail and attach files.
- The agent API stays additive within its major version: `body` and `edit` keep their meaning.

## References

- Issue #505; PRs #507, #508, #509
- [ADR-0012](0012-agent-gateway.md) (agent gateway), [ADR-0021](0021-signatures.md) (signatures)
- [CommonMark](https://spec.commonmark.org/), [GitHub Flavored Markdown](https://github.github.com/gfm/), [pulldown-cmark](https://crates.io/crates/pulldown-cmark)
- [MCP specification](https://modelcontextprotocol.io/specification) (revision 2026-07-28)

# Regards, inside: a course for contributors

A technical course in slides for people who will change Regards' code: where
everything lives, how the daemon, its protocol, storage, sync, sending, the
MCP server and the desktop app work in code, and how a change gets in. It has
64 slides in eight parts and ends by following one message through every
function it passes.

It assumes you know Rust (with Tokio), TypeScript and React, and git. It does
not teach email from the start: the slides name the IMAP and SMTP commands
they rely on, and the decisions in [`docs/adr/`](../adr/README.md) say why
Regards uses them as it does.

It describes the code at the commit named on the cover. `sources.md` names the
files behind each slide.

## Files

| Path | What it holds |
| --- | --- |
| `deck.json` | The order of the slides, the parts (`sections`) and the fonts |
| `deck.css` | The styles: the Regards look, cards, notes, diagrams, tables, code without ligatures, the `.files` line |
| `slides/<id>.html` | One slide: a `<section>`, with the speaker's notes in an `<aside>` at the end |
| `sources.md` | The files each slide was checked against |
| `tools/check.mjs` | Lays every slide out in Chrome, reports layout problems, prints the PDF |
| `tools/facts.mjs` | Recounts the numbers the slides state, and lists slides whose sources changed |
| `tools/capture.mjs` | Takes screenshots of the app's preview, for a slide that needs one |

## Parts

| Part | What it covers |
| --- | --- |
| 1 Find your way | The repository, the crates and their rules, the tools, a daemon of your own |
| 2 The daemon | Start-up, the shared state, the long-running tasks, SQLite, errors |
| 3 The protocol | The pipe, JSON-RPC, the method catalogue, adding a method, the change feed, callers |
| 4 Storage | The store crate, the schema, migrations, blobs, search, the vault |
| 5 Sync | The IMAP crate, the per-folder plan, fetching, push, errors, tests |
| 6 Actions and sending | One action's transaction, the op queue, undo, the outbox, SMTP, MIME, the scheduler |
| 7 Agents and the app | The MCP server, access checks, adding a tool, Tauri, React, translations, the preview |
| 8 Ship and contribute | Tests, CI, dependencies, releases, ADRs, the rules for a PR, a first PR |

## Rules for slides

- **One running example.** Alice (`alice@alice.example`, servers
  `imap.alice.example` and `smtp.alice.example`) writes "Lunch on Friday?" to
  Bob (`bob@bob.example`). Names and addresses stay made up; only `.example`
  domains.
- **Titles say the point.** A title is the sentence to remember ("A guarded
  claim sends each message at most once"), not a topic ("Outbox").
- **The why is on the slide.** A choice comes with its reason, in a "Why …"
  note, citing its ADR where there is one.
- **Real names.** Types, functions, constants, tables, methods, commands and
  paths are written as they are in the code, and a number comes with the
  constant that holds it.
- **Real code.** Excerpts are copied from the repository, trimmed with `…`,
  about twelve lines at most.
- **Files to open.** Every content slide ends with a `<p class="files">` line:
  the one to three files a reader should open next.
- **How-to slides follow a real commit** that did the same thing.
- **Colours mean one thing each:** green for Regards' own code, blue for what
  you see, orange for servers and the network, violet for storage, grey for
  everything else.
- **Sizes.** Reading text is at least 26px; diagram labels, code and table
  heads at least 24px. The canvas is 1920 by 1080; content stays between
  x 128–1792 and y 104–928.
- **Facts only from the code on `main`.** Plans in an ADR that were not built
  are said to be plans, or left out.
- **Clean room.** No code, wording or picture from another mail app, and
  nothing from `docs/research/` (ADR-0001).

## Checking the slides

```
node docs/course/tools/check.mjs                       every slide
node docs/course/tools/check.mjs cover ipc-wire        only these
node docs/course/tools/check.mjs --shot out.png cover,ipc-wire
node docs/course/tools/check.mjs --pdf ../regards-inside.pdf
node docs/course/tools/facts.mjs
```

`check.mjs` needs Chrome; set `CHROME` to its path if it is not found. It
reports text past the bottom or right edge, text out of its box, text on
text, a line through text, text below the sizes above and titles on two
lines, and exits with 1 if it finds one. `--shot` draws the named slides at
half size, two per row: look at them before publishing. `--pdf` prints the
whole course, one slide a page, without the speaker's notes.

`facts.mjs` recounts the version, the crates, the daemon's methods, the
agent tools, the tables and the migrations, and says which slides now state a
wrong number. Then it lists the slides whose files in `sources.md` changed
since the commit on the cover. Read those slides again and fix them, then put
the new commit and date on the cover. A new slide gets a row in `sources.md`.

## Publishing

The slides are written for a slide viewer that shows `deck.json`,
`deck.css` and `slides/` as they are here. It serves pictures as
`/_blob/<id>`; a course with pictures keeps them in `images/`, with
`images/images.json` mapping each id to its file so that `check.mjs` finds
them.

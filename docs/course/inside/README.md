# Regards, inside: the course for contributors

A technical course in slides for people who will change Regards' code: where
everything lives, how the daemon, its protocol, storage, sync, sending, the
MCP server and the desktop app work in code, and how a change gets in. It has
64 slides in eight parts and ends by following one message through every
function it passes.

It assumes you know Rust (with Tokio), TypeScript and React, and git. It does
not teach email, IMAP or why Regards has a daemon: the first course,
[Regards, from zero](../README.md), does.

It describes the code at the commit named on the cover. `sources.md` names the
files behind each slide.

## Files

| Path | What it holds |
| --- | --- |
| `deck.json` | The order of the slides, the parts (`sections`) and the fonts |
| `deck.css` | The styles: those of the first course, plus the `.files` line, an eight-part route and code without ligatures |
| `slides/<id>.html` | One slide: a `<section>`, with the speaker's notes in an `<aside>` at the end |
| `sources.md` | The files each slide was checked against |

The tools are shared with the first course, in [`../tools/`](../tools/).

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

The rules of the first course apply (titles that state the point, the why on
the slide, the colours, the sizes, facts only from `main`, the clean room).
This course adds:

- **Real names.** Types, functions, constants, tables, methods, commands and
  paths are written as they are in the code, and a number comes with the
  constant that holds it.
- **Real code.** Excerpts are copied from the repository, trimmed with `…`,
  about twelve lines at most.
- **Files to open.** Every content slide ends with a `<p class="files">` line:
  the one to three files a reader should open next.
- **How-to slides follow a real commit** that did the same thing.

## Checking the slides

```
node docs/course/tools/check.mjs --deck inside                 every slide
node docs/course/tools/check.mjs --deck inside cover ipc-wire  only these
node docs/course/tools/check.mjs --deck inside --shot out.png cover,ipc-wire
node docs/course/tools/check.mjs --deck inside --pdf ../regards-inside.pdf
node docs/course/tools/facts.mjs --deck inside
```

`check.mjs` reports layout problems as for the first course; `--pdf` prints
the whole course, one slide a page. `facts.mjs` recounts the numbers the
slides state and lists the slides whose source files changed since the
cover's commit. When those slides are right again, put the new commit and
date on the cover.

# Regards, from zero: the course

A course in slides on how Regards is built, for readers who start from zero:
what a daemon is, how email and IMAP work, then each part of Regards and why it
is made that way. It has 103 slides in ten parts, taught in six sessions, and
follows one email from start to finish.

A second course, [Regards, inside](inside/README.md), is for contributors: the
same parts of Regards, in code.

It describes the code at the commit named on the cover. Every fact on a slide
comes from the code, the decisions in `docs/adr/` or a figure the website
publishes. `sources.md` names the files behind each slide.

## Files

| Path | What it holds |
| --- | --- |
| `deck.json` | The order of the slides, the parts (`sections`) and the fonts |
| `deck.css` | The deck's styles: cards, notes, diagrams, tables, code |
| `slides/<id>.html` | One slide: a `<section>`, with the speaker's notes in an `<aside>` at the end |
| `images/` | Screenshots of the app; `images.json` maps each picture's id to its file |
| `sources.md` | The files each slide was checked against |
| `tools/check.mjs` | Lays every slide out in Chrome and reports layout problems |
| `tools/facts.mjs` | Recounts the numbers the slides state, and lists slides whose sources changed |
| `tools/capture.mjs` | Takes the screenshots from the app's preview |

## Parts and sessions

| Session | Parts | Time |
| --- | --- | --- |
| 1 | 0 Basics | 75 min |
| 2 | 1 Email, 2 IMAP | 90 min |
| 3 | 3 Architecture | 90 min |
| 4 | 4 Storage, 5 Sync | 80 min |
| 5 | 6 Sending, 7 Reading | 85 min |
| 6 | 8 Agents, 9 Quality | 90 min |

Each part opens with a slide naming three things the reader can do after it,
and ends with a recap, "What to keep from Part N". Six quizzes ("Six questions
on …") come after Parts 0, 2, 3, 5, 8 and 9. Each answer appears on a click.
Part 9 ends with the glossary, the exercises and the closing slide.

## Rules for slides

- **One running example.** Alice (`alice@alice.example`, servers
  `imap.alice.example` and `smtp.alice.example`) writes "Lunch on Friday?" to
  Bob (`bob@bob.example`), who answers "Re: Lunch on Friday?". Each recap
  ends with where her message is so far. Names and addresses stay made up; only
  `.example` domains.
- **Titles say the point.** A title is the sentence to remember ("Only your
  user can open the daemon's pipe"), not a topic ("IPC").
- **The why is on the slide.** A choice comes with its reason, in a "Why …"
  note, not only in the speaker's notes.
- **Colours mean one thing each:**
  - green: Regards' own code
  - blue: what you see
  - orange: servers and the network
  - violet: storage
  - grey: everything else
- **Sizes.** Reading text is at least 26px. Diagram labels, code and table
  heads are at least 24px. The canvas is 1920 by 1080; content stays between
  x 128–1792 and y 104–928.
- **Facts only from the code on `main`.** Plans in an ADR that were not built
  are said to be plans, or left out. Measured figures name the version and the
  date of the run. Other mail apps are named only where the website's
  published benchmark names them.
- **Clean room.** No code, wording or picture from another mail app, and
  nothing from `docs/research/` (ADR-0001).

## Checking the slides

```
node docs/course/tools/check.mjs                 every slide
node docs/course/tools/check.mjs cover ipc       only these
node docs/course/tools/check.mjs --shot out.png cover,ipc,schema
node docs/course/tools/check.mjs --pdf ../regards-from-zero.pdf
```

`check.mjs` needs Chrome; set `CHROME` to its path if it is not found. It
reports:

- text past the bottom or right edge
- text out of its box, text on text, or a line through text
- text below the sizes above
- titles on two lines

It exits with 1 if any of these is found. "Empty below" is a warning only: a
slide that stops high. `--shot` draws the named slides at half size, two per
row: look at them before publishing. `--pdf` prints the whole course to one
PDF, one slide a page, without the speaker’s notes.

Every tool takes `--deck inside` first to work on the second course.

## Keeping the course in step with the code

```
node docs/course/tools/facts.mjs
```

It recounts the version, the crates, the daemon's methods, the agent tools,
the tables and the migrations, and says which slides now state a wrong number.
Then it lists the slides whose files in `sources.md` have changed since the
commit on the cover. Read those slides again and fix them. Then put the new
commit and date on the cover.

A new slide gets a row in `sources.md`. A new feature that changes how a part
works gets a slide in that part, and its recap and quiz are checked again.

## Pictures

The screenshots come from the app's preview: made-up mail, no daemon.

```
cd apps/desktop && npm run dev
node docs/course/tools/capture.mjs OUT thread undo:light:240,600,470,300
```

The header of `capture.mjs` lists the tour stop and crop of each picture.
`capture.mjs` saves `<stop>.png`; the course keeps it as `images/app-<stop>.png`.

## Publishing

The slides are written for a slide viewer that shows `deck.json`,
`deck.css` and `slides/`, as they are here. That viewer serves pictures as
`/_blob/<id>`, so a slide names a picture by its id. `images/images.json`
maps each id to its file here, which is how `check.mjs` finds it. A new
picture is uploaded to the viewer first, and its id added to `images.json`.

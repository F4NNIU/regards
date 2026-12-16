#!/usr/bin/env node
// Keeps the course in step with the code.
//
//   node docs/course/tools/facts.mjs                the course in docs/course
//   node docs/course/tools/facts.mjs --deck NAME     a course kept in docs/course/NAME
//
// 1. Recounts the numbers the slides state (crates, the daemon's methods, the
//    agents' tools, mail.db's tables, migrations, the version) and says where a
//    slide no longer matches the code.
// 2. Reads the commit the course was checked at (on the cover) and lists, from
//    sources.md, the slides whose source files have changed since: those are
//    the slides to read again.
// Exits 1 if a number is stale. Needs Node 18 or later and git.
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const tools = dirname(fileURLToPath(import.meta.url));
const repo = resolve(tools, "..", "..", "..");
const args = process.argv.slice(2);
const deck = args[0] === "--deck" ? args[1] : "";
const course = resolve(tools, "..", deck);
// The slides that state each number: the course in docs/course states them
// here; a course in a folder of its own may name them in its facts.json.
const ownFacts = join(course, "facts.json");
const stating = existsSync(ownFacts)
  ? JSON.parse(readFileSync(ownFacts, "utf8"))
  : deck
    ? null
    : { version: ["cover"], crates: ["repo-map"], methods: ["method-map"], tools: ["mcp-code"], tables: ["schema-groups"], migrations: ["migrations-code"] };
if (!stating || !existsSync(join(course, "slides"))) {
  console.error(`No course in ${course}, or no facts.json naming the slides that state each number.`);
  process.exit(2);
}
const read = (...p) => readFileSync(join(repo, ...p), "utf8");
const slide = (id) => readFileSync(join(course, "slides", id + ".html"), "utf8");

// What the code says today.
const migrations = readdirSync(join(repo, "crates/regards-store/migrations")).filter((f) => f.endsWith(".sql")).sort();
function tables() {
  // Replays every migration's CREATE, DROP and RENAME, in order.
  const set = new Set();
  for (const f of migrations) {
    const sql = read("crates/regards-store/migrations", f).replace(/--[^\n]*/g, "").toLowerCase();
    const re = /create\s+(?:virtual\s+)?table\s+(?:if\s+not\s+exists\s+)?([a-z_0-9]+)|drop\s+table\s+(?:if\s+exists\s+)?([a-z_0-9]+)|alter\s+table\s+([a-z_0-9]+)\s+rename\s+to\s+([a-z_0-9]+)/g;
    for (const m of sql.matchAll(re)) {
      if (m[1]) set.add(m[1]);
      else if (m[2]) set.delete(m[2]);
      else {
        set.delete(m[3]);
        set.add(m[4]);
      }
    }
  }
  return set.size;
}
function methods() {
  const text = read("crates/regards-ipc/src/protocol.rs");
  const body = text.slice(text.indexOf("pub mod methods {"));
  const end = body.search(/\n\}/);
  return [...body.slice(0, end).matchAll(/pub const [A-Z0-9_]+: &str = "/g)].length;
}
const facts = [
  { what: "Regards' version", value: /^\[workspace\.package\]\s+version = "([^"]+)"/m.exec(read("Cargo.toml"))[1], noun: /Regards (\d+\.\d+\.\d+)/g, slides: stating.version },
  { what: "crates in the workspace", value: readdirSync(join(repo, "crates")).filter((d) => existsSync(join(repo, "crates", d, "Cargo.toml"))).length, noun: /\b(\w+)(?: Rust)? crates\b/g, slides: stating.crates },
  { what: "daemon methods", value: methods(), noun: /\b(\w+) methods\b/g, slides: stating.methods },
  { what: "agent tools", value: [...read("crates/regards-cli/src/tools.rs").matchAll(/^ {4}Tool \{/gm)].length, noun: /\b(\w+) tools\b/g, slides: stating.tools },
  { what: "tables in mail.db", value: tables(), noun: /\b(\w+) tables\b/g, slides: stating.tables },
  { what: "migrations", value: migrations.length, noun: /\b(\w+) migrations\b/g, slides: stating.migrations },
];

const words = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen", "twenty"];
const asValue = (s) => (/^\d+$/.test(s) ? Number(s) : words.includes(s.toLowerCase()) ? words.indexOf(s.toLowerCase()) : /^\d+\.\d+\.\d+$/.test(s) ? s : null);
let stale = 0;
console.log("Numbers on the slides");
for (const f of facts) {
  for (const id of f.slides) {
    const said = [...slide(id).matchAll(f.noun)].map((m) => asValue(m[1])).filter((v) => v !== null);
    if (!said.length) console.log(`  ?  ${id}: no longer states the ${f.what} (code: ${f.value}); check the slide by hand`);
    else if (said.every((v) => v === f.value)) console.log(`  ok ${id}: ${f.value} ${f.what}`);
    else {
      stale++;
      console.log(`  !! ${id}: says ${[...new Set(said)].join(", ")} ${f.what}; the code has ${f.value}`);
    }
  }
}

// Slides whose sources changed since the commit the course was checked at.
const commit = (/commit ([0-9a-f]{7,40})/.exec(slide("cover")) || [])[1];
const sources = new Map();
for (const line of readFileSync(join(course, "sources.md"), "utf8").split("\n")) {
  const m = /^\| `([a-z0-9-]+)` \| (.+) \|$/.exec(line.trim());
  if (m) sources.set(m[1], [...m[2].matchAll(/`([^`]+)`/g)].map((x) => x[1]));
}
console.log(`\nSince commit ${commit}, the course was checked at`);
let changed = [];
try {
  changed = execFileSync("git", ["diff", "--name-only", `${commit}`, "HEAD"], { cwd: repo }).toString().split("\n").filter(Boolean);
} catch {
  console.log("  (git could not compare: is that commit in this clone?)");
}
const toRead = [...sources].filter(([, files]) => files.some((f) => changed.some((c) => c === f || c.startsWith(f.replace(/\/?$/, "/")))));
if (!toRead.length) console.log("  no source file of any slide has changed");
for (const [id, files] of toRead) console.log(`  read ${id} again: ${files.filter((f) => changed.some((c) => c === f || c.startsWith(f.replace(/\/?$/, "/")))).join(", ")}`);
if (toRead.length) console.log("Once they are right, put the new commit and date on the cover.");
process.exitCode = stale ? 1 : 0;

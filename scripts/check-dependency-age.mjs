// Every version a change brings in must have been published at least two weeks
// earlier (CONTRIBUTING.md, "Advisories"):
//
//   node scripts/check-dependency-age.mjs          compared with main
//   node scripts/check-dependency-age.mjs <ref>    compared with that commit
//
// It reads what the files here hold against the same files at <ref>:
// - Cargo.lock, crates from crates.io (the date crates.io gives);
// - apps/desktop/package-lock.json, packages from npm (the registry's date);
// - the actions in .github/workflows (the date of the commit they are pinned to).
// A version already there at <ref> is not looked at again: the rule is about
// what comes in, on the day it comes in.
//
// The minimum age and the exceptions the maintainer approved, each with its
// reason, are in .github/dependency-age.json.
//
// Dependabot's cooldown is not enough on its own: for the crates it waits for
// the version it names, then lets Cargo resolve the lock file, which can take
// a release of the day.

import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const policy = JSON.parse(readFileSync(join(root, ".github", "dependency-age.json"), "utf8"));
const days = policy.days;
const now = Date.now();
const limit = now - days * 86_400_000;

const git = (...args) => {
  try {
    return execFileSync("git", ["-C", root, ...args], { encoding: "utf8", maxBuffer: 256 << 20, stdio: ["ignore", "pipe", "ignore"] }).trim();
  } catch {
    return null;
  }
};

const base = process.argv[2] ?? git("merge-base", "HEAD", "origin/main") ?? git("merge-base", "HEAD", "main");
if (!base) {
  console.error("No commit to compare with: give one, as in `node scripts/check-dependency-age.mjs origin/main`.");
  process.exit(2);
}

/** A file as it is here, or as it was at `base`; null when it is not there. */
const here = (path) => (existsSync(join(root, path)) ? readFileSync(join(root, path), "utf8") : null);
const before = (path) => git("show", `${base}:${path}`);

// --- What each file brings in -------------------------------------------------

/** Registry crates in a Cargo.lock, as "name@version". */
function crates(text) {
  const found = new Set();
  for (const block of (text ?? "").split("[[package]]").slice(1)) {
    const name = /^name = "([^"]+)"/m.exec(block)?.[1];
    const version = /^version = "([^"]+)"/m.exec(block)?.[1];
    // No source: a crate of this workspace. A git source has no publish date.
    if (name && version && /^source = "registry\+/m.test(block)) found.add(`${name}@${version}`);
  }
  return found;
}

/** Packages in a package-lock.json, as "name@version". */
function packages(text) {
  const found = new Set();
  if (!text) return found;
  for (const [path, entry] of Object.entries(JSON.parse(text).packages ?? {})) {
    if (!path.includes("node_modules/") || entry.link || !entry.version) continue;
    const name = entry.name ?? path.slice(path.lastIndexOf("node_modules/") + "node_modules/".length);
    found.add(`${name}@${entry.version}`);
  }
  return found;
}

/** Actions the workflows use, as "owner/repo@ref" (a sub-folder of the repository dropped). */
function actions(texts) {
  const found = new Set();
  for (const text of texts) {
    for (const [, action, ref] of (text ?? "").matchAll(/^\s*-?\s*uses:\s*["']?([^@\s"'#]+)@([^\s"'#]+)/gm)) {
      if (action.startsWith("./") || action.startsWith("docker://")) continue;
      found.add(`${action.split("/").slice(0, 2).join("/")}@${ref}`);
    }
  }
  return found;
}

const workflows = ".github/workflows";
const workflowsHere = existsSync(join(root, workflows))
  ? readdirSync(join(root, workflows)).filter((file) => /\.ya?ml$/.test(file)).map((file) => here(`${workflows}/${file}`))
  : [];
const workflowsBefore = (git("ls-tree", "--name-only", `${base}:${workflows}`) ?? "")
  .split("\n")
  .filter((file) => /\.ya?ml$/.test(file))
  .map((file) => before(`${workflows}/${file}`));

const added = (after, then) => [...after].filter((one) => !then.has(one)).sort();
const split = (one) => {
  const at = one.lastIndexOf("@");
  return { name: one.slice(0, at), version: one.slice(at + 1) };
};

const incoming = [
  ...added(crates(here("Cargo.lock")), crates(before("Cargo.lock"))).map((one) => ({ kind: "crate", ...split(one) })),
  ...added(packages(here("apps/desktop/package-lock.json")), packages(before("apps/desktop/package-lock.json"))).map((one) => ({ kind: "package", ...split(one) })),
  ...added(actions(workflowsHere), actions(workflowsBefore)).map((one) => ({ kind: "action", ...split(one) })),
];

// --- When each was published --------------------------------------------------

const pause = (ms) => new Promise((done) => setTimeout(done, ms));

async function json(url, headers = {}) {
  for (let attempt = 1; ; attempt++) {
    try {
      const response = await fetch(url, { headers: { "User-Agent": "regards-ci (github.com/lucienPochon/regards)", ...headers } });
      if (!response.ok) {
        // An answer left unread keeps its connection open, and the script running.
        await response.body?.cancel();
        if (response.status === 404) return null;
        throw new Error(`HTTP ${response.status}`);
      }
      return await response.json();
    } catch (error) {
      if (attempt === 3) throw new Error(`${url}: ${error.message}`);
      await pause(2000 * attempt);
    }
  }
}

// crates.io asks for at most one request a second.
let lastCrate = 0;
async function crateDates(name) {
  await pause(Math.max(0, lastCrate + 1000 - Date.now()));
  lastCrate = Date.now();
  const answer = await json(`https://crates.io/api/v1/crates/${encodeURIComponent(name)}/versions`);
  return new Map((answer?.versions ?? []).map((one) => [one.num, { date: one.created_at, withdrawn: one.yanked }]));
}

async function packageDates(name) {
  const answer = await json(`https://registry.npmjs.org/${name.replaceAll("/", "%2F")}`);
  const withdrawn = answer?.versions ?? {};
  return new Map(
    Object.entries(answer?.time ?? {})
      .filter(([version]) => version !== "created" && version !== "modified")
      .map(([version, date]) => [version, { date, withdrawn: !(version in withdrawn) || Boolean(withdrawn[version]?.deprecated) }]),
  );
}

const token = process.env.GITHUB_TOKEN ?? process.env.GH_TOKEN ?? (() => {
  try {
    return execFileSync("gh", ["auth", "token"], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
  } catch {
    return null;
  }
})();

async function actionDate(repository, ref) {
  const answer = await json(`https://api.github.com/repos/${repository}/commits/${encodeURIComponent(ref)}`, {
    Accept: "application/vnd.github+json",
    ...(token ? { Authorization: `Bearer ${token}` } : {}),
  });
  return answer?.commit?.committer?.date ?? null;
}

/** The newest version published before the limit and not withdrawn, to say what can be taken instead. */
function newestOldEnough(dates) {
  let best = null;
  for (const [version, { date, withdrawn }] of dates) {
    if (withdrawn || /-/.test(version) || Date.parse(date) > limit) continue;
    if (!best || Date.parse(date) > Date.parse(dates.get(best).date)) best = version;
  }
  return best;
}

// --- Judge --------------------------------------------------------------------

const allowed = (one) => (policy.exceptions ?? []).find((exception) => exception.name === one.name && exception.version === one.version);
const day = (date) => new Date(date).toISOString().slice(0, 10);

console.log(`Compared with ${base.slice(0, 12)}: ${incoming.length} version${incoming.length === 1 ? "" : "s"} coming in; each must be ${days} days old.`);

const problems = [];
for (const one of incoming) {
  let date = null;
  let instead = null;
  try {
    if (one.kind === "action") {
      date = await actionDate(one.name, one.version);
    } else {
      const dates = one.kind === "crate" ? await crateDates(one.name) : await packageDates(one.name);
      date = dates.get(one.version)?.date ?? null;
      instead = newestOldEnough(dates);
    }
  } catch (error) {
    problems.push(`${one.kind} ${one.name} ${one.version}: could not be looked up (${error.message})`);
    continue;
  }
  const label = `${one.kind.padEnd(7)} ${one.name} ${one.version}`;
  if (!date) {
    problems.push(`${label}: no publish date found`);
    continue;
  }
  if (Date.parse(date) <= limit) {
    console.log(`  ok        ${label}  (${day(date)})`);
    continue;
  }
  const exception = allowed(one);
  if (exception) {
    console.log(`  approved  ${label}  (${day(date)}; ${exception.why}, approved ${exception.approved})`);
    continue;
  }
  const from = day(Date.parse(date) + days * 86_400_000);
  problems.push(`${label}: published ${day(date)}, can come in from ${from}${instead ? ` (newest old enough: ${instead})` : ""}`);
}

// The exit code is set and Node left to end by itself: on Windows,
// process.exit() while fetch is still closing down crashes Node (an assertion
// in libuv, src\win\async.c), and a check that passed is reported as failed.
if (problems.length === 0) {
  console.log(incoming.length === 0 ? "Nothing new to check." : "All of them are old enough.");
} else {
  console.log(`\n${problems.length} too new or not found:`);
  for (const problem of problems) console.log(`  TOO NEW   ${problem}`);
  console.log(
    [
      "",
      "Take an older version: for a crate, `cargo update -p <name>@<version> --precise <older>`;",
      "for a web package, `npm install <name>@<older>` in apps/desktop (or an `overrides` entry when",
      "another package brings it); for an action, an older commit. A fix the maintainer approves",
      "earlier goes in .github/dependency-age.json, with the reason.",
    ].join("\n"),
  );
  process.exitCode = 1;
}

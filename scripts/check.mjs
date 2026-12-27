// What CI will say, on this computer, before a push:
//
//   node scripts/check.mjs          the checks this branch's changes call for
//   node scripts/check.mjs --all    all of them
//   node scripts/check.mjs --list   say which would run, and run nothing
//
// It compares the branch with main and runs, with CI's own commands
// (.github/workflows), the checks of the jobs those files can change. A
// change to the documents alone runs nothing.
//
// A pass here is only worth CI's when this computer judges as CI does, so the
// script also looks at what makes the two differ: an older Rust than CI's,
// installed web packages that are not the lock file's, a Cargo target folder
// shared with another checkout, a main that has moved on.

import { spawnSync } from "node:child_process";
import { existsSync, readFileSync, utimesSync } from "node:fs";
import { dirname, isAbsolute, join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const desktop = join(root, "apps", "desktop");

const asked = process.argv.slice(2);
if (asked.some((flag) => flag !== "--all" && flag !== "--list")) {
  console.error("usage: node scripts/check.mjs [--all] [--list]");
  process.exit(2);
}
const listOnly = asked.includes("--list");

/** What a command prints; null when it failed or, with `anyExit`, only when it could not run. */
const answer = (command, { anyExit = false } = {}) => {
  const done = spawnSync(command, { cwd: root, shell: true, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] });
  return done.status === 0 || (anyExit && done.status !== null) ? done.stdout.trim() : null;
};
const lines = (text) => (text ?? "").split(/\r?\n/).filter(Boolean);

// --- What changed -----------------------------------------------------------

// CI tests the branch merged into main as main is now, so main is fetched
// first. Without a network, the main known here has to do.
answer("git fetch --quiet origin main");
const base = answer("git merge-base HEAD origin/main") ?? answer("git merge-base HEAD main");
const files = base
  ? [...new Set([...lines(answer(`git diff --name-only ${base}`)), ...lines(answer("git ls-files --others --exclude-standard"))])]
  : [];
const behind = Number(answer("git rev-list --count HEAD..origin/main") ?? 0);

// Files no check here reads. A file that is neither one of these nor in an
// area below is one this script does not know: then everything runs.
const noCheck = /^(docs\/|bench\/|spikes\/|scripts\/|\.github\/|\.claude\/|[^/]+\.md$|LICENSE-|\.[a-z]+ignore$|\.editorconfig$|\.gitattributes$|about\.toml$)/;
const areas = {
  rust: /^(crates\/|apps\/desktop\/src-tauri\/|Cargo\.(toml|lock)$|rust-toolchain\.toml$|rustfmt\.toml$|\.cargo\/)/,
  // The app tests its types against the service's.
  desktop: /^(apps\/desktop\/(?!src-tauri\/)|crates\/regards-ipc\/src\/protocol\.rs$)/,
  licences: /(^|\/)Cargo\.(toml|lock)$|^deny\.toml$/,
  crates: /^(Cargo\.lock|deny\.toml)$/,
  packages: /^apps\/desktop\/package-lock\.json$/,
  age: /^(Cargo\.lock|apps\/desktop\/package-lock\.json|\.github\/workflows\/|\.github\/dependency-age\.json|scripts\/check-dependency-age\.mjs)/,
  website: /^(website\/|Cargo\.toml$|vercel\.json$)/,
};
const unknown = files.filter((file) => !noCheck.test(file) && !Object.values(areas).some((area) => area.test(file)));
const all = asked.includes("--all") || !base || unknown.length > 0;
const touches = (area) => all || files.some((file) => area.test(file));

// --- The checks, as the workflows run them ----------------------------------

// A group is a CI job: its checks run in order and stop at the first that
// fails. `needs` names what must be installed here for the answer to be CI's.
const checks = [];
const check = (group, name, command, { cwd = root, needs } = {}) => checks.push({ group, name, command, cwd, needs });

if (touches(areas.rust) || touches(areas.desktop)) check("Versions", "One version everywhere", "node scripts/check-version.mjs", { cwd: desktop });
if (touches(areas.rust)) {
  // CI also sets RUSTFLAGS=-D warnings. Not here: it would build every
  // dependency again, and Clippy already refuses the warnings of our crates.
  check("Rust", "Format", "cargo fmt --all -- --check");
  check("Rust", "Clippy", "cargo clippy --workspace --all-targets --locked -- -D warnings");
  check("Rust", "Tests", "cargo test --workspace --locked");
}
if (touches(areas.desktop)) {
  check("Desktop", "Type-check and build", "npm run build", { cwd: desktop, needs: "packages" });
  check("Desktop", "Lint", "npm run lint", { cwd: desktop, needs: "packages" });
  check("Desktop", "Unit tests", "npm test", { cwd: desktop, needs: "packages" });
}
if (touches(areas.licences)) check("Licences", "Licences, sources, bans", "cargo deny --all-features --log-level error check bans licenses sources", { needs: "cargo-deny" });
if (touches(areas.crates)) check("Rust crates", "Advisories", "cargo deny --all-features --log-level error check advisories", { needs: "cargo-deny" });
if (touches(areas.packages)) check("Web packages", "Advisories", "npm audit --package-lock-only --audit-level=moderate", { cwd: desktop });
if (touches(areas.age)) check("Dependency age", "Two weeks old", "node scripts/check-dependency-age.mjs");
if (touches(areas.website)) check("Website", "Build", "node website/build.mjs");

const groups = [...new Set(checks.map((one) => one.group))];
const runs = (group) => groups.includes(group);

// --- Does this computer judge as CI does? -----------------------------------

const warnings = [];
/** What a check needs and this computer lacks, and how to get it. */
const missing = {};

if (behind > 0) {
  warnings.push(`main has ${behind} commit${behind > 1 ? "s" : ""} this branch does not: CI tests the two merged. Merge main to test the same thing.`);
}

/** The Rust source files of the workspace's crates, marked as changed now. */
function markRustSources(packages) {
  const folders = packages.map((one) => `"${relative(root, dirname(one.manifest_path)).replaceAll("\\", "/")}"`);
  const sources = lines(answer(`git ls-files --cached --others --exclude-standard -- ${folders.join(" ")}`)).filter((file) => file.endsWith(".rs"));
  const now = new Date();
  for (const file of sources) if (existsSync(join(root, file))) utimesSync(join(root, file), now, now);
  return sources.length;
}

if (runs("Rust")) {
  // rust-toolchain.toml asks for "stable": CI installs the latest, this
  // computer keeps the one it has until `rustup update`. (`rustup check`
  // exits with 100 when there is an update.)
  const update = /^stable-\S+ - update available\s*: (\S+).*-> (\S+)/im.exec(answer("rustup check", { anyExit: true }) ?? "");
  if (update) {
    warnings.push(`Rust ${update[1]} here, ${update[2]} in CI: its Clippy may refuse what passes here. \`rustup update stable\` brings this computer level.`);
  }
  // Cargo tells a fresh build by file dates. In a target folder shared with
  // another checkout, that checkout's later build of a crate looks fresh
  // here, and Cargo would test its code, not ours.
  const workspace = JSON.parse(answer("cargo metadata --no-deps --format-version 1") ?? "null");
  if (workspace) {
    const fromRoot = relative(workspace.workspace_root, workspace.target_directory);
    if (fromRoot.startsWith("..") || isAbsolute(fromRoot)) {
      const marked = listOnly ? 0 : markRustSources(workspace.packages);
      warnings.push(
        `The target folder (${workspace.target_directory}) is outside this checkout` +
          (listOnly ? ": a run marks the Rust files here as changed first, so that Cargo builds them." : `: ${marked} Rust files marked as changed, so that Cargo builds what is here.`),
      );
    }
  }
}

if (runs("Desktop")) {
  // CI installs exactly the lock file (npm ci). npm records what it installed
  // in node_modules/.package-lock.json.
  const wanted = JSON.parse(readFileSync(join(desktop, "package-lock.json"), "utf8")).packages;
  const record = join(desktop, "node_modules", ".package-lock.json");
  const here = existsSync(record) ? JSON.parse(readFileSync(record, "utf8")).packages : null;
  const differ = Object.keys(wanted).filter((path) => path && !wanted[path].optional && here?.[path]?.version !== wanted[path].version);
  if (!here) missing.packages = "apps/desktop/node_modules is not there: run `npm ci` in apps/desktop";
  else if (differ.length > 0) {
    missing.packages = `apps/desktop/node_modules is not what package-lock.json asks for (${differ.length} packages differ, ${differ[0].replace(/^.*node_modules\//, "")} for one): run \`npm ci\` in apps/desktop`;
  }
}

if (checks.some((one) => one.needs === "cargo-deny") && answer("cargo deny --version") === null) {
  missing["cargo-deny"] = "cargo-deny is not installed: run `cargo install cargo-deny --locked`";
}
if (listOnly) warnings.push(...Object.values(missing));

// What only CI can do. Said, so that a pass here is not taken for more.
const onlyInCi = [];
if (runs("Rust")) onlyInCi.push("the Rust checks on the other systems (Windows, macOS and Linux)");
if (touches(/^crates\/regards-(imap|daemon)\//)) onlyInCi.push("the live IMAP tests, against a Dovecot server");
if (touches(/^(apps\/desktop\/src-tauri\/(tauri\.[a-z.]*json|Cargo\.toml|build\.rs|windows\/|capabilities\/|icons\/)|apps\/desktop\/scripts\/|apps\/desktop\/package(-lock)?\.json|Cargo\.lock|about\.toml)/)) {
  onlyInCi.push("the installers, built as for a release");
}
if (files.some((file) => file.startsWith(".github/workflows/"))) onlyInCi.push("the workflows themselves");

// --- Run --------------------------------------------------------------------

console.log(base ? `Compared with main (${base.slice(0, 7)}): ${files.length} file${files.length === 1 ? "" : "s"} changed.` : "No main to compare with: checking everything.");
if (unknown.length > 0) console.log(`Not sure what ${unknown[0]} can change: checking everything.`);

const results = [];
for (const group of groups) {
  let failedAt = null;
  for (const one of checks.filter((each) => each.group === group)) {
    const label = `${group}: ${one.name}`;
    if (listOnly) results.push({ label, state: "would run", note: one.command });
    else if (failedAt) results.push({ label, state: "not run", note: `after ${failedAt}` });
    else {
      let note = missing[one.needs];
      let ok = false;
      if (!note) {
        console.log(`\n=== ${label}\n$ ${one.command}`);
        const started = Date.now();
        ok = spawnSync(one.command, { cwd: one.cwd, shell: true, stdio: "inherit" }).status === 0;
        note = `${Math.round((Date.now() - started) / 1000)} s`;
      }
      results.push({ label, state: ok ? "ok" : "FAILED", note });
      if (!ok) failedAt = one.name;
    }
  }
}

if (results.length > 0) console.log("");
for (const { label, state, note } of results) console.log(`  ${state.padEnd(9)}  ${label}  (${note})`);
for (const warning of warnings) console.log(`\n  Note: ${warning}`);
if (onlyInCi.length > 0) console.log(`\n  Only CI runs: ${onlyInCi.join("; ")}.`);

const failed = results.filter((one) => one.state === "FAILED").length;
if (listOnly) process.exit(0);
if (checks.length === 0) console.log("\nNothing in these changes for the checks here to read.");
else console.log(failed > 0 ? `\n${failed} check${failed > 1 ? "s" : ""} did not pass.` : "\nAll of it passes here.");
process.exit(failed > 0 ? 1 : 0);

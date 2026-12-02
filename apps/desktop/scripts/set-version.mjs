// A release sets Regards' version in three files (docs/releasing.md). Cargo and
// npm then carry it into their lock files, so this runs them instead of editing
// those by hand: `cargo check` rewrites Cargo.lock, `npm install` rewrites
// package-lock.json. Pass the version, or nothing to count up the last number:
//
//   npm run set-version -- 0.4.0-fork.10
//   npm run set-version                          (0.4.0-fork.9 → 0.4.0-fork.10)

import { spawnSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const resolve = (path) => join(root, path);
const text = (path) => readFileSync(resolve(path), "utf8");
const write = (path, contents) => writeFileSync(resolve(path), contents);
const json = (path) => JSON.parse(text(path));
const writeJson = (path, value) => write(path, `${JSON.stringify(value, null, 2)}\n`);

const fail = (message) => {
  console.error(`::error::${message}`);
  process.exit(1);
};

const run = (command, args, cwd) => {
  console.log(`\n$ ${command} ${args.join(" ")}   (${relative(root, cwd) || "."})`);
  const { status } = spawnSync(command, args, { cwd, stdio: "inherit", shell: process.platform === "win32" });
  if (status !== 0) fail(`${command} ${args.join(" ")} failed, so a lock file may not have taken the version`);
};

const readCargoVersion = (cargo) => /^\[workspace\.package\]\s+version = "([^"]+)"/m.exec(cargo)?.[1];
const VERSION = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/;

const cargo = text("Cargo.toml");
const current = readCargoVersion(cargo);
if (!current) fail("Cargo.toml has no [workspace.package] version");

const requested = process.argv[2];
const next = requested ?? current.replace(/\d+$/, (digits) => String(Number(digits) + 1));
if (!VERSION.test(next)) fail(`Not a version: ${next}`);
if (next === current) {
  console.log(`Already ${next}`);
  process.exit(0);
}

// The three files a release sets. Every crate takes its version from Cargo.toml.
write(
  "Cargo.toml",
  cargo.replace(/^(\[workspace\.package\]\s+version = ")[^"]+(")/m, (_, before, after) => `${before}${next}${after}`),
);
for (const path of ["apps/desktop/package.json", "apps/desktop/src-tauri/tauri.conf.json"]) {
  writeJson(path, { ...json(path), version: next });
}

// A lock file names the version of the packages in the workspace, and Cargo and
// npm are the ones that know how to write it. npm rewrites the lock as its own
// version sees it, so an npm older than the one that last wrote it changes more
// than the version: check the diff, and leave out what the version didn't cause.
run("cargo", ["check"], root);
run("npm", ["install"], join(root, "apps/desktop"));

// Read them back, as check-version.mjs does: a file that didn't take the version
// is better found here than on release day. A package from a registry is the
// only kind with a source line in Cargo.lock, so the others are ours.
const cargoLock = text("Cargo.lock")
  .split(/\n(?=\[\[package\]\])/)
  .filter((block) => block.startsWith("[[package]]") && !/^source = /m.test(block))
  .map((block) => /^version = "(.*)"$/m.exec(block)?.[1]);

const found = {
  "Cargo.toml": [readCargoVersion(text("Cargo.toml"))],
  "Cargo.lock": cargoLock,
  "apps/desktop/package.json": [json("apps/desktop/package.json").version],
  "apps/desktop/package-lock.json": [json("apps/desktop/package-lock.json").version],
  "apps/desktop/src-tauri/tauri.conf.json": [json("apps/desktop/src-tauri/tauri.conf.json").version],
};

let everywhere = true;
for (const [path, versions] of Object.entries(found)) {
  const distinct = [...new Set(versions)];
  const packages = versions.length > 1 ? `  (${versions.length} packages)` : "";
  console.log(`${distinct.join(" ") || "none"}  ${path}${packages}`);
  if (distinct.length !== 1 || distinct[0] !== next) everywhere = false;
}
if (!everywhere) fail(`${next} did not reach every file`);
console.log(`\n${current} → ${next}`);

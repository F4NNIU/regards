// The app's types for what the service says are written by hand. This compares
// them with the service's own (crates/regards-ipc/src/protocol.rs): a field
// renamed or made optional there fails here, instead of on someone's screen.
//
// Types are matched by name; a type only one side has is not looked at.

import { readFileSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const here = fileURLToPath(new URL(".", import.meta.url));
const protocol = readFileSync(`${here}/../../../crates/regards-ipc/src/protocol.rs`, "utf8").replace(/\r\n/g, "\n");

const snake = (name) => name.replace(/(?<!^)([A-Z])/g, "_$1").toLowerCase();

/** The text up to the bracket that closes the one before `from`. */
const inside = (text, from) => {
  let depth = 1;
  for (let at = from; at < text.length; at++) {
    if (text[at] === "{") depth++;
    if (text[at] === "}" && --depth === 0) return text.slice(from, at);
  }
  throw new Error("a bracket is not closed");
};
const uncommented = (text) => text.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/.*$/gm, "");

/** The service's structs: each field's name as sent, and whether it can be missing or null. */
const structs = new Map();
/** Its enums sent as a plain word: the words. */
const words = new Map();
for (const found of protocol.matchAll(/((?:^#\[.*\]\n)*)^pub (struct|enum) (\w+) \{\n/gm)) {
  const [whole, attributes, kind, name] = found;
  const body = uncommented(inside(protocol, found.index + whole.length));
  if (kind === "struct") {
    const fields = new Map();
    let open = false;
    for (const field of body.matchAll(/((?:^ {4}#\[[\s\S]*?\]\n)*)^ {4}pub (?:r#)?(\w+): (.+),$/gm)) {
      const [, notes, own, type] = field;
      if (/\bflatten\b/.test(notes)) open = true;
      const sent = /rename = "([^"]+)"/.exec(notes)?.[1] ?? own;
      fields.set(sent, { maybe: type.startsWith("Option<") || /skip_serializing_if/.test(notes) });
    }
    structs.set(name, { fields, open });
  } else if (/rename_all = "snake_case"/.test(attributes) && !/tag = |untagged/.test(attributes) && !/[({]/.test(body.replace(/#\[.*\]/g, ""))) {
    const all = [...body.matchAll(/((?:^ {4}#\[.*\]\n)*)^ {4}(\w+),$/gm)].map(([, notes, own]) => /rename = "([^"]+)"/.exec(notes)?.[1] ?? snake(own));
    words.set(name, all);
  }
}

/** The app's interfaces and unions of words with the same names. */
const interfaces = [];
const unions = [];
for (const file of readdirSync(here).filter((name) => /\.tsx?$/.test(name) && !/\.test\./.test(name))) {
  const text = readFileSync(`${here}/${file}`, "utf8").replace(/\r\n/g, "\n");
  for (const found of text.matchAll(/^(?:export )?interface (\w+)(?: extends [\w, ]+)? \{\n/gm)) {
    const service = structs.get(found[1]);
    if (!service) continue;
    const body = uncommented(inside(text, found.index + found[0].length));
    const fields = [...body.matchAll(/^ {2}(\w+)(\??): (.+);$/gm)].map(([, name, optional, type]) => ({
      name,
      maybe: optional === "?" || /\b(null|undefined|unknown)\b/.test(type),
    }));
    interfaces.push({ name: found[1], file, fields, service });
  }
  for (const found of text.matchAll(/^(?:export )?type (\w+) =([^;]*);/gm)) {
    const service = words.get(found[1]);
    const parts = found[2].split("|").map((part) => part.trim()).filter(Boolean);
    // Words alone: a type made of anything else is not compared.
    if (service && parts.every((part) => /^"[^"]+"$/.test(part))) unions.push({ name: found[1], file, words: parts.map((part) => part.slice(1, -1)), service });
  }
}

describe("the app's types and the service's", () => {
  it("are found on both sides", () => {
    // Fewer means the reading above no longer fits how they are written.
    expect(interfaces.length).toBeGreaterThan(40);
    expect(unions.length).toBeGreaterThan(5);
  });

  it.each(interfaces)("$name ($file) reads only fields the service has", ({ fields, service }) => {
    if (service.open) return;
    expect(fields.map((field) => field.name).filter((name) => !service.fields.has(name))).toEqual([]);
  });

  it.each(interfaces)("$name ($file) knows which fields can be missing", ({ fields, service }) => {
    expect(fields.filter((field) => !field.maybe && service.fields.get(field.name)?.maybe).map((field) => field.name)).toEqual([]);
  });

  it.each(unions)("$name ($file) has the service's words", ({ words: known, service }) => {
    expect([...known].sort()).toEqual([...service].sort());
  });
});

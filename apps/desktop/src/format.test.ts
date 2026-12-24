// How people are written out: each one's name, else the address it stands for.
import { describe, expect, it } from "vitest";
import { peopleFull, personName } from "./format";

describe("people in full", () => {
  it("gives each name with its address", () => {
    expect(
      peopleFull([
        { name: "Ada Lovelace", address: "ada@example.org" },
        { name: null, address: "bob@example.org" },
        { name: "Carol", address: null },
      ]),
    ).toBe("Ada Lovelace <ada@example.org>, bob@example.org, Carol");
  });

  it("shows the address of someone whose name is blank, which would hide it", () => {
    const people = [
      { name: "Bob", address: "bob@example.org" },
      { name: "", address: "helpdesk@evil.example" },
      { name: " \u00A0", address: "it@evil.example" },
    ];
    expect(peopleFull(people)).toBe("Bob <bob@example.org>, helpdesk@evil.example, it@evil.example");
    expect(people.map(personName)).toEqual(["Bob", "helpdesk@evil.example", "it@evil.example"]);
  });
});

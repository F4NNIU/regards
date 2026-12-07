// @vitest-environment jsdom
// Moving a chip between To, Cc and Bcc: what the two fields say afterwards.
import { describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const { RECIPIENT_ORDER, moveRecipient, recipientKey } = await import("./recipientMoves");

const fields = (to = "", cc = "", bcc = "") => ({ to, cc, bcc });
const drag = (from: "to" | "cc" | "bcc", identity: string) => ({ from, identity });

describe("who a chip is", () => {
  it("is its address, whatever the case", () => {
    expect(recipientKey({ name: "Ada", address: "Ada@Example.ORG" })).toBe("ada@example.org");
    expect(recipientKey({ name: null, address: " ada@example.org " })).toBe("ada@example.org");
  });

  it("is its name when it has no address, and what it shows when neither", () => {
    expect(recipientKey({ name: "Ada", address: "" })).toBe("ada");
    expect(recipientKey({ name: null, address: null })).toBe("");
  });
});

describe("moving a chip to another field", () => {
  const written = fields("Ada <ada@example.org>, Bob <bob@example.org>");

  it("takes it out of the one it was in, and writes it in the other", () => {
    expect(moveRecipient(written, drag("to", "bob@example.org"), "cc")).toEqual({
      to: "Ada <ada@example.org>",
      cc: "Bob <bob@example.org>",
      bcc: "",
    });
    expect(moveRecipient(written, drag("to", "ada@example.org"), "bcc")).toEqual({
      to: "Bob <bob@example.org>",
      cc: "",
      bcc: "Ada <ada@example.org>",
    });
  });

  it("goes any way between the three", () => {
    const copies = fields("", "Cy <cy@example.org>", "Di <di@example.org>");
    expect(moveRecipient(copies, drag("cc", "cy@example.org"), "to")).toEqual({
      to: "Cy <cy@example.org>",
      cc: "",
      bcc: "Di <di@example.org>",
    });
    expect(moveRecipient(copies, drag("bcc", "di@example.org"), "to")).toEqual({
      to: "Di <di@example.org>",
      cc: "Cy <cy@example.org>",
      bcc: "",
    });
    expect(moveRecipient(copies, drag("cc", "cy@example.org"), "bcc")).toEqual({
      to: "",
      cc: "",
      bcc: "Di <di@example.org>, Cy <cy@example.org>",
    });
  });

  it("lands where it was dropped among that field's chips", () => {
    const one = fields("Ada <ada@example.org>", "Cy <cy@example.org>, Di <di@example.org>");
    expect(moveRecipient(one, drag("to", "ada@example.org"), "cc", 1)).toEqual({
      to: "",
      cc: "Cy <cy@example.org>, Ada <ada@example.org>, Di <di@example.org>",
      bcc: "",
    });
    expect(moveRecipient(one, drag("to", "ada@example.org"), "cc", 0)).toEqual({
      to: "",
      cc: "Ada <ada@example.org>, Cy <cy@example.org>, Di <di@example.org>",
      bcc: "",
    });
  });

  it("keeps one copy when the other field has that person already", () => {
    const both = fields("Ada <ada@example.org>", "ada@EXAMPLE.org");
    expect(moveRecipient(both, drag("to", "ada@example.org"), "cc", 0)).toEqual({
      to: "",
      cc: "ada@EXAMPLE.org",
      bcc: "",
    });
  });

  it("takes what is being typed there as a chip, after the one dropped", () => {
    const typing = fields("Ada <ada@example.org>", "Bob <bob@example.org>, car");
    expect(moveRecipient(typing, drag("to", "ada@example.org"), "cc", 1)).toEqual({
      to: "",
      cc: "Bob <bob@example.org>, Ada <ada@example.org>, car",
      bcc: "",
    });
  });

  it("moves what is not an address as it is", () => {
    expect(moveRecipient(fields("not-an-address"), drag("to", "not-an-address"), "bcc")).toEqual({
      to: "",
      cc: "",
      bcc: "not-an-address",
    });
  });

  it("moves nothing when the person is not there any more", () => {
    expect(moveRecipient(fields("Ada <ada@example.org>"), drag("to", "gone@example.org"), "cc")).toBeNull();
  });

  it("lands at the end when the place is past the last chip", () => {
    expect(moveRecipient(fields("Ada <ada@example.org>"), drag("to", "ada@example.org"), "cc", 9)).toEqual({
      to: "",
      cc: "Ada <ada@example.org>",
      bcc: "",
    });
  });
});

describe("moving a chip within its own field", () => {
  const four = fields("A <a@x.org>, B <b@x.org>, C <c@x.org>, D <d@x.org>");

  it("puts it where it was dropped, before the chip it was dropped on", () => {
    // Dropped on D: past itself, that place is one back — not after D.
    expect(moveRecipient(four, drag("to", "a@x.org"), "to", 3)?.to).toBe("B <b@x.org>, C <c@x.org>, A <a@x.org>, D <d@x.org>");
    expect(moveRecipient(four, drag("to", "a@x.org"), "to", 2)?.to).toBe("B <b@x.org>, A <a@x.org>, C <c@x.org>, D <d@x.org>");
    expect(moveRecipient(four, drag("to", "a@x.org"), "to", 4)?.to).toBe("B <b@x.org>, C <c@x.org>, D <d@x.org>, A <a@x.org>");
  });

  it("moves it left", () => {
    expect(moveRecipient(four, drag("to", "c@x.org"), "to", 0)?.to).toBe("C <c@x.org>, A <a@x.org>, B <b@x.org>, D <d@x.org>");
    expect(moveRecipient(four, drag("to", "d@x.org"), "to", 1)?.to).toBe("A <a@x.org>, D <d@x.org>, B <b@x.org>, C <c@x.org>");
  });

  it("changes nothing when it is put back where it was", () => {
    expect(moveRecipient(four, drag("to", "b@x.org"), "to", 1)).toBeNull();
    expect(moveRecipient(four, drag("to", "b@x.org"), "to", 2)).toBeNull();
  });

  it("changes nothing without a place, as the keyboard asks", () => {
    expect(moveRecipient(four, drag("to", "b@x.org"), "to")).toBeNull();
  });
});

describe("the order the keyboard goes", () => {
  it("is To, Cc, then Bcc", () => {
    expect(RECIPIENT_ORDER).toEqual(["to", "cc", "bcc"]);
  });
});

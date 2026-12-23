// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const { invoke } = await import("@tauri-apps/api/core");
const {
  draftFromLink,
  draftWithFiles,
  fillPlaceholders,
  insertTemplateHtml,
  isUntouched,
  newDraft,
  signatureBlocksIn,
  signatureFormIn,
  swapSignatureBlocks,
  swapSignatureHtml,
  textSignature,
  textToHtml,
} = await import("./compose");

describe("templates in a draft", () => {
  it("go where one writes: above the signature, in place of the empty first line", () => {
    const signed = textToHtml("\n\nAda");
    expect(insertTemplateHtml(signed, { body: "Thanks for booking.\nSee you soon.", html: null })).toBe(
      "<p>Thanks for booking.<br>See you soon.</p><p>Ada</p>",
    );
    expect(insertTemplateHtml("<p>Hi</p>", { body: "", html: "<p><b>Formatted</b></p>" })).toBe(
      "<p><b>Formatted</b></p><p>Hi</p>",
    );
  });
});

describe("signatures in a formatted draft", () => {
  const reply = textToHtml("Yes!\n\nOn 2026-10-18 10:05 UTC, Bob wrote:\n> Plans?");

  it("swaps the old signature for the new one", () => {
    const signed = textToHtml("Yes!\n\nAda\nRegards") + textToHtml("On 2026-10-18 10:05 UTC, Bob wrote:\n> Plans?");
    expect(swapSignatureHtml(signed, "Ada\nRegards", "Ada Lovelace")).toBe(
      "<p>Yes!</p><p>Ada Lovelace</p><p>On 2026-10-18 10:05 UTC, Bob wrote:</p><blockquote><p>Plans?</p></blockquote>",
    );
    expect(swapSignatureHtml(signed, "Ada\nRegards", "")).toBe(
      "<p>Yes!</p><p>On 2026-10-18 10:05 UTC, Bob wrote:</p><blockquote><p>Plans?</p></blockquote>",
    );
  });

  it("puts a new one above the quote, a forward, or at the end", () => {
    expect(swapSignatureHtml(reply, "", "Ada")).toBe(
      "<p>Yes!</p><p>Ada</p><p>On 2026-10-18 10:05 UTC, Bob wrote:</p><blockquote><p>Plans?</p></blockquote>",
    );
    const forward = textToHtml("See below\n\n---------- Forwarded message ----------\nSubject: Plans\n\nHi");
    expect(swapSignatureHtml(forward, "", "Ada")).toBe(
      "<p>See below</p><p>Ada</p><p>---------- Forwarded message ----------<br>Subject: Plans</p><p>Hi</p>",
    );
    expect(swapSignatureHtml("<p>Hello</p>", "Gone", "Bea")).toBe("<p>Hello</p><p>Bea</p>");
  });

  it("starts a new message with room above the signature", () => {
    expect(textToHtml("\n\nAda")).toBe("<p></p><p>Ada</p>");
  });
});

describe("template placeholders", () => {
  const names = { to: "Lena Müller", me: "Ada Lovelace" };

  it("take the first recipient's names and the sender's", () => {
    expect(fillPlaceholders("Dear {{First Name}}, from {{my first name}} ({{ my name }})", names)).toBe(
      "Dear Lena, from Ada (Ada Lovelace)",
    );
    expect(fillPlaceholders("{{name}} {{last name}}", names)).toBe("Lena Müller Müller");
  });

  it("stay for the send check to ask about when there is nothing to fill them", () => {
    expect(fillPlaceholders("Hi {{name}}, [[date]] {{order}}", { to: null, me: null })).toBe(
      "Hi {{name}}, [[date]] {{order}}",
    );
    expect(fillPlaceholders("{{last name}}", { to: "Lena", me: null })).toBe("{{last name}}");
  });

  it("are escaped in formatted text", () => {
    expect(fillPlaceholders("<p>Hi {{name}}</p>", { to: "Bob <& Co>", me: null }, true)).toBe(
      "<p>Hi Bob &lt;&amp; Co&gt;</p>",
    );
  });
});

describe("formatted signatures", () => {
  const formatted = `<p><strong>Ada</strong> <span data-colour="#1565c0">Engines Ltd</span></p><p><img src="data:image/png;base64,AA" data-cid="logo@regards"></p>`;

  it("take a plain one's place, found by its words whatever the formatting", () => {
    const fresh = `<p></p>${textSignature("Ada Engines Ltd")}`;
    expect(swapSignatureBlocks(fresh, textSignature("Ada Engines Ltd"), formatted)).toBe(`<p></p>${formatted}`);
  });

  it("are found again with their pictures, and give way to another", () => {
    const written = `<p>Yes!</p>${formatted}<p>On Mon, Bob wrote:</p><blockquote><p>Plans?</p></blockquote>`;
    expect(swapSignatureBlocks(written, formatted, textSignature("Ada"))).toBe(
      "<p>Yes!</p><p>Ada</p><p>On Mon, Bob wrote:</p><blockquote><p>Plans?</p></blockquote>",
    );
    // Edited past recognising: the new one goes above the quote, the old one stays.
    const edited = written.replace("Engines Ltd", "Engines Limited");
    expect(swapSignatureBlocks(edited, formatted, "<p>Bea</p>")).toBe(edited.replace("<p>On Mon", "<p>Bea</p><p>On Mon"));
  });

  it("are found in the editor, block by block, for the bar that switches them", () => {
    const editor = document.createElement("div");
    editor.innerHTML = `<p>Yes!</p>${formatted}<p>On Mon, Bob wrote:</p><blockquote><p>Plans?</p></blockquote>`;
    const found = signatureBlocksIn(editor, formatted);
    expect(found).toEqual([editor.children[1], editor.children[2]]);
    // Edited past recognising, or none chosen: nothing to point at.
    editor.children[1].textContent = "Ada, Engines Limited";
    expect(signatureBlocksIn(editor, formatted)).toEqual([]);
    expect(signatureBlocksIn(editor, "")).toEqual([]);
  });

  it("are told from their text alone, as a draft made with the text only holds them", () => {
    const text = textSignature("Ada Engines Ltd");
    const forms = [formatted, text];
    // Made by an agent: the text alone, above the quote.
    const made = `<p>Yes!</p>${text}<p>On Mon, Bob wrote:</p><blockquote><p>Plans?</p></blockquote>`;
    expect(signatureFormIn(made, forms)).toBe(text);
    // Swapped for the formatted one: it holds that, and its text no longer stands alone.
    const shown = swapSignatureBlocks(made, text, formatted);
    expect(shown).toBe(made.replace(text, formatted));
    expect(signatureFormIn(shown, forms)).toBe(formatted);
    // A formatted one without pictures says what its text says: taken as itself, not swapped again.
    const plainWords = "<p><strong>Ada</strong> Engines Ltd</p>";
    expect(signatureFormIn(`<p>Yes!</p>${plainWords}`, [plainWords, text])).toBe(plainWords);
    // Edited past recognising, or none at all.
    expect(signatureFormIn("<p>Yes!</p><p>Ada, Engines Limited</p>", forms)).toBeNull();
    expect(signatureFormIn("<p>Yes!</p>", [])).toBeNull();
  });
});

// Closed as it opened, a message started here is deleted (see Composer's
// close): it took the files dropped, or what a link said, with it.
describe("a message started with something in it", () => {
  let next = 100;
  let attached = true;
  const link = { kind: "compose" as const, to: [], cc: [], bcc: [], subject: "", body: "" };
  beforeEach(() => {
    next += 1;
    attached = true;
    const draft = { id: next, to: [], cc: [{ name: null, address: "me@example.org" }], bcc: [], subject: "", body: "Ada", html: "<p>Ada</p>" };
    vi.mocked(invoke).mockReset();
    vi.mocked(invoke).mockImplementation((command, args) => {
      if (command === "draft_create") return Promise.resolve(draft);
      if (command === "draft_update") return Promise.resolve((args as { draft: unknown }).draft);
      if (command === "draft_attach_dropped") {
        return Promise.resolve(attached ? { draft, refused: [] } : { draft: null, refused: [{ name: "big.iso", error: "too big" }] });
      }
      return Promise.reject(new Error(`not here: ${command}`));
    });
  });

  it("is kept with the files dropped on the window", async () => {
    expect(await draftWithFiles("a1", 3)).toEqual({ id: next, refused: [] });
    expect(vi.mocked(invoke)).toHaveBeenCalledWith("draft_attach_dropped", { draftId: next, dropId: 3, inline: false });
    expect(isUntouched(next)).toBe(false);
  });

  it("is as empty as any new one when every file was refused", async () => {
    attached = false;
    expect((await draftWithFiles("a1", 3)).refused).toHaveLength(1);
    expect(isUntouched(next)).toBe(true);
  });

  it("is kept with what a link says, beside what the daemon put in", async () => {
    const saved = await draftFromLink("a1", { ...link, to: ["bo@example.org"], cc: ["ME@example.org"], subject: "Plot", body: "Hi <Bo>" });
    expect(saved).toMatchObject({
      to: [{ name: null, address: "bo@example.org" }],
      cc: [{ name: null, address: "me@example.org" }],
      subject: "Plot",
      body: "Hi <Bo>\n\nAda",
    });
    expect(saved.html).toMatch(/^<p>Hi &lt;Bo&gt;<\/p>.*<p>Ada<\/p>$/);
    expect(isUntouched(next)).toBe(false);
  });

  it("is as empty as any new one from a link that says nothing, or from Write", async () => {
    await draftFromLink("a1", link);
    expect(isUntouched(next)).toBe(true);
    await newDraft("a1");
    expect(isUntouched(next)).toBe(true);
  });
});

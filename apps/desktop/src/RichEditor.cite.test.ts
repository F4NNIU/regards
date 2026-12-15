// @vitest-environment jsdom
// A reply's quoted message is a `<blockquote type="cite">`, which readers fold.
// The editor used to drop the mark as soon as the reply was typed in, so the
// quoted history went out open (#362).
import { Editor } from "@tiptap/core";
import StarterKit from "@tiptap/starter-kit";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(() => Promise.resolve(() => {})) }));
const { Cited } = await import("./RichEditor");

let editor: Editor | null = null;
afterEach(() => editor?.destroy());

const editing = (content: string) => {
  editor = new Editor({ extensions: [StarterKit, Cited], content });
  return editor;
};

describe("the quote under a reply", () => {
  it("keeps type=cite once the reply is typed in", () => {
    const reply = editing('<p></p><p>On 3 Dec, Ada wrote:</p><blockquote type="cite"><p>Lunch?</p></blockquote>');
    reply.commands.setTextSelection(1);
    reply.commands.insertContent("Yes");
    // (The editor keeps an empty line after the last block, to type in.)
    expect(reply.getHTML().replace(/<p><\/p>$/, "")).toBe(
      '<p>Yes</p><p>On 3 Dec, Ada wrote:</p><blockquote type="cite"><p>Lunch?</p></blockquote>',
    );
  });

  it("keeps it when the quote itself is written in", () => {
    const reply = editing('<blockquote type="cite"><p>Lunch?</p></blockquote>');
    reply.commands.setTextSelection(reply.state.doc.content.size - 2);
    reply.commands.insertContent(" At noon?");
    expect(reply.getHTML()).toContain('<blockquote type="cite"><p>Lunch? At noon?</p></blockquote>');
  });

  it("is not given to a quote made with the Quote button", () => {
    const written = editing("<p>A thought</p>");
    written.commands.selectAll();
    written.commands.toggleBlockquote();
    expect(written.getHTML().replace(/<p><\/p>$/, "")).toBe("<blockquote><p>A thought</p></blockquote>");
  });
});

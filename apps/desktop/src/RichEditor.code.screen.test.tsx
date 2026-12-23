// @vitest-environment jsdom
// What an agent's Markdown gives (ADR-0023 §2), the composer holds: a code
// block keeps its lines as written, and a numbered list its first number.
// Before, the composer had no code blocks: opening an agent's draft to change
// a word turned its code into paragraphs, and the message went out so.
import type { Editor } from "@tiptap/core";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(() => Promise.resolve(() => {})) }));
const { RichEditor } = await import("./RichEditor");
const { toStoredHtml } = await import("./images");

beforeEach(() => {
  vi.useFakeTimers();
  document.elementFromPoint ??= () => null;
  Range.prototype.getClientRects ??= () => [] as unknown as DOMRectList;
  Range.prototype.getBoundingClientRect ??= () => new DOMRect();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const opening = (initial: string) => {
  const onChange = vi.fn();
  let editor: Editor | null = null;
  render(
    <RichEditor initial={initial} onChange={onChange} onSend={() => {}} onEditor={(opened) => (editor = opened)} disabled={false} autofocus={false} />,
  );
  act(() => vi.runAllTimers());
  if (!editor) throw new Error("no editor");
  return { editor: editor as Editor, onChange };
};

/** What the composer keeps once a word is added at the start. */
const keptAfterAWord = (initial: string) => {
  const { editor, onChange } = opening(initial);
  act(() => {
    editor.commands.setTextSelection(1);
    editor.commands.insertContent("Hi ");
  });
  return toStoredHtml(onChange.mock.lastCall?.[0] as string);
};

describe("an agent's draft, opened in the composer", () => {
  it("keeps a code block's lines and spaces as written", () => {
    const kept = keptAfterAWord("<p>Run this:</p><pre><code>fn main() {\n    println!(\"&lt;hi&gt;\");\n}</code></pre>");
    expect(kept).toContain('<pre><code>fn main() {\n    println!("&lt;hi&gt;");\n}</code></pre>');
    expect(kept).toContain("<p>Hi Run this:</p>");
  });

  it("keeps a numbered list's first number, 0 too", () => {
    expect(keptAfterAWord('<p>Steps</p><ol start="3"><li><p>three</p></li><li><p>four</p></li></ol>')).toContain('<ol start="3"><li>');
    expect(keptAfterAWord('<p>Steps</p><ol start="0"><li><p>zero</p></li></ol>')).toContain('<ol start="0"><li>');
    // One from 1 says nothing, as before.
    expect(keptAfterAWord("<p>Steps</p><ol><li><p>one</p></li></ol>")).toContain("<ol><li>");
  });
});

describe("the Code block button", () => {
  it("makes the line a code block, and back", () => {
    const { editor, onChange } = opening("<p>let x = 1;</p>");
    act(() => editor.commands.setTextSelection(3));
    const button = screen.getByRole("button", { name: "Code block" });
    expect(button.getAttribute("aria-pressed")).toBe("false");
    fireEvent.click(button);
    expect(onChange.mock.lastCall?.[0]).toContain("<pre><code>let x = 1;</code></pre>");
    expect(button.getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(button);
    expect(onChange.mock.lastCall?.[0]).toContain("<p>let x = 1;</p>");
  });
});

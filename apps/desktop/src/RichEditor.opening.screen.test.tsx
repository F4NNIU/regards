// @vitest-environment jsdom
// The editor opens on the text as it keeps it, so nothing changes it before
// the person writes. A reply ends with its quote and a signature may end with
// a table: the editor added its empty last line on its first change of any
// kind, the focus included. A reply closed at once was then kept as a draft,
// and in Safari, where Tiptap focuses in the middle of its focus command, the
// editor threw "Applying a mismatched transaction" and never finished starting.
import type { Editor } from "@tiptap/core";
import { act, cleanup, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(() => Promise.resolve(() => {})) }));
const { RichEditor } = await import("./RichEditor");

const REPLY = '<p></p><p>On 3 Dec, Ada wrote:</p><blockquote type="cite"><p>Lunch?</p></blockquote>';
const SIGNED = "<p></p><table><tbody><tr><td><p>Ada Lovelace</p></td><td><p>Analyst</p></td></tr></tbody></table>";
const SAFARI =
  "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15";

beforeEach(() => {
  vi.useFakeTimers();
  document.elementFromPoint ??= () => null;
  Range.prototype.getClientRects ??= () => [] as unknown as DOMRectList;
  Range.prototype.getBoundingClientRect ??= () => new DOMRect();
  // As browsers do, and jsdom does not for an editable element: focusing
  // it fires its focus event at once.
  vi.spyOn(HTMLElement.prototype, "focus").mockImplementation(function (this: HTMLElement) {
    this.dispatchEvent(new FocusEvent("focus"));
  });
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
    <RichEditor
      initial={initial}
      onChange={onChange}
      onSend={() => {}}
      onEditor={(opened) => (editor = opened)}
      disabled={false}
      autofocus
    />,
  );
  // The editor focuses itself and says it is ready on its next turn.
  act(() => vi.runAllTimers());
  if (!editor) throw new Error("no editor");
  return { editor: editor as Editor, onChange };
};

describe("the editor, as it opens", () => {
  it.each([
    ["a reply, ending with its quote", REPLY, "<p></p>"],
    ["a message ending with a signature's table", SIGNED, "<p></p>"],
    ["a message ending with a line of text", "<p>Hello</p>", "<p>Hello</p>"],
  ])("does not change %s before it is written in", (_, initial, last) => {
    const { editor, onChange } = opening(initial);
    expect(editor.isInitialized).toBe(true);
    expect(editor.isFocused).toBe(true);
    // An empty last line is already there after a quote or a table, to type in.
    expect(editor.getHTML().endsWith(last)).toBe(true);
    expect(editor.getHTML().endsWith(`${last}<p></p>`)).toBe(false);
    // Not even a change that is not one makes it add anything.
    act(() => editor.view.dispatch(editor.state.tr.setMeta("nothing", true)));
    expect(onChange).not.toHaveBeenCalled();
  });

  it("starts in Safari, which Tiptap focuses in the middle of its focus command", () => {
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue(SAFARI);
    const { editor, onChange } = opening(REPLY);
    expect(editor.isInitialized).toBe(true);
    expect(editor.isFocused).toBe(true);
    expect(editor.state.selection.from).toBe(1);
    expect(onChange).not.toHaveBeenCalled();
  });

  it("still keeps what is written, with the quote as it came", () => {
    const { editor, onChange } = opening(REPLY);
    act(() => editor.commands.insertContent("Yes"));
    expect(onChange.mock.lastCall?.[0]).toBe(
      '<p>Yes</p><p>On 3 Dec, Ada wrote:</p><blockquote type="cite"><p>Lunch?</p></blockquote><p></p>',
    );
  });
});

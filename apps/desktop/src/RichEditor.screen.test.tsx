// @vitest-environment jsdom
// A message quoted under a reply keeps its mark while the editor holds it.
import type { Editor } from "@tiptap/core";
import { cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { RichEditor } from "./RichEditor";
import { pastePlainly } from "./paste";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn(() => Promise.resolve(undefined)) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

afterEach(() => {
  cleanup();
  invoke.mockClear();
});

const editorOf = async (initial: string, disabled = false): Promise<Editor> => {
  let found: Editor | undefined;
  render(
    <RichEditor
      initial={initial}
      onChange={() => {}}
      onSend={() => {}}
      onEditor={(editor) => {
        found = editor;
      }}
      disabled={disabled}
      autofocus={false}
    />,
  );
  await waitFor(() => expect(found).toBeDefined());
  return found as Editor;
};

it("keeps the mark of a message quoted under a reply", async () => {
  const editor = await editorOf('<p>Yes</p><blockquote type="cite"><p>Lunch?</p></blockquote>');
  expect(editor.getHTML()).toContain('<blockquote type="cite">');
  expect(editor.getHTML()).toContain("<p>Lunch?</p>");
});

it("keeps the mark while the quote is written in", async () => {
  const editor = await editorOf('<blockquote type="cite"><p>Lunch?</p></blockquote>');
  editor.commands.insertContentAt(2, "A longer ");
  expect(editor.getHTML()).toContain('<blockquote type="cite">');
  expect(editor.getHTML()).toContain("A longer Lunch?");
});

it("leaves a quote written here without the mark, for it to stay open", async () => {
  const editor = await editorOf("<p>a line of my own</p>");
  editor.commands.selectAll();
  editor.commands.toggleBlockquote();
  expect(editor.getHTML()).toContain("<blockquote>");
  expect(editor.getHTML()).not.toContain('type="cite"');
});

it("takes a pasted text as text: its lines kept, its markup not read", async () => {
  const editor = await editorOf("<p>First</p>");
  pastePlainly(editor, "Second <b>not bold</b>\nand a line under it\n\nAnother paragraph");
  const html = editor.getHTML();
  expect(html).toContain("Second &lt;b&gt;not bold&lt;/b&gt;<br>and a line under it");
  expect(html).toContain("<p>Another paragraph</p>");
  expect(html).not.toContain("<strong>");
  expect(html).not.toContain("<b>");
});

it("does nothing when the text held no text at all", async () => {
  const editor = await editorOf("<p>First</p>");
  pastePlainly(editor, "\n \n");
  expect(editor.getHTML()).toBe("<p>First</p>");
});

it("puts a line pasted in the middle of a sentence in that sentence", async () => {
  const editor = await editorOf("<p>First</p>");
  editor.commands.setTextSelection(4);
  pastePlainly(editor, " and more");
  expect(editor.getHTML()).toBe("<p>Fir and morest</p>");
});

/** A right-click on the text, as the page sees it. */
const rightClick = (editor: Editor): MouseEvent => {
  const event = new MouseEvent("contextmenu", { bubbles: true, cancelable: true });
  editor.view.dom.dispatchEvent(event);
  return event;
};

it("offers the text's own menu when right-clicked, instead of the page's", async () => {
  const editor = await editorOf("<p>First</p>");
  const event = rightClick(editor);
  expect(event.defaultPrevented).toBe(true);
  expect(invoke).toHaveBeenCalledWith("editor_menu");
});

it("takes the focus on a right-click, so the menu's paste lands in the text", async () => {
  const editor = await editorOf("<p>First</p>");
  rightClick(editor);
  expect(document.activeElement).toBe(editor.view.dom);
});

it("leaves the browser's menu over a text that cannot be written in", async () => {
  const editor = await editorOf("<p>First</p>", true);
  const event = rightClick(editor);
  expect(event.defaultPrevented).toBe(false);
  expect(invoke).not.toHaveBeenCalled();
});

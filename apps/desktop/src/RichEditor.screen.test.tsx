// @vitest-environment jsdom
// A message quoted under a reply keeps its mark while the editor holds it.
import type { Editor } from "@tiptap/core";
import { cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { RichEditor } from "./RichEditor";

afterEach(cleanup);

const editorOf = async (initial: string): Promise<Editor> => {
  let found: Editor | undefined;
  render(
    <RichEditor
      initial={initial}
      onChange={() => {}}
      onSend={() => {}}
      onEditor={(editor) => {
        found = editor;
      }}
      disabled={false}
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

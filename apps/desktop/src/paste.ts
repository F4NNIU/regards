import type { Editor, JSONContent } from "@tiptap/core";
import { invoke } from "@tauri-apps/api/core";

/**
 * The composer's plain-text paste (⌘⇧V, Settings › Shortcuts › Writing): the
 * clipboard's text goes in as it reads, without what it came with — a page's
 * colours and links, a word processor's fonts — which is what the ordinary
 * paste would carry over.
 */

/**
 * A text as the editor's paragraphs. Its lines are kept: a newline inside a
 * run of text breaks the line, and a blank line starts a new paragraph, so
 * paragraphs stay apart as they were. Nothing is read as markup: `<b>` goes
 * in as those three characters, and an address stays plain text.
 */
export function plainBlocks(text: string): JSONContent[] {
  const lines = text.replace(/\r\n?/g, "\n").split("\n");
  // The line a copy leaves at the end is not a paragraph of its own.
  while (lines.length > 0 && lines[lines.length - 1].trim() === "") lines.pop();
  if (lines.length === 0) return [];

  const blocks: JSONContent[] = [];
  let content: JSONContent[] = [];
  const endParagraph = () => {
    blocks.push(content.length > 0 ? { type: "paragraph", content } : { type: "paragraph" });
    content = [];
  };
  for (const line of lines) {
    if (line.trim() === "") {
      // The first blank line ends the paragraph; the ones after it add nothing.
      if (content.length > 0 || blocks.length === 0) endParagraph();
      continue;
    }
    if (content.length > 0) content.push({ type: "hardBreak" });
    content.push({ type: "text", text: line });
  }
  if (content.length > 0) endParagraph();
  return blocks;
}

/** The text in the text, from where the cursor is (one step to undo). */
export function pastePlainly(editor: Editor, text: string): void {
  const blocks = plainBlocks(text);
  if (blocks.length === 0 || editor.isDestroyed || !editor.isEditable) return;
  const chain = editor.chain().focus();
  // One line goes in where the cursor is, even in the middle of a sentence;
  // a text with lines of its own gets paragraphs, which split the one it was
  // pasted into as any paragraph would.
  const only = blocks.length === 1 ? (blocks[0].content ?? []) : [];
  if (only.length > 0 && only.every((node) => node.type === "text")) {
    // Inserted as a text node: the editor puts it where the cursor is, keeping
    // the marks around it, rather than as a paragraph of its own.
    chain.insertContent({ type: "text", text: only.map((node) => node.text ?? "").join("") }).run();
    return;
  }
  chain.insertContent(blocks).run();
}

/**
 * The clipboard's text, or null when it holds none (a picture, a file) or it
 * cannot be read. Read from Rust (clipboard.rs): a key press gives the page no
 * clipboard data of its own, and a paste is only what the system starts.
 */
async function clipboardText(): Promise<string | null> {
  try {
    return await invoke<string | null>("clipboard_text");
  } catch {
    return null;
  }
}

/** ⌘⇧V: what the clipboard holds as text, in as plain text. */
export async function pasteFromClipboard(editor: Editor): Promise<void> {
  const text = await clipboardText();
  if (text !== null) pastePlainly(editor, text);
}

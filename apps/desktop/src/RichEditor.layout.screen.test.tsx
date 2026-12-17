// @vitest-environment jsdom
// A laid-out signature (mailLayout.ts) goes through the editor unchanged:
// its table without lines, its cells' widths, padding and lines, its round
// picture and its link colour come out as they went in.
import type { Editor } from "@tiptap/core";
import { cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(() => Promise.resolve(() => {})) }));
const { RichEditor } = await import("./RichEditor");
const { stylesForEditor, stylesForMail } = await import("./images");

beforeEach(() => {
  // ProseMirror measures where the cursor is; jsdom draws nothing.
  document.elementFromPoint ??= () => null;
  Range.prototype.getClientRects ??= () => [] as unknown as DOMRectList;
  Range.prototype.getBoundingClientRect ??= () => new DOMRect();
});
afterEach(cleanup);

const SIGNATURE =
  '<table border="0" cellpadding="0" cellspacing="0" style="width: 480px; border-collapse: collapse"><tbody><tr>' +
  '<td style="width: 96px; vertical-align: top; padding: 0 16px 0 0; border-right: 2px solid #1d7a61">' +
  '<p><img src="data:image/png;base64,AAAA" alt="" width="80" height="80" style="border-radius: 50%; display: block"></p></td>' +
  '<td style="vertical-align: middle; padding-left: 16px">' +
  '<p><span style="color: #0b3d2e; font-size: 16px; letter-spacing: 0.5px; text-transform: uppercase">Sam Rivera</span></p>' +
  '<p><a href="https://lumen.example" style="color: #1d7a61; text-decoration: none">lumen.example</a></p>' +
  "</td></tr></tbody></table>";

describe("a laid-out signature in the editor", () => {
  it("comes out as it went in", async () => {
    let editor: Editor | null = null;
    render(
      <RichEditor
        initial={stylesForEditor(SIGNATURE)}
        onChange={() => {}}
        onSend={() => {}}
        onEditor={(ready) => {
          editor = ready;
        }}
        disabled={false}
        autofocus={false}
      />,
    );
    await waitFor(() => expect(editor).not.toBeNull());
    const mail = stylesForMail((editor as unknown as Editor).getHTML());
    for (const kept of [
      '<table border="0" cellpadding="0" cellspacing="0" style="border-collapse: collapse; width: 480px">',
      'style="width: 96px; vertical-align: top; padding: 0 16px 0 0; border-right: 2px solid #1d7a61"',
      'style="vertical-align: middle; padding: 0 0 0 16px"',
      'style="border-radius: 50%; display: block"',
      'style="color: #0b3d2e; font-size: 16px; letter-spacing: 0.5px; text-transform: uppercase"',
      'href="https://lumen.example" style="color: #1d7a61; text-decoration: none"',
      '<p style="margin: 0"><a ',
    ]) {
      expect(mail).toContain(kept);
    }
    expect(mail).not.toContain("data-");
  });
});

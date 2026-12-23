// @vitest-environment jsdom
// An input method's keys belong to the input method, not to the editor:
// committing `wen` must not split the paragraph, and cancelling `w` with
// Backspace must not join the paragraph above.
import type { Editor } from "@tiptap/core";
import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(() => Promise.resolve(() => {})) }));
const { RichEditor } = await import("./RichEditor");

beforeEach(() => {
  document.elementFromPoint ??= () => null;
  Range.prototype.getClientRects ??= () => [] as unknown as DOMRectList;
  Range.prototype.getBoundingClientRect ??= () => new DOMRect();
});
afterEach(cleanup);

const editing = () => {
  const onChange = vi.fn();
  const { container } = render(
    <RichEditor initial="<p>Hello</p>" onChange={onChange} onSend={() => {}} disabled={false} autofocus={false} />,
  );
  return { body: container.querySelector(".compose-body") as HTMLElement, onChange };
};

describe("an input method's Enter in the message body", () => {
  it("does not split the paragraph on the committing Enter (keyCode 229)", () => {
    const { body, onChange } = editing();
    fireEvent.keyDown(body, { key: "Enter", keyCode: 229 });
    expect(onChange).not.toHaveBeenCalled();
  });

  it("does not split the paragraph while a composition is still on", () => {
    const { body, onChange } = editing();
    fireEvent.keyDown(body, { key: "Enter", isComposing: true });
    expect(onChange).not.toHaveBeenCalled();
  });

  it("still splits the paragraph on a plain Enter", () => {
    const { body, onChange } = editing();
    fireEvent.keyDown(body, { key: "Enter" });
    expect(onChange.mock.lastCall?.[0]).toContain("<p></p>");
  });
});

const editingAfterBreak = (initial = "<p>小王，你好，</p><p></p>") => {
  const onChange = vi.fn();
  let editor: Editor | undefined;
  const { container } = render(
    <RichEditor
      initial={initial}
      onChange={onChange}
      onSend={() => {}}
      onEditor={(e) => {
        editor = e;
      }}
      disabled={false}
      autofocus={false}
    />,
  );
  editor?.commands.focus("end");
  return { body: container.querySelector(".compose-body") as HTMLElement, onChange };
};

describe("an input method's cancelled Backspace in the message body", () => {
  it("does not join the paragraph above on the Backspace that cancelled a composition", () => {
    const { body, onChange } = editingAfterBreak();
    fireEvent.compositionStart(body, { data: "" });
    fireEvent.compositionUpdate(body, { data: "w" });
    fireEvent.compositionEnd(body, { data: "" });
    fireEvent.keyDown(body, { key: "Backspace", keyCode: 8 });
    expect(onChange).not.toHaveBeenCalled();
    expect(body.innerHTML).toContain('<p><br class="ProseMirror-trailingBreak"></p>');
  });

  it("ignores the Backspace right after an empty compositionend (WebKit's ordering)", () => {
    const { body, onChange } = editingAfterBreak();
    fireEvent.compositionEnd(body, { data: "" });
    fireEvent.keyDown(body, { key: "Backspace", keyCode: 8 });
    expect(onChange).not.toHaveBeenCalled();
    expect(body.innerHTML).toContain('<p><br class="ProseMirror-trailingBreak"></p>');
  });

  it("still joins the paragraph above after a composition that committed text", () => {
    const { body, onChange } = editingAfterBreak();
    fireEvent.compositionEnd(body, { data: "文" });
    fireEvent.keyDown(body, { key: "Backspace", keyCode: 8 });
    expect(onChange.mock.lastCall?.[0]).not.toContain("<p></p>");
    expect(onChange.mock.lastCall?.[0]).toContain("小王，你好，");
  });

  it("still joins the paragraph above on a plain Backspace", () => {
    const { body, onChange } = editingAfterBreak();
    fireEvent.keyDown(body, { key: "Backspace", keyCode: 8 });
    expect(onChange.mock.lastCall?.[0]).not.toContain("<p></p>");
    expect(onChange.mock.lastCall?.[0]).toContain("小王，你好，");
  });
});

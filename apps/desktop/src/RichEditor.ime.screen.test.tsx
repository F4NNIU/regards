// @vitest-environment jsdom
// An input method's committing Enter belongs to the input method, not to the
// editor: committing `wen` must not also split the message into paragraphs.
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

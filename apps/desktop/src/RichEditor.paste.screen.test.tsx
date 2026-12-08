// @vitest-environment jsdom
// Cmd/Ctrl+Shift+V pastes as plain text (#349). Where the system pastes on
// those keys, the editor already keeps only the text; where it does not
// (macOS), the editor reads the clipboard's text and pastes that.
import { act, cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(() => Promise.resolve(() => {})) }));
const { RichEditor, PLAIN_PASTE_WAIT_MS } = await import("./RichEditor");

const readText = vi.fn<() => Promise<string>>();

beforeEach(() => {
  readText.mockReset();
  readText.mockResolvedValue("Copied words");
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { readText } });
  // ProseMirror measures where the cursor is; jsdom draws nothing.
  document.elementFromPoint ??= () => null;
  Range.prototype.getClientRects ??= () => [] as unknown as DOMRectList;
  Range.prototype.getBoundingClientRect ??= () => new DOMRect();
  // The editor pastes text through a ClipboardEvent of its own; jsdom has none.
  globalThis.ClipboardEvent ??= class extends Event {
    clipboardData = null;
  } as unknown as typeof ClipboardEvent;
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const editing = () => {
  const onChange = vi.fn();
  const { container } = render(
    <RichEditor initial="<p>Hello</p>" onChange={onChange} onSend={() => {}} disabled={false} autofocus={false} />,
  );
  const body = container.querySelector(".compose-body") as HTMLElement;
  return { body, onChange };
};

const plainPasteKeys = { key: "V", code: "KeyV", ctrlKey: true, shiftKey: true };

describe("pasting as plain text", () => {
  it("reads the clipboard's text when the system does not paste", async () => {
    vi.useFakeTimers();
    const { body, onChange } = editing();
    fireEvent.keyDown(body, plainPasteKeys);
    expect(readText).not.toHaveBeenCalled();
    await act(async () => {
      vi.advanceTimersByTime(PLAIN_PASTE_WAIT_MS);
    });
    expect(readText).toHaveBeenCalledTimes(1);
    await act(async () => {
      await Promise.resolve();
    });
    expect(onChange).toHaveBeenCalled();
    expect(onChange.mock.lastCall?.[0]).toContain("Copied words");
  });

  it("leaves it to the system's own paste when one comes", async () => {
    vi.useFakeTimers();
    const { body } = editing();
    fireEvent.keyDown(body, plainPasteKeys);
    fireEvent.paste(body, { clipboardData: { files: [], getData: () => "", types: [] } });
    await act(async () => {
      vi.advanceTimersByTime(PLAIN_PASTE_WAIT_MS * 2);
    });
    expect(readText).not.toHaveBeenCalled();
  });

  it("pastes once when the system's own paste comes while the clipboard is read", async () => {
    vi.useFakeTimers();
    let answer: (text: string) => void = () => {};
    readText.mockImplementation(() => new Promise((resolve) => (answer = resolve)));
    const { body, onChange } = editing();
    fireEvent.keyDown(body, plainPasteKeys);
    await act(async () => {
      vi.advanceTimersByTime(PLAIN_PASTE_WAIT_MS);
    });
    expect(readText).toHaveBeenCalledTimes(1);
    fireEvent.paste(body, { clipboardData: { files: [], getData: () => "", types: [] } });
    onChange.mockClear();
    await act(async () => {
      answer("Copied words");
      await Promise.resolve();
    });
    expect(onChange.mock.calls.some(([html]) => String(html).includes("Copied words"))).toBe(false);
  });

  it("is not what a plain Cmd/Ctrl+V does", async () => {
    vi.useFakeTimers();
    const { body } = editing();
    fireEvent.keyDown(body, { key: "v", code: "KeyV", ctrlKey: true });
    await act(async () => {
      vi.advanceTimersByTime(PLAIN_PASTE_WAIT_MS * 2);
    });
    expect(readText).not.toHaveBeenCalled();
  });
});

// @vitest-environment jsdom
// The list draws a row again only when something it shows changed: with
// thousands listed, moving the selection by one must not redraw them all.
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { type ComponentProps, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Action } from "./actions";
import type { ListItem } from "./mail";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(() => Promise.resolve(null)) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(() => Promise.resolve(() => {})) }));
const { MessageList } = await import("./MessageList");
const { getPrefs, setPrefs } = await import("./prefs");

Element.prototype.scrollIntoView ??= () => {};

type Props = ComponentProps<typeof MessageList>;
const COUNT = 50;
const message = (id: number) =>
  ({
    id,
    mailboxId: 1,
    accountId: "a1",
    role: "inbox",
    from: { name: `Sender ${id}`, address: `sender${id}@example.test` },
    to: [],
    subject: `Subject ${id}`,
    preview: "",
    received_at: Date.now() - id * 1000,
    listed_at: Date.now() - id * 1000,
    seen: true,
    snoozed_until: null,
    remind_at: null,
  }) as unknown as ListItem;
const items = Array.from({ length: COUNT }, (_, at) => message(at + 1));

/** Each row drawn asks for its own actions, once. */
let drawn: number[] = [];
const actionsFor = (list: ListItem[]): Action[] => {
  if (list.length === 1) drawn.push(list[0].id);
  return [];
};
const own = new Set<string>();
const opened = vi.fn();

let change: (next: Partial<Props>) => void;
function List() {
  const [more, setMore] = useState<Partial<Props>>({});
  const [picked, setPicked] = useState<ReadonlySet<number>>(new Set());
  change = (next) => setMore((now) => ({ ...now, ...next }));
  // As the main window gives them: some of these are new functions each time.
  const props = {
    title: "Inbox",
    onCompose: () => {},
    canCompose: true,
    feed: { items, more: false, loading: false, loadMore: () => {} },
    mode: "single",
    openId: null,
    picked,
    onOpen: (item: ListItem) => opened(item.id),
    onPick: setPicked,
    actionsFor,
    labelsOf: (item: ListItem) => (item.id === 1 ? [{ id: 9, name: "Work" }] : []),
    onPalette: () => {},
    empty: { title: "", body: "" },
    own,
    search: { query: null, onQuery: () => {}, scope: null, recents: [], onRemember: () => {}, onForget: () => {}, opened: [], onOpened: () => {}, top: [], server: { state: "idle", added: 0 } },
    ...more,
  } as unknown as Props;
  return <MessageList {...props} />;
}

beforeEach(() => {
  drawn = [];
  opened.mockClear();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

/** The rows drawn by `what`; the list itself asks for the first message's actions, for its shortcuts. */
const drawnBy = (what: () => void) => {
  drawn = [];
  act(what);
  return [...new Set(drawn)].filter((id) => id !== 1).sort((a, b) => a - b);
};

describe("a row of the list", () => {
  it("is not drawn again when nothing it shows changed", () => {
    render(<List />);
    expect(new Set(drawn).size).toBe(COUNT);
    expect(drawnBy(() => change({ subtitle: "3 unread" }))).toEqual([]);
  });

  it("is drawn again alone when it is selected", () => {
    render(<List />);
    expect(drawnBy(() => fireEvent.click(screen.getByText("Subject 7"), { ctrlKey: true }))).toEqual([7]);
    // And the next one adds to it: the row that stayed as it was knows of the first.
    expect(drawnBy(() => fireEvent.click(screen.getByText("Subject 9"), { ctrlKey: true }))).toEqual([9]);
    expect(document.querySelectorAll(".row.picked").length).toBe(2);
    // A range from there, on rows never drawn since the list opened.
    act(() => void fireEvent.click(screen.getByText("Subject 12"), { shiftKey: true }));
    expect(document.querySelectorAll(".row.picked").length).toBe(5);
  });

  it("is drawn again when its message, the settings or the day change", () => {
    render(<List />);
    const read = items.map((item) => (item.id === 5 ? { ...item, seen: false } : item));
    expect(drawnBy(() => change({ feed: { items: read, more: false, loading: false, loadMore: () => {} } as unknown as Props["feed"] }))).toEqual([5]);
    expect(drawnBy(() => setPrefs({ previewLines: getPrefs().previewLines === 1 ? 2 : 1 })).length).toBe(COUNT - 1);
    vi.useFakeTimers({ now: Date.now() + 24 * 3600_000, toFake: ["Date"] });
    expect(drawnBy(() => change({ subtitle: "the next day" })).length).toBe(COUNT - 1);
  });

  it("opens the message it shows", () => {
    render(<List />);
    act(() => void fireEvent.click(screen.getByText("Subject 3")));
    expect(opened).toHaveBeenCalledWith(3);
  });
});

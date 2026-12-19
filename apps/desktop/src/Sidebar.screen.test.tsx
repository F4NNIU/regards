// @vitest-environment jsdom
// The sidebar rendered: each account's folders, in the three ways Settings › Appearance offers.
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { AccountSummary, MailboxSummary } from "./accounts";
import type { AccountMail } from "./mail";
import type { MenuRequest } from "./Menu";
import type { SidebarChanges, SidebarPrefs } from "./sidebar-prefs";
import type { View } from "./views";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const { Sidebar } = await import("./Sidebar");
const { DEFAULT_PREFS, setPrefs } = await import("./prefs");

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  document.body.className = "";
  setPrefs({ sidebarAccounts: DEFAULT_PREFS.sidebarAccounts });
});

const box = (id: number, name: string, role: MailboxSummary["role"] = null, unread?: number): MailboxSummary => ({
  id,
  name,
  delimiter: "/",
  role,
  selectable: true,
  unread,
});

const account = (id: string, email: string, mailboxes: MailboxSummary[]): AccountMail => ({
  account: { id, display_name: id, email } as AccountSummary,
  mailboxes,
  sync: { running: false, last_success_at: 1, last_error: null, push_active: true },
  error: null,
});

// A new mailbox with only an inbox and Spam, and one with the usual folders and its own.
const small = account("small", "hello@example.org", [box(1, "INBOX", "inbox"), box(2, "Spam", "junk", 2)]);
const full = account("full", "work@example.org", [
  box(10, "INBOX", "inbox", 4),
  box(11, "Drafts", "drafts"),
  box(12, "Sent", "sent"),
  box(13, "Trash", "trash"),
  box(14, "Clients"),
  box(15, "Clients/Schools"),
]);

function show(prefs: Partial<SidebarPrefs> = {}, onReorderAccounts?: (ids: string[]) => void) {
  const onView = vi.fn<(view: View) => void>();
  const changes = {
    star: vi.fn(),
    unstar: vi.fn(),
    visit: vi.fn(),
    forget: vi.fn(),
    clearRecents: vi.fn(),
    hide: vi.fn(),
    show: vi.fn(),
    arrange: vi.fn(),
    fold: vi.fn(),
    choose: vi.fn(),
  } satisfies SidebarChanges;
  const onNewFolder = vi.fn();
  const onMenu = vi.fn<(request: MenuRequest) => void>();
  const onCopyAddress = vi.fn<(address: string) => void>();
  const onSettings = vi.fn();
  render(
    <Sidebar
      mail={{ state: "ready", accounts: [small, full] }}
      outbox={[]}
      view={{ kind: "role", role: "inbox" }}
      onView={onView}
      expanded
      locked
      onToggleLock={vi.fn()}
      onExpand={vi.fn()}
      onSettings={onSettings}
      onSync={vi.fn()}
      syncing={false}
      syncProblem={null}
      prefs={{ starred: [], recents: [], hidden: [], order: [], folded: [], account: null, ...prefs }}
      changes={changes}
      onMenu={onMenu}
      onDrop={vi.fn()}
      onNewFolder={onNewFolder}
      onAddAccount={vi.fn()}
      onCopyAddress={onCopyAddress}
      onReorderAccounts={onReorderAccounts}
    />,
  );
  return { onView, changes, onNewFolder, onMenu, onCopyAddress, onSettings };
}

/** The menu a right-click on `target` asked for. */
function rightClick(target: Element, onMenu: { mock: { calls: [MenuRequest][] } }): MenuRequest {
  fireEvent.contextMenu(target);
  const request = onMenu.mock.calls.at(-1)?.[0];
  if (!request) throw new Error("no menu");
  return request;
}

const entry = (request: MenuRequest, label: string) => {
  const found = request.entries.find((one) => one !== "separator" && one.label === label);
  if (!found || found === "separator") throw new Error(`no “${label}”`);
  return found;
};

describe("an account's menu", () => {
  it("heads with the whole address, copies it, and makes a folder in that account", () => {
    const { onMenu, onCopyAddress, onNewFolder, onSettings } = show();
    const request = rightClick(screen.getByTitle("work@example.org"), onMenu);
    expect(request.title).toBe("work@example.org");
    expect(request.entries.map((one) => (one === "separator" ? "—" : one.label))).toEqual(["Copy address", "New folder…", "—", "Account settings…"]);
    entry(request, "Copy address").onSelect();
    expect(onCopyAddress).toHaveBeenCalledWith("work@example.org");
    entry(request, "New folder…").onSelect();
    expect(onNewFolder).toHaveBeenCalledWith("full");
    entry(request, "Account settings…").onSelect();
    expect(onSettings).toHaveBeenCalledTimes(1);
  });

  it("copies the address with Ctrl+C on the account's row, and nothing with C alone", () => {
    const { onCopyAddress } = show();
    const row = screen.getByTitle("hello@example.org");
    fireEvent.keyDown(row, { key: "c" });
    expect(onCopyAddress).not.toHaveBeenCalled();
    fireEvent.keyDown(row, { key: "c", ctrlKey: true });
    expect(onCopyAddress).toHaveBeenCalledWith("hello@example.org");
  });

  it("opens on the account's picture at the top, one account at a time", () => {
    setPrefs({ sidebarAccounts: "switcher" });
    const { onMenu } = show();
    expect(rightClick(screen.getByRole("button", { name: "hello@example.org" }), onMenu).title).toBe("hello@example.org");
  });

  it("opens on the account under the inbox", () => {
    setPrefs({ sidebarAccounts: "inbox" });
    const { onMenu } = show();
    fireEvent.click(screen.getAllByRole("button", { name: "Show accounts" })[0]);
    const row = screen.getByText("work@example.org").closest("button");
    if (!row) throw new Error("no row");
    expect(rightClick(row, onMenu).title).toBe("work@example.org");
  });
});

describe("a list of accounts (the default)", () => {
  it("shows every account with all its folders, its drafts aside", () => {
    const { onView } = show();
    for (const name of ["hello@example.org", "Junk", "work@example.org", "Clients", "Schools", "Add an account…"]) {
      expect(screen.getByText(name)).toBeTruthy();
    }
    // What is being written is in the one Drafts row.
    expect(screen.getAllByText("Drafts")).toHaveLength(1);
    // No chevrons on Inbox, Sent and Trash: the list of accounts stands in for them.
    expect(screen.queryByRole("button", { name: "Show accounts" })).toBeNull();

    fireEvent.click(screen.getByText("Clients"));
    expect(onView).toHaveBeenCalledWith({ kind: "mailbox", mailboxId: 14, accountId: "full" });
  });

  it("folds an account away, then says its unread mail on its row", () => {
    const { changes } = show({ folded: ["full"] });
    expect(screen.queryByText("Clients")).toBeNull();
    const row = screen.getByTitle("work@example.org");
    expect(within(row).getByText("4")).toBeTruthy();
    fireEvent.click(row);
    expect(changes.fold).toHaveBeenCalledWith("full", false);
  });

  it("adds a folder to an account from its row", () => {
    const { onNewFolder } = show();
    fireEvent.click(screen.getByRole("button", { name: "New folder in hello@example.org" }));
    expect(onNewFolder).toHaveBeenCalledWith("small");
  });
});

describe("one account at a time", () => {
  it("shows the folders of the account chosen at the top, and no other's", () => {
    setPrefs({ sidebarAccounts: "switcher" });
    const { changes, onView } = show({ account: "small" });
    expect(screen.getByRole("button", { name: "hello@example.org" }).getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByText("Junk")).toBeTruthy();
    expect(screen.queryByText("Clients")).toBeNull();
    expect(screen.queryByText("Sent")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "work@example.org" }));
    expect(changes.choose).toHaveBeenCalledWith("full");
    expect(onView).toHaveBeenCalledWith({ kind: "mailbox", mailboxId: 10, accountId: "full" });
  });

  it("shows all accounts together until one is chosen", () => {
    setPrefs({ sidebarAccounts: "switcher" });
    show();
    expect(screen.getByRole("button", { name: "All accounts" }).getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByText("Sent")).toBeTruthy();
    expect(screen.queryByText("Clients")).toBeNull();
  });
});

describe("under the inbox", () => {
  it("opens each account onto its other folders", () => {
    setPrefs({ sidebarAccounts: "inbox" });
    show();
    expect(screen.queryByText("Clients")).toBeNull();
    fireEvent.click(screen.getAllByRole("button", { name: "Show accounts" })[0]);
    expect(screen.getByText("Clients")).toBeTruthy();
    expect(screen.getByText("Junk")).toBeTruthy();
  });
});

type Place = { left: number; top: number; right: number; bottom: number };

/** Lay each account's rows out here: jsdom lays out nothing. */
function layOut(places: Record<string, Place>) {
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    const id = this.getAttribute("data-account-id");
    const place = (id && places[id]) || { left: 0, top: 0, right: 0, bottom: 0 };
    return { ...place, width: place.right - place.left, height: place.bottom - place.top, x: place.left, y: place.top, toJSON: () => ({}) } as DOMRect;
  });
}

const pointer = (type: string, x: number, y: number, buttons: number) =>
  new PointerEvent(type, { clientX: x, clientY: y, pointerId: 1, isPrimary: true, buttons, bubbles: true, cancelable: true });

/** Press `handle`, move past the 5px a click allows, then on to (x, y). */
function carry(handle: Element, x: number, y: number) {
  fireEvent.pointerDown(handle, { button: 0, buttons: 1, isPrimary: true, pointerId: 1, clientX: 10, clientY: 10 });
  act(() => {
    window.dispatchEvent(pointer("pointermove", 10, 30, 1));
    window.dispatchEvent(pointer("pointermove", x, y, 1));
  });
}
/** The place under the pointer is found in the next frame. */
const frame = () => act(() => new Promise<void>((resolve) => requestAnimationFrame(() => resolve())));
const letGo = (x: number, y: number) => act(() => void window.dispatchEvent(pointer("pointerup", x, y, 0)));

describe("the order of the accounts", () => {
  it("moves an account up or down from its menu, not past either end", () => {
    const onReorderAccounts = vi.fn();
    const { onMenu } = show({}, onReorderAccounts);
    const request = rightClick(screen.getByTitle("hello@example.org"), onMenu);
    expect(request.entries.map((one) => (one === "separator" ? "—" : one.label))).toEqual([
      "Copy address",
      "New folder…",
      "—",
      "Move up",
      "Move down",
      "—",
      "Account settings…",
    ]);
    expect(entry(request, "Move up").disabled).toBe(true);
    entry(request, "Move down").onSelect();
    expect(onReorderAccounts).toHaveBeenCalledWith(["full", "small"]);
  });

  it("drags an account below another in the list of accounts, its folders with it", async () => {
    const onReorderAccounts = vi.fn();
    const { changes } = show({}, onReorderAccounts);
    layOut({ small: { left: 0, top: 0, right: 200, bottom: 60 }, full: { left: 0, top: 70, right: 200, bottom: 200 } });
    const head = screen.getByTitle("hello@example.org");
    carry(head, 100, 190);
    expect(document.querySelector(".account-ghost.row > .avatar")).not.toBeNull();
    expect(document.querySelector(".account-ghost.row > :not(.avatar)")?.textContent).toBe("hello@example.org");
    expect(head.classList.contains("carried")).toBe(true);
    await frame();
    expect(document.querySelector<HTMLElement>(".account-drop-line")?.hidden).toBe(false);
    letGo(100, 190);
    expect(onReorderAccounts).toHaveBeenCalledWith(["full", "small"]);
    expect(document.querySelector(".account-ghost")).toBeNull();
    expect(document.querySelector(".account-drop-line")).toBeNull();
    expect(document.body.classList.contains("dragging-account")).toBe(false);
    // Let go over the account it was picked up from: no click opens it.
    fireEvent.click(head);
    expect(changes.fold).not.toHaveBeenCalled();
  });

  it("moves nothing let go where the account already is, or far from the accounts", async () => {
    const onReorderAccounts = vi.fn();
    show({}, onReorderAccounts);
    layOut({ small: { left: 0, top: 0, right: 200, bottom: 60 }, full: { left: 0, top: 70, right: 200, bottom: 200 } });
    const head = screen.getByTitle("hello@example.org");
    carry(head, 100, 40);
    await frame();
    expect(document.querySelector<HTMLElement>(".account-drop-line")?.hidden).toBe(true);
    letGo(100, 40);
    carry(head, 600, 190);
    letGo(600, 190);
    expect(onReorderAccounts).not.toHaveBeenCalled();
  });

  it("is called off by Escape, and the button let go after it clicks nothing", () => {
    const onReorderAccounts = vi.fn();
    const { changes } = show({}, onReorderAccounts);
    layOut({ small: { left: 0, top: 0, right: 200, bottom: 60 }, full: { left: 0, top: 70, right: 200, bottom: 200 } });
    const head = screen.getByTitle("hello@example.org");
    carry(head, 100, 190);
    act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    expect(document.querySelector(".account-ghost")).toBeNull();
    letGo(10, 10);
    fireEvent.click(head);
    expect(onReorderAccounts).not.toHaveBeenCalled();
    expect(changes.fold).not.toHaveBeenCalled();
  });

  it("still opens an account clicked once the drag is over", async () => {
    const { changes } = show({}, vi.fn());
    layOut({ small: { left: 0, top: 0, right: 200, bottom: 60 }, full: { left: 0, top: 70, right: 200, bottom: 200 } });
    const head = screen.getByTitle("hello@example.org");
    carry(head, 100, 190);
    letGo(100, 190);
    await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
    fireEvent.click(head);
    expect(changes.fold).toHaveBeenCalledWith("small", false);
  });

  it("drags a picture along the row, one account at a time", () => {
    setPrefs({ sidebarAccounts: "switcher" });
    const onReorderAccounts = vi.fn();
    show({}, onReorderAccounts);
    layOut({ small: { left: 40, top: 0, right: 66, bottom: 26 }, full: { left: 72, top: 0, right: 98, bottom: 26 } });
    carry(screen.getByRole("button", { name: "work@example.org" }), 45, 13);
    expect(document.querySelector(".account-ghost.picture")).not.toBeNull();
    letGo(45, 13);
    expect(onReorderAccounts).toHaveBeenCalledWith(["full", "small"]);
  });

  it("cannot be changed without somewhere to save it", () => {
    const { onMenu } = show();
    const request = rightClick(screen.getByTitle("hello@example.org"), onMenu);
    expect(request.entries.some((one) => one !== "separator" && one.label === "Move up")).toBe(false);
    expect(screen.getByTitle("hello@example.org").getAttribute("data-account-zone")).toBeNull();
  });
});

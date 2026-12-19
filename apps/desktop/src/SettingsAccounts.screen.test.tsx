// @vitest-environment jsdom
// Settings › Accounts rendered: the accounts put in another order, by dragging a card or from its ⋯ menu.
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AccountSummary } from "./accounts";
import type { AccountMail } from "./mail";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const { AccountsTab } = await import("./Settings");
const { forgetPendingOrder } = await import("./accountOrder");

const account = (id: string, email: string): AccountMail => ({
  account: { id, display_name: id, email, sign_in: "password", needs_sign_in: false } as AccountSummary,
  mailboxes: [],
  sync: { running: false, last_success_at: 1, last_error: null, push_active: true },
  error: null,
});
const ada = account("Ada", "ada@example.org");
const bob = account("Bob", "bob@example.org");

beforeEach(() => {
  invoke.mockImplementation(async (command: string) => (command === "account_reorder" ? [] : undefined));
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  invoke.mockReset();
  forgetPendingOrder();
  document.body.className = "";
});

function show(accounts: AccountMail[]) {
  render(<AccountsTab mail={{ state: "ready", accounts }} confirm={async () => false} />);
}

const card = (email: string) => {
  const found = screen.getByText(email).closest("li");
  if (!found) throw new Error(`no card for ${email}`);
  return found;
};
const openMenu = (name: string) => fireEvent.click(screen.getByRole("button", { name: `More actions for ${name}` }));

describe("the order of the accounts", () => {
  it("has nothing to move with one account", () => {
    show([ada]);
    expect(card("ada@example.org").querySelector(".account-grip")).toBeNull();
    openMenu("Ada");
    expect(screen.queryByRole("menuitem", { name: "Move up" })).toBeNull();
  });

  it("moves a card from its menu, not past either end, and lights it a moment", async () => {
    show([ada, bob]);
    expect(card("ada@example.org").querySelector(".account-grip")).not.toBeNull();
    openMenu("Ada");
    expect(screen.getByRole("menuitem", { name: "Move up" }).hasAttribute("disabled")).toBe(true);
    await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: "Move down" })));
    expect(invoke).toHaveBeenCalledWith("account_reorder", { ids: ["Bob", "Ada"] });
    expect(card("ada@example.org").classList.contains("lit")).toBe(true);
  });

  it("says why when the order cannot be saved", async () => {
    invoke.mockImplementation(async (command: string) => {
      if (command === "account_reorder") throw "The store is locked.";
    });
    show([ada, bob]);
    openMenu("Bob");
    await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: "Move up" })));
    expect(screen.getByRole("alert").textContent).toBe("The store is locked.");
  });

  it("drags a card below the next one", async () => {
    show([ada, bob]);
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
      const id = this.getAttribute("data-account-id");
      const top = id === "Ada" ? 0 : id === "Bob" ? 80 : 0;
      const height = id ? 70 : 0;
      return { left: 0, top, right: id ? 500 : 0, bottom: top + height, width: id ? 500 : 0, height, x: 0, y: top, toJSON: () => ({}) } as DOMRect;
    });
    fireEvent.pointerDown(card("ada@example.org"), { button: 0, buttons: 1, isPrimary: true, pointerId: 1, clientX: 100, clientY: 30 });
    const pointer = (type: string, y: number, buttons: number) =>
      new PointerEvent(type, { clientX: 100, clientY: y, pointerId: 1, isPrimary: true, buttons, bubbles: true, cancelable: true });
    act(() => {
      window.dispatchEvent(pointer("pointermove", 50, 1));
      window.dispatchEvent(pointer("pointermove", 140, 1));
    });
    expect(document.querySelector(".account-ghost.card > :not(.avatar)")?.textContent).toBe("Ada");
    expect(card("ada@example.org").classList.contains("carried")).toBe(true);
    await act(async () => void window.dispatchEvent(pointer("pointerup", 140, 0)));
    expect(invoke).toHaveBeenCalledWith("account_reorder", { ids: ["Bob", "Ada"] });
  });

  it("starts no drag from the card's buttons", () => {
    show([ada, bob]);
    fireEvent.pointerDown(screen.getAllByRole("button", { name: "Sync now" })[0], { button: 0, buttons: 1, isPrimary: true, pointerId: 1, clientX: 100, clientY: 30 });
    act(() => void window.dispatchEvent(new PointerEvent("pointermove", { clientX: 100, clientY: 90, pointerId: 1, buttons: 1 })));
    expect(document.querySelector(".account-ghost")).toBeNull();
  });
});

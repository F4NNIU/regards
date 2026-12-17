// @vitest-environment jsdom
// A menu rendered: a switch in it flips and the menu stays; any other pick closes it.
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const { Menu } = await import("./Menu");
const { snoozeAlert, timeOptionEntry } = await import("./snooze");

afterEach(cleanup);

describe("a switch in a menu", () => {
  it("flips when picked, and the menu stays open", () => {
    const onClose = vi.fn();
    const later = vi.fn();
    const alert = snoozeAlert();
    const show = vi.fn();
    const request = { anchor: { x: 0, y: 0 }, label: "Snooze until", entries: [{ label: "Later today", onSelect: later }, timeOptionEntry(alert, show)] };
    render(<Menu request={request} onClose={onClose} />);

    const toggle = screen.getByRole("menuitemcheckbox", { name: "Alert me when it comes back" });
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(toggle);
    expect(alert.on).toBe(false);
    expect(show).toHaveBeenCalledTimes(1);
    expect(onClose).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("menuitem", { name: "Later today" }));
    expect(later).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});

describe("a pop-up's title", () => {
  it("heads the entries as a line of its own, not an entry", () => {
    const request = { anchor: { x: 0, y: 0 }, label: "Account", title: "work@example.org", entries: [{ label: "Copy address", onSelect: vi.fn() }] };
    render(<Menu request={request} onClose={vi.fn()} />);
    expect(screen.getByText("work@example.org").className).toBe("menu-title");
    expect(screen.getAllByRole("menuitem").map((item) => item.textContent)).toEqual(["Copy address"]);
  });
});

describe("the palette's filter field and an input method (#355)", () => {
  // The highlighted entry is scrolled into view; jsdom draws nothing to scroll.
  Element.prototype.scrollIntoView ??= () => {};
  const palette = () => {
    const pick = vi.fn();
    const onClose = vi.fn();
    const request = {
      anchor: { x: 0, y: 0 },
      label: "Actions",
      variant: "palette" as const,
      filter: "Search actions",
      entries: [{ label: "New message", onSelect: pick }],
    };
    render(<Menu request={request} onClose={onClose} />);
    const field = screen.getByRole("combobox", { name: "Search actions" });
    fireEvent.change(field, { target: { value: "mess" } });
    return { field, pick, onClose };
  };

  it("leaves Enter to an input method still composing", () => {
    const { field, pick, onClose } = palette();
    fireEvent.keyDown(field, { key: "Enter", isComposing: true });
    expect(pick).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("leaves the committing Enter alone in WebKit too, where only its key code tells", () => {
    const { field, pick } = palette();
    fireEvent.keyDown(field, { key: "Enter", keyCode: 229 });
    expect(pick).not.toHaveBeenCalled();
  });

  it("leaves Escape to the input method, and the palette open", () => {
    const { field, onClose } = palette();
    fireEvent.keyDown(field, { key: "Escape", isComposing: true });
    expect(onClose).not.toHaveBeenCalled();
  });

  it("runs the highlighted action on Enter once the text is in", () => {
    const { field, pick } = palette();
    fireEvent.keyDown(field, { key: "Enter" });
    expect(pick).toHaveBeenCalledTimes(1);
  });
});

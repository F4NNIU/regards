// @vitest-environment jsdom
// A field's chips: picking one up past 5px, and moving one with the keyboard.
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const { AddressInput } = await import("./AddressInput");
type Field = "to" | "cc" | "bcc";
type Drag = { from: Field; identity: string };

const TWO = "Ada <ada@example.org>, Bob <bob@example.org>";

function Two({
  field = "to" as Field,
  movable = true,
  activeDrag = null as { drag: Drag; drop: { field: Field; index: number } | null } | null,
  onDragBegin = vi.fn(),
  onMove = vi.fn(),
}) {
  const [value, setValue] = useState(TWO);
  return (
    <AddressInput
      value={value}
      onChange={setValue}
      accountId={null}
      label="To"
      field={field}
      movable={movable}
      activeDrag={activeDrag}
      onDragBegin={onDragBegin}
      onMove={onMove}
    />
  );
}

const chipOf = (name: string) => screen.getByText(name).closest(".address-chip") as HTMLElement;
const hold = (target: Element, at = { x: 10, y: 10 }) =>
  fireEvent.pointerDown(target, { clientX: at.x, clientY: at.y, pointerId: 1, isPrimary: true, button: 0 });
const moveTo = (x: number, y: number) => {
  window.dispatchEvent(new PointerEvent("pointermove", { clientX: x, clientY: y, pointerId: 1, buttons: 1 }));
};
const letGo = () => {
  window.dispatchEvent(new PointerEvent("pointerup", { clientX: 0, clientY: 0, pointerId: 1 }));
};

afterEach(cleanup);

describe("picking a chip up", () => {
  it("takes more than 5px: below that it is still a click", () => {
    const onDragBegin = vi.fn();
    render(<Two onDragBegin={onDragBegin} />);
    hold(screen.getByText("Ada"));
    moveTo(12, 11);
    expect(onDragBegin).not.toHaveBeenCalled();
    moveTo(20, 20);
    expect(onDragBegin).toHaveBeenCalledTimes(1);
    expect(onDragBegin.mock.calls[0][0]).toEqual({ from: "to", identity: "ada@example.org" });
    expect(onDragBegin.mock.calls[0][1]).toBe(chipOf("Ada"));
    letGo();
  });

  it("is the × to remove, not to pick up", () => {
    const onDragBegin = vi.fn();
    const { container } = render(<Two onDragBegin={onDragBegin} />);
    hold(container.querySelector(".address-chip-remove") as Element);
    moveTo(40, 40);
    expect(onDragBegin).not.toHaveBeenCalled();
    letGo();
  });

  it("is the first button only", () => {
    const onDragBegin = vi.fn();
    render(<Two onDragBegin={onDragBegin} />);
    fireEvent.pointerDown(screen.getByText("Ada"), { clientX: 10, clientY: 10, pointerId: 1, isPrimary: true, button: 2 });
    moveTo(40, 40);
    expect(onDragBegin).not.toHaveBeenCalled();
    letGo();
  });

  it("does not start on a button that was let go outside the window", () => {
    const onDragBegin = vi.fn();
    render(<Two onDragBegin={onDragBegin} />);
    hold(screen.getByText("Ada"));
    // Released out there, no pointerup came: what moves now is the pointer.
    window.dispatchEvent(new PointerEvent("pointermove", { clientX: 40, clientY: 40, pointerId: 1, buttons: 0 }));
    expect(onDragBegin).not.toHaveBeenCalled();
    // And the wait is over: holding again is what starts the next drag.
    moveTo(80, 80);
    expect(onDragBegin).not.toHaveBeenCalled();
    letGo();
  });

  it("waits while the message is going", () => {
    const onDragBegin = vi.fn();
    render(<Two movable={false} onDragBegin={onDragBegin} />);
    hold(screen.getByText("Ada"));
    moveTo(40, 40);
    expect(onDragBegin).not.toHaveBeenCalled();
    letGo();
  });

  it("leaves the click and the double click alone", () => {
    const onDragBegin = vi.fn();
    render(<Two onDragBegin={onDragBegin} />);
    hold(screen.getByText("Ada"));
    letGo();
    // A double click still puts the chip back to be edited.
    fireEvent.doubleClick(screen.getByText("Ada"));
    expect((screen.getByRole("combobox") as HTMLInputElement).value).toBe("Ada <ada@example.org>");
  });
});

describe("moving a chip with the keyboard", () => {
  it("goes to the next field with Ctrl/Cmd+Right, and the one before with Left", () => {
    const onMove = vi.fn();
    render(<Two onMove={onMove} />);
    fireEvent.keyDown(screen.getByText("Ada"), { key: "ArrowRight", metaKey: true });
    expect(onMove).toHaveBeenLastCalledWith({ from: "to", identity: "ada@example.org" }, "cc");
    fireEvent.keyDown(screen.getByText("Bob"), { key: "ArrowLeft", ctrlKey: true });
    // To is the first: nothing before it.
    expect(onMove).toHaveBeenCalledTimes(1);
  });

  it("stops at Bcc", () => {
    const onMove = vi.fn();
    render(<Two field="bcc" onMove={onMove} />);
    fireEvent.keyDown(screen.getByText("Ada"), { key: "ArrowRight", metaKey: true });
    expect(onMove).not.toHaveBeenCalled();
  });

  it("still goes from chip to chip without the modifier", () => {
    render(<Two />);
    fireEvent.keyDown(screen.getByText("Ada"), { key: "ArrowRight" });
    expect(document.activeElement).toBe(screen.getByText("Bob"));
    fireEvent.keyDown(screen.getByText("Bob"), { key: "ArrowLeft" });
    expect(document.activeElement).toBe(screen.getByText("Ada"));
  });
});

describe("a drag on its way over a field", () => {
  const drag = { from: "to" as Field, identity: "ada@example.org" };

  it("dims the chip it holds, and shows where it would land", () => {
    render(<Two activeDrag={{ drag, drop: { field: "to", index: 1 } }} />);
    expect(chipOf("Ada").classList.contains("dragging")).toBe(true);
    expect(chipOf("Bob").classList.contains("drop-before")).toBe(true);
    expect(document.querySelector(".address-input")?.classList.contains("drop-target")).toBe(true);
  });

  it("shows the line past the last chip when it would go at the end", () => {
    render(<Two activeDrag={{ drag, drop: { field: "to", index: 2 } }} />);
    expect(chipOf("Bob").classList.contains("drop-after")).toBe(true);
    expect(chipOf("Bob").classList.contains("drop-before")).toBe(false);
  });

  it("marks nothing in the field it is not over", () => {
    render(<Two activeDrag={{ drag: { from: "cc", identity: "ada@example.org" }, drop: null }} />);
    expect(chipOf("Ada").classList.contains("dragging")).toBe(false);
    expect(document.querySelector(".address-input")?.classList.contains("drop-target")).toBe(false);
  });

  it("says who each chip is, and where it sits", () => {
    render(<Two />);
    expect(chipOf("Ada").dataset.chipIndex).toBe("0");
    expect(chipOf("Ada").dataset.recipientKey).toBe("ada@example.org");
    expect(chipOf("Bob").dataset.chipIndex).toBe("1");
  });
});

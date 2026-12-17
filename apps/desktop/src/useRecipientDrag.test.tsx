// @vitest-environment jsdom
// The drag's session, as a component uses it: a copy of the chip in the page,
// and nothing left behind when the drag ends or the composer goes away.
import { act, cleanup, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const { useRecipientDrag } = await import("./useRecipientDrag");
type Api = ReturnType<typeof useRecipientDrag>;

let api: Api | null = null;

function Harness({ movable = true, onDrop }: { movable?: boolean; onDrop: () => void }) {
  api = useRecipientDrag({ movable, onDrop });
  return <span className="address-chip">Ada</span>;
}

function pointer(x: number, y: number): PointerEvent {
  return new PointerEvent("pointerdown", { clientX: x, clientY: y, pointerId: 1, isPrimary: true, button: 0 });
}

/** Pick the chip up as the composer would: 10px in, holding it a little off its corner. */
function pickUp(chip: HTMLElement) {
  const at = pointer(10, 10);
  act(() => api?.begin({ from: "to", identity: "ada@example.org" }, chip, at));
}

beforeEach(() => {
  // Nothing is under the pointer in a page laid out by nothing.
  (document as unknown as { elementsFromPoint: () => Element[] }).elementsFromPoint = () => [];
});
afterEach(() => {
  cleanup();
  api = null;
  document.body.innerHTML = "";
  document.body.className = "";
});

describe("picking a chip up", () => {
  it("puts a copy of it in the page, where the pointer holds it", () => {
    const { container } = render(<Harness onDrop={() => {}} />);
    const chip = container.querySelector(".address-chip") as HTMLElement;
    pickUp(chip);

    const ghost = document.querySelector<HTMLElement>(".ghost");
    expect(ghost).not.toBeNull();
    expect(ghost?.getAttribute("data-drag-ghost")).toBe("");
    expect(ghost?.getAttribute("aria-hidden")).toBe("true");
    expect(ghost?.style.transform).toBe("translate3d(0px, 0px, 0px)");
    expect(document.body.classList.contains("dragging-recipient")).toBe(true);
    expect(api?.active?.drag).toEqual({ from: "to", identity: "ada@example.org" });
  });

  it("leaves the × behind: the copy is not a control", () => {
    const { container } = render(
      <div>
        <Harness onDrop={() => {}} />
        <span className="address-chip" id="with-cross">
          Ada<button type="button" className="address-chip-remove" />
        </span>
      </div>,
    );
    const chip = container.querySelector("#with-cross") as HTMLElement;
    pickUp(chip);
    expect(document.querySelector(".ghost .address-chip-remove")).toBeNull();
    expect(chip.querySelector(".address-chip-remove")).not.toBeNull();
  });

  it("does not start while the message is going", () => {
    const { container } = render(<Harness movable={false} onDrop={() => {}} />);
    pickUp(container.querySelector(".address-chip") as HTMLElement);
    expect(document.querySelector(".ghost")).toBeNull();
    expect(api?.active).toBeNull();
  });
});

describe("the end of a drag", () => {
  it("takes the copy, the class and the listeners away", () => {
    const { container } = render(<Harness onDrop={() => {}} />);
    pickUp(container.querySelector(".address-chip") as HTMLElement);
    act(() => {
      window.dispatchEvent(new PointerEvent("pointerup", { pointerId: 1 }));
    });

    expect(document.querySelector(".ghost")).toBeNull();
    expect(document.body.classList.contains("dragging-recipient")).toBe(false);
    expect(api?.active).toBeNull();
  });

  it("takes them away when the composer goes mid-drag", () => {
    const view = render(<Harness onDrop={() => {}} />);
    pickUp(view.container.querySelector(".address-chip") as HTMLElement);
    view.unmount();
    expect(document.querySelector(".ghost")).toBeNull();
    expect(document.body.classList.contains("dragging-recipient")).toBe(false);
  });
});

// @vitest-environment jsdom
// Finding the field and the place under the pointer, and the drag that follows it.
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const { RECIPIENT_FIELD_ATTR, dropIndexAt, fieldAt, recipientDragSession, sameDrop } = await import("./recipientDrag");
type Session = Awaited<ReturnType<typeof recipientDragSession>>;

const box = (left: number, top: number, width = 50, height = 24) =>
  ({ left, top, width, height, right: left + width, bottom: top + height, x: left, y: top, toJSON: () => ({}) }) as DOMRect;

/** A field with chips at these places (left, top), in this order. */
function field(name: string, places: [number, number][]) {
  const root = document.createElement("span");
  root.setAttribute(RECIPIENT_FIELD_ATTR, name);
  document.body.appendChild(root);
  places.forEach(([left, top], at) => {
    const chip = document.createElement("span");
    chip.setAttribute("data-chip-index", String(at));
    chip.getBoundingClientRect = () => box(left, top);
    root.appendChild(chip);
  });
  return root;
}

function pointer(type: string, x: number, y: number, id = 1): PointerEvent {
  const event = new MouseEvent(type, { clientX: x, clientY: y, bubbles: true, cancelable: true });
  Object.defineProperty(event, "pointerId", { value: id });
  return event as unknown as PointerEvent;
}

/** Frames that run when told to, as the browser's do — or never, as WebKit's may. */
function frames() {
  const due = new Map<number, FrameRequestCallback>();
  let last = 0;
  return {
    raf: (callback: FrameRequestCallback) => {
      due.set(++last, callback);
      return last;
    },
    caf: (frame: number) => {
      due.delete(frame);
    },
    run: () => {
      const now = [...due.values()];
      due.clear();
      for (const callback of now) callback(0);
    },
    waiting: () => due.size,
  };
}

const running: Session[] = [];

function drag(targetAt: (x: number, y: number) => { field: "to" | "cc" | "bcc"; index: number } | null = () => ({ field: "cc", index: 0 })) {
  const ghost = document.createElement("span");
  document.body.appendChild(ghost);
  const calls = { targets: [] as unknown[], drops: [] as unknown[], ends: 0 };
  const clock = frames();
  const session = recipientDragSession({
    pointerId: 1,
    start: pointer("pointerdown", 100, 50),
    ghost,
    grab: { dx: 10, dy: 5 },
    targetAt,
    onTarget: (drop) => calls.targets.push(drop),
    onDrop: (drop) => calls.drops.push(drop),
    onEnd: () => {
      calls.ends += 1;
    },
    raf: clock.raf,
    caf: clock.caf,
  });
  running.push(session);
  return { ghost, calls, clock, session };
}

afterEach(() => {
  for (const session of running.splice(0)) session.dispose();
  document.body.innerHTML = "";
  document.body.className = "";
});

describe("the place among a field's chips", () => {
  it("is before the chip whose middle the pointer is left of", () => {
    const to = field("to", [[0, 0], [60, 0], [120, 0]]);
    expect(dropIndexAt(to, 10, 10)).toBe(0);
    expect(dropIndexAt(to, 30, 10)).toBe(1);
    expect(dropIndexAt(to, 100, 10)).toBe(2);
    expect(dropIndexAt(to, 400, 10)).toBe(3);
  });

  it("follows the line the pointer is nearest, chips wrap", () => {
    const to = field("to", [[0, 0], [60, 0], [0, 30], [60, 30]]);
    expect(dropIndexAt(to, 10, 35)).toBe(2);
    expect(dropIndexAt(to, 400, 40)).toBe(4);
    // In the gap between the two lines, the nearer one wins.
    expect(dropIndexAt(to, 10, 26)).toBe(0);
  });

  it("is the start of an empty field", () => {
    expect(dropIndexAt(field("cc", []), 300, 300)).toBe(0);
  });

  it("tells one place from another", () => {
    expect(sameDrop(null, null)).toBe(true);
    expect(sameDrop({ field: "cc", index: 1 }, { field: "cc", index: 1 })).toBe(true);
    expect(sameDrop({ field: "cc", index: 1 }, { field: "cc", index: 2 })).toBe(false);
    expect(sameDrop({ field: "cc", index: 1 }, { field: "bcc", index: 1 })).toBe(false);
    expect(sameDrop(null, { field: "cc", index: 0 })).toBe(false);
  });
});

describe("the field under the pointer", () => {
  it("is the one the chip, or the label beside it, belongs to", () => {
    const to = field("to", [[0, 0]]);
    (document as unknown as { elementsFromPoint: () => Element[] }).elementsFromPoint = () => [to, to.firstElementChild as Element];
    expect(fieldAt(10, 10)).toEqual({ root: to, field: "to" });
  });

  it("is found past the shadow that follows the pointer", () => {
    const cc = field("cc", [[0, 0]]);
    const ghost = document.createElement("span");
    ghost.setAttribute("data-drag-ghost", "");
    (document as unknown as { elementsFromPoint: () => Element[] }).elementsFromPoint = () => [ghost, cc];
    expect(fieldAt(10, 10)?.field).toBe("cc");
  });

  it("is none outside the fields", () => {
    (document as unknown as { elementsFromPoint: () => Element[] }).elementsFromPoint = () => [];
    expect(fieldAt(10, 10)).toBeNull();
  });
});

describe("a drag", () => {
  it("moves the shadow as the pointer moves, without waiting for a frame", () => {
    const { ghost, clock } = drag();
    window.dispatchEvent(pointer("pointermove", 140, 80));
    expect(ghost.style.transform).toBe("translate3d(130px, 75px, 0px)");
    // The frame the drag began with is still the only one asked for.
    expect(clock.waiting()).toBe(1);
  });

  it("finds the place in a frame, and says so once", () => {
    const { calls, clock } = drag();
    clock.run();
    expect(calls.targets).toEqual([{ field: "cc", index: 0 }]);
  });

  it("drops where the pointer is, even let go between two frames", () => {
    const { calls } = drag((x) => (x > 120 ? { field: "bcc", index: 2 } : { field: "cc", index: 0 }));
    window.dispatchEvent(pointer("pointermove", 140, 80));
    // No frame has run: the first one the drag began with is still waiting.
    window.dispatchEvent(pointer("pointerup", 140, 80));
    expect(calls.drops).toEqual([{ field: "bcc", index: 2 }]);
    expect(calls.ends).toBe(1);
  });

  it("drops nothing when the place is no field", () => {
    const { calls, clock } = drag(() => null);
    clock.run();
    window.dispatchEvent(pointer("pointerup", 140, 80));
    expect(calls.drops).toEqual([]);
    expect(calls.ends).toBe(1);
  });

  it("drops nothing when the system takes the gesture away", () => {
    const { calls, ghost } = drag();
    window.dispatchEvent(pointer("pointermove", 140, 80));
    window.dispatchEvent(pointer("pointercancel", 140, 80));
    expect(calls.drops).toEqual([]);
    expect(calls.ends).toBe(1);
    expect(ghost.isConnected).toBe(false);
    expect(document.body.classList.contains("dragging-recipient")).toBe(false);
  });

  it("ends when the window goes away under the pointer", () => {
    const { calls } = drag();
    window.dispatchEvent(new Event("blur"));
    expect(calls.ends).toBe(1);
    expect(calls.drops).toEqual([]);
  });

  it("is called off by Escape, which goes no further", () => {
    const { calls } = drag();
    const inner = document.createElement("input");
    document.body.appendChild(inner);
    const heard = vi.fn();
    inner.addEventListener("keydown", heard);
    const composer = vi.fn((event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      heard(event.key);
    });
    window.addEventListener("keydown", composer);

    const escape = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
    inner.dispatchEvent(escape);

    expect(calls.drops).toEqual([]);
    expect(calls.ends).toBe(1);
    // The window is not closed, and nothing else acts on the key.
    expect(escape.defaultPrevented).toBe(true);
    expect(heard).not.toHaveBeenCalled();
    window.removeEventListener("keydown", composer);
  });

  it("lets go of a pointer that is not the one it holds", () => {
    const { ghost, calls } = drag();
    window.dispatchEvent(pointer("pointermove", 140, 80, 2));
    expect(ghost.style.transform).toBe("");
    window.dispatchEvent(pointer("pointerup", 140, 80, 2));
    expect(calls.ends).toBe(0);
  });

  it("ends once, however often it is called off", () => {
    const { calls, session } = drag();
    session.dispose();
    session.dispose();
    window.dispatchEvent(pointer("pointerup", 140, 80));
    expect(calls.ends).toBe(1);
    expect(calls.drops).toEqual([]);
  });
});

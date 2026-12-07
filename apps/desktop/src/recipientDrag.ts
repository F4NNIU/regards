import type { RecipientField } from "./recipientMoves";

/** The attribute a field's chips are in: `[data-recipient-field="cc"]`. */
export const RECIPIENT_FIELD_ATTR = "data-recipient-field";

/** Where a chip can go: that field, and where among its chips. */
export interface RecipientDrop {
  field: RecipientField;
  index: number;
}

/**
 * The field under the pointer, with its element, or none.
 *
 * Everything under the pointer is looked at, not just the top one: the shadow
 * follows the pointer and is skipped, and the "Cc" label or the space past a
 * line's last chip still count for the field beside them.
 */
export function fieldAt(x: number, y: number): { root: HTMLElement; field: RecipientField } | null {
  for (const under of document.elementsFromPoint(x, y)) {
    if (under.closest("[data-drag-ghost]")) continue;
    const root =
      (under.closest(`[${RECIPIENT_FIELD_ATTR}]`) as HTMLElement | null) ??
      ((under.closest(".address-line") as HTMLElement | null)?.querySelector(`[${RECIPIENT_FIELD_ATTR}]`) as HTMLElement | null);
    const field = root?.getAttribute(RECIPIENT_FIELD_ATTR) as RecipientField | null;
    if (root && field) return { root, field };
  }
  return null;
}

/**
 * Where among `root`'s chips the pointer is: before which of them, or past the
 * last of the line it is on. Chips wrap onto more than one line, so the line
 * nearest the pointer is taken first, then the chip the pointer is before.
 */
export function dropIndexAt(root: HTMLElement, x: number, y: number): number {
  const chips = [...root.querySelectorAll<HTMLElement>("[data-chip-index]")];
  if (chips.length === 0) return 0;
  // One layout read for all of them: reading a box per chip would lay out again each time.
  const boxes = chips.map((chip) => chip.getBoundingClientRect());
  const rows: { top: number; bottom: number; chips: number[] }[] = [];
  boxes.forEach((box, at) => {
    // Chips of one line share their top, to within a pixel as sub-pixels round.
    const row = rows.find((other) => Math.abs(other.top - box.top) <= 1);
    if (!row) rows.push({ top: box.top, bottom: box.bottom, chips: [at] });
    else {
      row.chips.push(at);
      row.bottom = Math.max(row.bottom, box.bottom);
    }
  });
  const away = (row: { top: number; bottom: number }) => (y < row.top ? row.top - y : y > row.bottom ? y - row.bottom : 0);
  const line = rows.reduce((nearest, row) => (away(row) < away(nearest) ? row : nearest));
  for (const at of line.chips) {
    if (x < boxes[at].left + boxes[at].width / 2) return at;
  }
  return line.chips[line.chips.length - 1] + 1;
}

/** Whether two places are the same one (both none included). */
export const sameDrop = (a: RecipientDrop | null, b: RecipientDrop | null): boolean =>
  a === null || b === null ? a === b : a.field === b.field && a.index === b.index;

/** A drag under way: the shadow follows the pointer, the place is found as it goes. */
export interface RecipientDragSession {
  /** The pointer moved. */
  move(event: PointerEvent): void;
  /** The pointer was let go: the chip goes where the place is now. */
  up(event: PointerEvent): void;
  /** Watch no more, whatever happens: the shadow and the listeners go. */
  dispose(): void;
}

/**
 * Watch one pointer from the moment a chip is picked up: move the shadow with
 * it, find the place it is over, and hand that place over when it is let go.
 *
 * The shadow is moved as the pointer moves, not in the frame: WebKit throttles
 * frames, and a shadow waiting for one stays behind the pointer.
 */
export function recipientDragSession({
  pointerId,
  start,
  ghost,
  grab,
  targetAt,
  onTarget,
  onDrop,
  onEnd,
  raf = requestAnimationFrame,
  caf = cancelAnimationFrame,
}: {
  pointerId: number;
  /** Where the pointer was when the chip was picked up. */
  start: PointerEvent;
  /** The chip's copy that follows the pointer. */
  ghost: HTMLElement;
  /** Where in the chip the pointer holds it, so the shadow does not jump. */
  grab: { dx: number; dy: number };
  targetAt: (x: number, y: number) => RecipientDrop | null;
  onTarget: (drop: RecipientDrop | null) => void;
  onDrop: (drop: RecipientDrop) => void;
  onEnd: () => void;
  /** Frame scheduling, to be stood in for in tests. */
  raf?: (callback: FrameRequestCallback) => number;
  caf?: (frame: number) => void;
}): RecipientDragSession {
  let held = start;
  let target: RecipientDrop | null = null;
  let frame = 0;
  let disposed = false;

  const place = (x: number, y: number) => {
    ghost.style.transform = `translate3d(${x - grab.dx}px, ${y - grab.dy}px, 0)`;
  };
  /** Once a frame at most, and only reads the layout. */
  const track = () => {
    frame = 0;
    if (disposed) return;
    const next = targetAt(held.clientX, held.clientY);
    if (sameDrop(target, next)) return;
    target = next;
    onTarget(next);
  };

  const move = (event: PointerEvent) => {
    if (disposed || event.pointerId !== pointerId) return;
    // Nothing else may take this drag: no text selection, no native one.
    event.preventDefault();
    held = event;
    place(event.clientX, event.clientY);
    if (!frame) frame = raf(track);
  };
  const up = (event: PointerEvent) => {
    if (disposed || event.pointerId !== pointerId) return;
    // Let go between two frames: the place is found now, before the listeners go,
    // or the chip would go where the pointer was a frame ago.
    if (frame) {
      caf(frame);
      track();
    }
    const landing = target;
    dispose();
    if (landing) onDrop(landing);
  };
  /** The system took the gesture away: nothing is dropped. */
  const cancel = (event: PointerEvent) => {
    if (disposed || event.pointerId !== pointerId) return;
    dispose();
  };
  /** Escape calls the whole thing off, wherever the focus is, and closes no window. */
  const escape = (event: KeyboardEvent) => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    dispose();
  };
  /** The window went away under the pointer: the mouse-up will never come. */
  const blur = (event: FocusEvent) => {
    // The window's own, not a field's inside it: those blur as the drag begins.
    if (!(event.target instanceof Element)) dispose();
  };

  function dispose() {
    if (disposed) return;
    disposed = true;
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", cancel);
    window.removeEventListener("blur", blur);
    window.removeEventListener("keydown", escape, true);
    if (frame) {
      caf(frame);
      frame = 0;
    }
    document.body.classList.remove("dragging-recipient");
    ghost.remove();
    onEnd();
  }

  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
  window.addEventListener("pointercancel", cancel);
  window.addEventListener("blur", blur);
  // Capture, and on the window: the composer's Escape and the shortcuts' are
  // both further in, and the focus may be on a chip or on nothing at all.
  window.addEventListener("keydown", escape, true);
  document.body.classList.add("dragging-recipient");
  // The first place waits a frame: Cc and Bcc are being shown right now, and
  // until that render there is nothing under the pointer to find.
  frame = raf(track);

  return { move, up, dispose };
}

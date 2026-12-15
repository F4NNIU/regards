import { useCallback, useEffect, useRef, useState } from "react";
import { dropIndexAt, fieldAt, recipientDragSession, type RecipientDragSession, type RecipientDrop } from "./recipientDrag";
import type { RecipientDrag } from "./recipientMoves";

/** A drag under way: the chip, and where it would go as the pointer is now. */
export interface RecipientDragState {
  drag: RecipientDrag;
  drop: RecipientDrop | null;
}

/**
 * One drag of a chip at a time, from the moment it is picked up to the moment
 * it is let go: the copy of the chip that follows the pointer, the place under
 * it, and the one call that moves it. Nothing is left behind — of the copy,
 * of the listeners — when it ends, or when the composer goes away mid-drag.
 */
export function useRecipientDrag({
  movable,
  onDrop,
}: {
  /** Whether a chip can be picked up just now: not while the message is going. */
  movable: boolean;
  /** A chip was let go over `drop`: move it there. */
  onDrop: (drag: RecipientDrag, drop: RecipientDrop) => void;
}) {
  const [active, setActive] = useState<RecipientDragState | null>(null);
  const session = useRef<RecipientDragSession | null>(null);
  // Read as they are now, not as they were when the drag began.
  const drop = useRef(onDrop);
  drop.current = onDrop;
  const can = useRef(movable);
  can.current = movable;

  const end = useCallback(() => {
    session.current = null;
    setActive(null);
  }, []);

  useEffect(
    () => () => {
      session.current?.dispose();
      session.current = null;
    },
    [],
  );

  /** `chip` was picked up by `at`: follow the pointer with a copy of it. */
  const begin = useCallback(
    (drag: RecipientDrag, chip: HTMLElement, at: PointerEvent) => {
      if (!can.current) return;
      // One at a time: a second pointer, or a chip picked up again.
      session.current?.dispose();
      const box = chip.getBoundingClientRect();
      // Where in the chip it is held, so the copy does not jump under the pointer.
      const grab = { dx: at.clientX - box.left, dy: at.clientY - box.top };

      const ghost = chip.cloneNode(true) as HTMLElement;
      ghost.classList.remove("dragging");
      ghost.classList.add("ghost");
      ghost.setAttribute("data-drag-ghost", "");
      ghost.setAttribute("aria-hidden", "true");
      ghost.removeAttribute("data-chip-index");
      ghost.removeAttribute("data-recipient-key");
      // The copy is not a control: no × to press on it.
      ghost.querySelector(".address-chip-remove")?.remove();
      ghost.style.width = `${box.width}px`;
      // Placed before it is in the page, or it shows a frame at the top left.
      ghost.style.transform = `translate3d(${at.clientX - grab.dx}px, ${at.clientY - grab.dy}px, 0)`;
      document.body.appendChild(ghost);

      setActive({ drag, drop: null });
      session.current = recipientDragSession({
        pointerId: at.pointerId,
        start: at,
        ghost,
        grab,
        targetAt: (x, y) => {
          const under = fieldAt(x, y);
          return under ? { field: under.field, index: dropIndexAt(under.root, x, y) } : null;
        },
        onTarget: (next) => setActive((current) => (current ? { ...current, drop: next } : current)),
        onDrop: (landing) => drop.current(drag, landing),
        onEnd: end,
      });
    },
    [end],
  );

  return { active, begin };
}

import { type PointerEvent as ReactPointerEvent, useCallback, useEffect, useRef, useState } from "react";
import { type AccountPlace, accountBoxes, accountPlaceAt, inZone, placed, samePlace } from "./accountOrder";
import { type PointerDragSession, awaitDrag, pointerDragSession } from "./pointerDrag";

/**
 * How a list of accounts is dragged: Settings' cards (a light pill follows the
 * pointer), the sidebar's rows (a dark one) or the switcher's pictures (the
 * picture alone, along a row).
 */
export type AccountDragLook = "card" | "row" | "picture";

/** The account being carried, and the list it was picked up in. */
export interface AccountCarried {
  zone: string;
  id: string;
}

/**
 * Presses that start no drag: the buttons and fields inside a card or row, and
 * a menu opened from it (it is drawn inside the card), backdrop included.
 */
const CONTROLS = "button, input, select, textarea, a, label, .menu-layer";

/**
 * One account dragged at a time to another place in its list: a copy of its
 * picture and name follows the pointer, a line shows where it would land, and
 * the new order is handed over when it is let go. Pointer Events, not HTML5
 * drag and drop, which the built app never delivers (docs/recipient-drag-drop.md §5).
 */
export function useAccountDrag(onOrder: (ids: string[], id: string) => void) {
  const [carried, setCarried] = useState<AccountCarried | null>(null);
  const session = useRef<PointerDragSession | null>(null);
  const order = useRef(onOrder);
  order.current = onOrder;

  useEffect(
    () => () => {
      session.current?.dispose();
      session.current = null;
    },
    [],
  );

  /**
   * Props for what stands for account `id` in `zone`, the whole of it a handle:
   * the drag starts once the pointer has moved, so a click still opens it.
   */
  const handle = useCallback(
    (zone: string, id: string, label: string, look: AccountDragLook) => ({
      ...inZone(zone, id),
      onPointerDown: (event: ReactPointerEvent<HTMLElement>) => {
        if (event.button !== 0 || !event.isPrimary) return;
        const pressed = event.currentTarget;
        // The buttons inside a card keep their press; the row's own button is the handle.
        const control = (event.target as Element).closest(CONTROLS);
        if (control && control !== pressed && pressed.contains(control)) return;
        awaitDrag(event.nativeEvent, (held) => {
          session.current?.dispose();
          session.current = begin({ zone, id, label, look, pressed, held, setCarried, onOrder: (ids) => order.current(ids, id) });
        });
      },
    }),
    [],
  );

  return { carried, handle };
}

function begin({
  zone,
  id,
  label,
  look,
  pressed,
  held,
  setCarried,
  onOrder,
}: {
  zone: string;
  id: string;
  label: string;
  look: AccountDragLook;
  pressed: HTMLElement;
  held: PointerEvent;
  setCarried: (carried: AccountCarried | null) => void;
  onOrder: (ids: string[]) => void;
}): PointerDragSession {
  const ghost = document.createElement("div");
  ghost.className = `account-ghost ${look}`;
  ghost.setAttribute("data-drag-ghost", "");
  ghost.setAttribute("aria-hidden", "true");
  const picture = pressed.querySelector(".avatar");
  if (picture) ghost.append(picture.cloneNode(true));
  if (look !== "picture") {
    const name = document.createElement("span");
    name.textContent = label;
    ghost.append(name);
  }
  // Held where the picture is, so the copy sits under the pointer as the account did.
  const box = (picture ?? pressed).getBoundingClientRect();
  const grab = look === "picture" ? { dx: held.clientX - box.left, dy: held.clientY - box.top } : { dx: 18, dy: 17 };
  // Placed before it is in the page, or it shows a frame at the top left.
  ghost.style.transform = `translate3d(${held.clientX - grab.dx}px, ${held.clientY - grab.dy}px, 0)`;
  document.body.appendChild(ghost);

  const line = document.createElement("div");
  line.className = `account-drop-line ${look}`;
  line.setAttribute("data-drag-ghost", "");
  line.setAttribute("aria-hidden", "true");
  line.hidden = true;
  document.body.appendChild(line);

  // The order as shown when it was picked up: the place found is an index in it.
  let ids: string[] = [];
  setCarried({ zone, id });
  // Whether the button is still down: called off by Escape, it is let go later.
  let down = true;
  const watch = (event: PointerEvent) => {
    if (event.pointerId === held.pointerId) down = (event.buttons & 1) === 1;
  };
  // Capture: this hears the pointer before the drag's own listeners do.
  window.addEventListener("pointermove", watch, true);
  window.addEventListener("pointerup", watch, true);

  return pointerDragSession<AccountPlace>({
    pointerId: held.pointerId,
    start: held,
    ghost,
    grab,
    targetAt: (x, y) => {
      const groups = accountBoxes(zone);
      ids = groups.map((group) => group.id);
      return accountPlaceAt(groups, id, x, y, look === "picture" ? "row" : "column");
    },
    same: samePlace,
    onTarget: (place) => {
      line.hidden = place === null;
      if (!place) return;
      line.style.transform = `translate(${place.line.left}px, ${place.line.top}px)`;
      line.style.width = `${place.line.width}px`;
      line.style.height = `${place.line.height}px`;
    },
    onDrop: (place) => {
      const next = placed(ids, id, place.at);
      if (next) onOrder(next);
    },
    onEnd: () => {
      window.removeEventListener("pointermove", watch, true);
      window.removeEventListener("pointerup", watch, true);
      line.remove();
      setCarried(null);
      swallowClick(down);
    },
    bodyClass: "dragging-account",
  });
}

/**
 * The button let go over the account it was picked up from would click it, and
 * open it: the one click that follows a drag goes nowhere. It comes as the
 * button is let go, or never (let go elsewhere): it is waited for until a turn
 * after that, or until the next press.
 */
function swallowClick(stillDown: boolean) {
  const swallow = (event: MouseEvent) => {
    event.preventDefault();
    event.stopPropagation();
    done();
  };
  const soon = () => setTimeout(done, 0);
  function done() {
    window.removeEventListener("click", swallow, true);
    window.removeEventListener("pointerup", soon, true);
    window.removeEventListener("pointerdown", done, true);
  }
  window.addEventListener("click", swallow, true);
  window.addEventListener("pointerdown", done, true);
  if (stillDown) window.addEventListener("pointerup", soon, true);
  else soon();
}

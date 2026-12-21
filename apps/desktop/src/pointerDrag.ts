/**
 * A drag made with Pointer Events: something picked up, a copy of it following
 * the pointer, and the place under it found as it goes. Not HTML5 drag and
 * drop: in the built app Wry answers every native drag itself, so `dragover`
 * and `drop` never reach the page (docs/recipient-drag-drop.md §5).
 */

/** A drag under way: the copy follows the pointer, the place is found as it goes. */
export interface PointerDragSession {
  /** The pointer moved. */
  move(event: PointerEvent): void;
  /** The pointer was let go: the thing goes where the place is now. */
  up(event: PointerEvent): void;
  /** Watch no more, whatever happens: the copy and the listeners go. */
  dispose(): void;
}

/** What a drag needs: the pointer, the copy, how to find a place and what to do with it. */
export interface PointerDragOptions<Place> {
  pointerId: number;
  /** Where the pointer was when the thing was picked up. */
  start: PointerEvent;
  /** The copy that follows the pointer. */
  ghost: HTMLElement;
  /** Where in the thing the pointer holds it, so the copy does not jump. */
  grab: { dx: number; dy: number };
  targetAt: (x: number, y: number) => Place | null;
  /** Whether two places are the same one (both none included). */
  same: (a: Place | null, b: Place | null) => boolean;
  onTarget: (place: Place | null) => void;
  onDrop: (place: Place) => void;
  onEnd: () => void;
  /** On the body while the drag lasts: the cursor, and no text to select. */
  bodyClass: string;
  /** Frame scheduling, to be stood in for in tests. */
  raf?: (callback: FrameRequestCallback) => number;
  caf?: (frame: number) => void;
}

/**
 * Watch one pointer from the moment something is picked up: move the copy with
 * it, find the place it is over, and hand that place over when it is let go.
 *
 * The copy is moved as the pointer moves, not in the frame: WebKit throttles
 * frames, and a copy waiting for one stays behind the pointer.
 */
export function pointerDragSession<Place>({
  pointerId,
  start,
  ghost,
  grab,
  targetAt,
  same,
  onTarget,
  onDrop,
  onEnd,
  bodyClass,
  raf = requestAnimationFrame,
  caf = cancelAnimationFrame,
}: PointerDragOptions<Place>): PointerDragSession {
  let held = start;
  let target: Place | null = null;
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
    if (same(target, next)) return;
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
  /** Scrolled under a still pointer: what it is over changed all the same. */
  const scrolled = () => {
    if (!disposed && !frame) frame = raf(track);
  };
  const up = (event: PointerEvent) => {
    if (disposed || event.pointerId !== pointerId) return;
    // Let go between two frames: the place is found now, before the listeners go,
    // or the thing would go where the pointer was a frame ago.
    if (frame) {
      caf(frame);
      track();
    }
    const landing = target;
    dispose();
    if (landing !== null) onDrop(landing);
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
    window.removeEventListener("scroll", scrolled, true);
    if (frame) {
      caf(frame);
      frame = 0;
    }
    document.body.classList.remove(bodyClass);
    ghost.remove();
    onEnd();
  }

  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
  window.addEventListener("pointercancel", cancel);
  window.addEventListener("blur", blur);
  // Capture, and on the window: dialogs' Escape and the shortcuts' are further
  // in, and the focus may be anywhere or on nothing at all.
  window.addEventListener("keydown", escape, true);
  // Capture: a list scrolling inside the page does not bubble its scroll.
  window.addEventListener("scroll", scrolled, true);
  document.body.classList.add(bodyClass);
  // The first place waits a frame: what the drag shows (Cc and Bcc, say) is
  // being rendered right now, and until then there is nothing to find.
  frame = raf(track);

  return { move, up, dispose };
}

/**
 * Wait for `pressed` to become a drag: the pointer moved more than 5px with
 * the button still down. Below that it is a click, so nothing is prevented
 * here: a prevented pointerdown takes the click with it. The browser is kept
 * out of it by CSS (`user-select`, `-webkit-user-drag`, `touch-action`).
 */
export function awaitDrag(pressed: PointerEvent, onDrag: (held: PointerEvent) => void): void {
  const pointerId = pressed.pointerId;
  const start = { x: pressed.clientX, y: pressed.clientY };
  function stop() {
    window.removeEventListener("pointermove", moved);
    window.removeEventListener("pointerup", stop);
    window.removeEventListener("pointercancel", stop);
  }
  function moved(held: PointerEvent) {
    if (held.pointerId !== pointerId) return;
    // The button was let go outside the window, so no pointerup came: what
    // moves now is the pointer alone, and a drag must not start on it.
    if (!(held.buttons & 1)) {
      stop();
      return;
    }
    if (Math.hypot(held.clientX - start.x, held.clientY - start.y) <= 5) return;
    stop();
    onDrag(held);
  }
  window.addEventListener("pointermove", moved);
  window.addEventListener("pointerup", stop);
  window.addEventListener("pointercancel", stop);
}

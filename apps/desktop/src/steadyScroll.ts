import { type RefObject, useCallback, useEffect, useRef } from "react";

/**
 * Where the reader is in a conversation: the first card whose bottom is
 * below the pane's top, and how far its top is from the pane's top
 * (negative when it began above). Null when no card reaches the pane.
 */
export function anchorAmong(paneTop: number, cards: { top: number; bottom: number }[]): { index: number; offset: number } | null {
  const index = cards.findIndex((card) => card.bottom > paneTop);
  return index < 0 ? null : { index, offset: cards[index].top - paneTop };
}

/**
 * The room under a conversation that lets its last card's top reach the
 * pane's top, as any other card's can: the pane's height, less what lies
 * from that card's top to the end (`tail`) and the pane's padding below.
 */
export const roomBelow = (paneHeight: number, tail: number, paddingBelow: number) =>
  Math.max(0, Math.ceil(paneHeight - tail - paddingBelow));

/**
 * The reading pane holds still while its conversation changes height (#363):
 * - a card opened or folded keeps its head where it was (`hold`, then `settle`);
 * - a body that loads or grows above the card being read does not push it;
 * - there is room enough below for the last card to be read from the top.
 *
 * WebKit (macOS) has no scroll anchoring of its own, and Chromium's would
 * correct twice with this one: the pane turns it off (`overflow-anchor: none`).
 */
export function useSteadyScroll({
  pane,
  thread,
  end,
  room,
  roomy,
  live,
}: {
  /** The scrolling pane. */
  pane: RefObject<HTMLElement | null>;
  /** The list of cards (`.mail-card`). */
  thread: RefObject<HTMLElement | null>;
  /** A mark after the last of the conversation (its drafts too), before `room`. */
  end: RefObject<HTMLElement | null>;
  /** The empty room at the end. */
  room: RefObject<HTMLElement | null>;
  /** Room is given only to a conversation of several messages. */
  roomy: boolean;
  /** The conversation is shown (not an error in its place): its list is there to watch. */
  live: boolean;
}) {
  const anchor = useRef<{ card: Element; offset: number } | null>(null);
  // A card being opened or folded: its place counts, not the scroll's.
  const held = useRef(false);
  const roomyNow = useRef(roomy);
  roomyNow.current = roomy;

  const cards = useCallback(() => [...(thread.current?.querySelectorAll<HTMLElement>(".mail-card") ?? [])], [thread]);

  const remember = useCallback(() => {
    const box = pane.current;
    if (held.current || !box) return;
    const all = cards();
    const found = anchorAmong(
      box.getBoundingClientRect().top,
      all.map((card) => card.getBoundingClientRect()),
    );
    anchor.current = found ? { card: all[found.index], offset: found.offset } : null;
  }, [pane, cards]);

  const measureRoom = useCallback(() => {
    const box = pane.current;
    const space = room.current;
    if (!box || !space) return;
    const last = cards().at(-1);
    if (!roomyNow.current || !last || !end.current) {
      space.style.height = "0px";
      return;
    }
    const tail = end.current.getBoundingClientRect().top - last.getBoundingClientRect().top;
    const paddingBelow = Number.parseFloat(getComputedStyle(box).paddingBottom) || 0;
    space.style.height = `${roomBelow(box.clientHeight, tail, paddingBelow)}px`;
  }, [pane, room, end, cards]);

  /** Put the remembered card back where it was. */
  const settle = useCallback(() => {
    measureRoom();
    const box = pane.current;
    const kept = anchor.current;
    held.current = false;
    if (!box || !kept?.card.isConnected) {
      remember();
      return;
    }
    const by = kept.card.getBoundingClientRect().top - box.getBoundingClientRect().top - kept.offset;
    if (Math.abs(by) >= 1) box.scrollTop += by;
    remember();
  }, [pane, measureRoom, remember]);

  /**
   * Card `id` is about to open or fold: its head stays where it is. When its
   * head is above the pane (folded from the keyboard, say), the next card,
   * the one being read, stays where it is instead; with none, the card's
   * head comes to the top.
   */
  const hold = useCallback(
    (id: number) => {
      const box = pane.current;
      const card = thread.current?.querySelector(`[data-message="${id}"]`);
      if (!box || !card) return;
      const paneTop = box.getBoundingClientRect().top;
      const top = card.getBoundingClientRect().top;
      if (top >= paneTop - 1) {
        anchor.current = { card, offset: top - paneTop };
      } else {
        const below = cards().find((other) => other.getBoundingClientRect().top >= paneTop);
        anchor.current = below ? { card: below, offset: below.getBoundingClientRect().top - paneTop } : { card, offset: 0 };
      }
      held.current = true;
    },
    [pane, thread, cards],
  );

  useEffect(() => {
    const box = pane.current;
    const list = thread.current;
    if (!box || !list) return;
    box.addEventListener("scroll", remember, { passive: true });
    remember();
    // Bodies loading, frames growing, the window resized: the reader stays put.
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(() => settle());
    observer?.observe(list);
    observer?.observe(box);
    return () => {
      box.removeEventListener("scroll", remember);
      observer?.disconnect();
    };
  }, [pane, thread, remember, settle, live]);

  return { hold, settle };
}

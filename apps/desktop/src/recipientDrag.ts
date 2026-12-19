import { type PointerDragOptions, type PointerDragSession, pointerDragSession } from "./pointerDrag";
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

/** A drag of a chip under way (see `pointerDragSession`). */
export type RecipientDragSession = PointerDragSession;

/**
 * Watch one pointer from the moment a chip is picked up: move the shadow with
 * it, find the field and place it is over, and hand that place over when it is
 * let go.
 */
export function recipientDragSession(
  options: Omit<PointerDragOptions<RecipientDrop>, "same" | "bodyClass">,
): RecipientDragSession {
  return pointerDragSession({ ...options, same: sameDrop, bodyClass: "dragging-recipient" });
}

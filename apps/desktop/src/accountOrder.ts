import { useSyncExternalStore } from "react";
import { saveAccountOrder } from "./accounts";

/**
 * The order the accounts are listed in, kept by the daemon (`account.reorder`)
 * so the sidebar, Settings and agents all see the same one. A new order shows
 * at once: it is kept here until the daemon's list comes back in it.
 */

let pending: string[] | null = null;
const listeners = new Set<() => void>();
const tell = () => listeners.forEach((listener) => listener());
// One save at a time, in the order they were made: each opens its own
// connection, and two at once could reach the daemon the other way round.
let saving: Promise<unknown> = Promise.resolve();

/** The order asked for and not yet listed back, if there is one. */
export function usePendingOrder(): string[] | null {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => pending,
  );
}

/**
 * Put the accounts in this order: shown now, saved by the daemon. Fails, the
 * order goes back to the one listed, with the reason.
 */
export function reorderAccounts(ids: string[]): Promise<void> {
  const asked = ids;
  pending = asked;
  tell();
  const saved = saving.then(() => saveAccountOrder(asked));
  saving = saved.catch(() => undefined);
  return saved.then(
    () => undefined,
    (error: unknown) => {
      // A later order still waits on its own save.
      if (pending === asked) {
        pending = null;
        tell();
      }
      throw error;
    },
  );
}

/** The daemon listed the accounts in this order: an order asked for is done once it shows. */
export function settleOrder(listed: string[]): void {
  if (pending && arranged(listed, (id) => id, pending).every((id, at) => id === listed[at])) {
    pending = null;
    tell();
  }
}

/** For tests: nothing pending, nothing being saved. */
export function forgetPendingOrder(): void {
  pending = null;
  saving = Promise.resolve();
  tell();
}

/** `items` in `order`; those it does not name keep their place after the rest. */
export function arranged<T>(items: T[], idOf: (item: T) => string, order: string[] | null): T[] {
  if (!order) return items;
  const at = new Map(order.map((id, index) => [id, index]));
  const rank = (item: T) => at.get(idOf(item)) ?? order.length;
  return items.map((item, index) => ({ item, index })).sort((a, b) => rank(a.item) - rank(b.item) || a.index - b.index).map(({ item }) => item);
}

/** `ids` with `id` put where `at` is (an index among `ids`, as they are now); null when nothing would move. */
export function placed(ids: string[], id: string, at: number): string[] | null {
  const from = ids.indexOf(id);
  if (from < 0 || at < 0 || at > ids.length || at === from || at === from + 1) return null;
  const next = ids.filter((one) => one !== id);
  next.splice(at > from ? at - 1 : at, 0, id);
  return next;
}

/** `ids` with `id` one place up (-1) or down (1); null at the end it would go past. */
export function moved(ids: string[], id: string, step: -1 | 1): string[] | null {
  const from = ids.indexOf(id);
  if (from < 0) return null;
  return placed(ids, id, step < 0 ? from - 1 : from + 2);
}

/**
 * The whole order, from a list that shows some of the accounts only (Sent
 * lists those with a Sent folder): `id` goes just before the one it was put
 * before there, or just after the one it follows; the rest keep their order.
 */
export function widened(all: string[], shown: string[], id: string): string[] {
  const at = shown.indexOf(id);
  const rest = all.filter((one) => one !== id);
  const after = shown[at + 1];
  const before = shown[at - 1];
  const index = after !== undefined ? rest.indexOf(after) : before !== undefined ? rest.indexOf(before) + 1 : rest.length;
  rest.splice(index < 0 ? rest.length : index, 0, id);
  return rest;
}

/** Where a carried account would land: before the account at `at` (or past the last), and the line that says so. */
export interface AccountPlace {
  at: number;
  /** Where the line goes, in the window. */
  line: { left: number; top: number; width: number; height: number };
}

export const samePlace = (a: AccountPlace | null, b: AccountPlace | null): boolean =>
  a === null || b === null
    ? a === b
    : a.at === b.at && a.line.left === b.line.left && a.line.top === b.line.top && a.line.width === b.line.width && a.line.height === b.line.height;

/** The attribute on everything that belongs to an account where accounts can be dragged: the zone, a list of them. */
export const ACCOUNT_ZONE_ATTR = "data-account-zone";
/** The account each of those belongs to. */
export const ACCOUNT_ID_ATTR = "data-account-id";
/** Marks an element as part of account `id`'s place in `zone`: a card, a row, what opens under them. */
export const inZone = (zone: string, id: string) => ({ [ACCOUNT_ZONE_ATTR]: zone, [ACCOUNT_ID_ATTR]: id });

interface Box {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

/**
 * Each account of `zone` with the box around all that is its own (a card and
 * what opens under it, a row and its folders), in the order shown.
 */
export function accountBoxes(zone: string, root: ParentNode = document): { id: string; box: Box }[] {
  const groups: { id: string; box: Box }[] = [];
  for (const element of root.querySelectorAll<HTMLElement>(`[${ACCOUNT_ZONE_ATTR}="${zone}"]`)) {
    const id = element.getAttribute(ACCOUNT_ID_ATTR);
    if (!id) continue;
    const rect = element.getBoundingClientRect();
    if (rect.width === 0 && rect.height === 0) continue;
    const group = groups.find((one) => one.id === id);
    if (!group) groups.push({ id, box: { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom } });
    else {
      group.box.left = Math.min(group.box.left, rect.left);
      group.box.top = Math.min(group.box.top, rect.top);
      group.box.right = Math.max(group.box.right, rect.right);
      group.box.bottom = Math.max(group.box.bottom, rect.bottom);
    }
  }
  return groups;
}

/** How far outside the accounts the pointer may stray and still place one, in px. */
const REACH = { x: 48, y: 32 };
/** The line's thickness. */
const LINE = 2;
/** How far past the first or last account the line sits, clear of its edge. */
const OUTSIDE = 4;

/**
 * Where `carried` would land among `groups` with the pointer at (x, y): in a
 * column, before the first account whose middle is below the pointer; in a row
 * that wraps (the switcher's pictures), on the line nearest the pointer, before
 * the first picture whose middle is right of it. None far from the accounts,
 * nor where it already is.
 */
export function accountPlaceAt(
  groups: { id: string; box: Box }[],
  carried: string,
  x: number,
  y: number,
  axis: "column" | "row",
): AccountPlace | null {
  if (groups.length < 2) return null;
  const all = groups.reduce<Box>(
    (into, { box }) => ({
      left: Math.min(into.left, box.left),
      top: Math.min(into.top, box.top),
      right: Math.max(into.right, box.right),
      bottom: Math.max(into.bottom, box.bottom),
    }),
    { ...groups[0].box },
  );
  if (x < all.left - REACH.x || x > all.right + REACH.x || y < all.top - REACH.y || y > all.bottom + REACH.y) return null;
  const from = groups.findIndex((group) => group.id === carried);
  const ids = groups.map((group) => group.id);
  const place = (at: number, line: AccountPlace["line"]): AccountPlace | null => (placed(ids, carried, at) ? { at, line } : null);

  if (axis === "column") {
    const at = groups.findIndex(({ box }) => y < (box.top + box.bottom) / 2);
    const index = at < 0 ? groups.length : at;
    const edge =
      index === 0
        ? groups[0].box.top - OUTSIDE
        : index === groups.length
          ? groups[groups.length - 1].box.bottom + OUTSIDE
          : (groups[index - 1].box.bottom + groups[index].box.top) / 2;
    return from < 0 ? null : place(index, { left: all.left, top: Math.round(edge - LINE / 2), width: all.right - all.left, height: LINE });
  }

  // A row of pictures that may wrap: the line the pointer is nearest first.
  const rows: { top: number; bottom: number; members: number[] }[] = [];
  groups.forEach(({ box }, index) => {
    const row = rows.find((one) => Math.abs(one.top - box.top) <= 1);
    if (!row) rows.push({ top: box.top, bottom: box.bottom, members: [index] });
    else {
      row.members.push(index);
      row.bottom = Math.max(row.bottom, box.bottom);
    }
  });
  const away = (row: { top: number; bottom: number }) => (y < row.top ? row.top - y : y > row.bottom ? y - row.bottom : 0);
  const row = rows.reduce((nearest, one) => (away(one) < away(nearest) ? one : nearest));
  const before = row.members.find((index) => x < (groups[index].box.left + groups[index].box.right) / 2);
  const last = row.members[row.members.length - 1];
  const index = before ?? last + 1;
  const edge =
    before === undefined
      ? groups[last].box.right + OUTSIDE
      : before === row.members[0]
        ? groups[before].box.left - OUTSIDE
        : (groups[before - 1].box.right + groups[before].box.left) / 2;
  return from < 0 ? null : place(index, { left: Math.round(edge - LINE / 2), top: row.top, width: LINE, height: row.bottom - row.top });
}

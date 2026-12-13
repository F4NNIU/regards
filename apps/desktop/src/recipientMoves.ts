import type { Person } from "./accounts";
import { formatRecipients, parseRecipients } from "./compose";

/** A To, Cc or Bcc field, by the name the composer's fields have. */
export type RecipientField = "to" | "cc" | "bcc";

/**
 * What each of them holds: its text (`Name <address>, …`). That text is the
 * only thing there is — a draft saves it, sending reads it — so moving a chip
 * is always "these two fields, written anew".
 */
export type RecipientFields = Record<RecipientField, string>;

/** To, Cc, then Bcc: the order the keyboard moves along, and never around. */
export const RECIPIENT_ORDER: RecipientField[] = ["to", "cc", "bcc"];

/** Someone being moved, and from where. */
export interface RecipientDrag {
  from: RecipientField;
  /** Who it is, by [`recipientKey`]: a chip is found again by this, not by its place. */
  identity: string;
}

/**
 * Who a chip is, whichever field it is in: its address in lower case (the same
 * person written two ways is one person), else its name, else what it shows.
 */
export function recipientKey(person: Person): string {
  const address = person.address?.trim();
  if (address) return address.toLowerCase();
  const name = person.name?.trim();
  if (name) return name.toLowerCase();
  return formatRecipients([person]).trim().toLowerCase();
}

const clamp = (at: number, most: number) => Math.max(0, Math.min(at, most));

/**
 * `fields` with the person `drag` names moved into `to` at `index` — a place
 * among that field's chips, the end of them when left out — as the two
 * fields' new text.
 *
 * `null` when nothing would change (a chip put back where it was, a field
 * moved to itself by the keyboard): the composer then neither saves nor
 * redraws.
 *
 * `index` numbers the chips `parseRecipients` writes out for that field; what
 * is being typed there comes last among them, so a chip dropped before it
 * lands before it.
 */
export function moveRecipient(
  fields: RecipientFields,
  drag: RecipientDrag,
  to: RecipientField,
  index?: number,
): RecipientFields | null {
  const source = parseRecipients(fields[drag.from]);
  const at = source.findIndex((person) => recipientKey(person) === drag.identity);
  // Gone meanwhile (removed, or the draft reloaded): there is no one to move.
  if (at < 0) return null;
  const person = source[at];
  const rest = source.filter((_, other) => other !== at);

  if (to === drag.from) {
    // The keyboard moves between fields, never within one.
    if (index === undefined) return null;
    // Put back between the very chips it already sits between.
    if (index === at || index === at + 1) return null;
    // The chip leaves a hole where it was: past itself, the place is one back.
    const place = clamp(index > at ? index - 1 : index, rest.length);
    return { ...fields, [to]: formatRecipients([...rest.slice(0, place), person, ...rest.slice(place)]) };
  }

  const target = parseRecipients(fields[to]);
  // There already: it leaves the field it came from, and is not written twice.
  const known = target.some((person) => recipientKey(person) === drag.identity);
  const place = clamp(index ?? target.length, target.length);
  const next = known ? target : [...target.slice(0, place), person, ...target.slice(place)];
  return { ...fields, [drag.from]: formatRecipients(rest), [to]: formatRecipients(next) };
}

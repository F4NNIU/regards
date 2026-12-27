import { type DragEvent, type MouseEvent, memo } from "react";
import type { Person } from "./accounts";
import { type Action, actionTitle, choose } from "./actions";
import { Avatar } from "./Avatar";
import { useKnownContact } from "./contacts";
import { laterDate, listDate, peopleShort, personName } from "./format";
import { Icon } from "./icons";
import type { ListItem } from "./mail";
import { anchorOf } from "./Menu";
import { type Prefs, accountColour } from "./prefs";
import { withKey } from "./shortcuts";
import { t, tn } from "./i18n";

/** "Someday" in the daemon: no time to come back (regards_store::marks::SOMEDAY). */
const SOMEDAY = 32_503_680_000_000;

/** Gmail labels a row trails its text with; more are counted ("+2"), named on hover. */
const ROW_LABELS = 2;

type Label = { id: number; name: string };
export const NO_LABELS: Label[] = [];

/** What a row calls: the same functions for as long as the list is there. */
export interface RowEvents {
  enter: (item: ListItem) => void;
  leave: (item: ListItem) => void;
  toggle: (item: ListItem) => void;
  click: (event: MouseEvent, item: ListItem) => void;
  drag: (event: DragEvent, item: ListItem) => void;
  menu: (item: ListItem) => void;
  accept: (item: ListItem) => void;
  block: (item: ListItem) => void;
}

interface RowProps {
  item: ListItem;
  mode: "single" | "split";
  open: boolean;
  cursor: boolean;
  picked: boolean;
  /** A new sender, with Accept and Block when `canScreen`. */
  screen: boolean;
  canScreen: boolean;
  labels: Label[];
  actionsFor: (items: ListItem[]) => Action[];
  own: ReadonlySet<string>;
  /** Its colours, language and keys come from here. */
  prefs: Prefs;
  /** The day it is drawn on: "14:32" reads "Yesterday" the next. */
  today: string;
  on: RowEvents;
}

const sameLabels = (a: Label[], b: Label[]) =>
  a.length === b.length && a.every((label, at) => label.id === b[at].id && label.name === b[at].name);

/** Every prop as it was; the labels, put together at each drawing of the list, by what they say. */
function same(before: RowProps, after: RowProps): boolean {
  return (Object.keys(after) as (keyof RowProps)[]).every((key) =>
    key === "labels" ? sameLabels(before.labels, after.labels) : Object.is(before[key], after[key]),
  );
}

/** One message of the list. A list can hold thousands: those that did not change are not drawn again. */
export const MessageRow = memo(function MessageRow({ item, mode, open, cursor, picked, screen, canScreen, labels, actionsFor, own, prefs, on }: RowProps) {
  const actions = actionsFor([item]);
  const snoozedUntil = item.snoozed_until !== null && item.snoozed_until < SOMEDAY ? item.snoozed_until : null;
  // The labels trail the text they belong to: the preview beside the
  // reader, else the subject. They never stand before it.
  const labelsInSubject = mode !== "split" || prefs.previewLines === 0;
  const chips =
    labels.length > 0 ? (
      <span className="label-chips">
        {labels.slice(0, ROW_LABELS).map((label) => (
          <span key={label.id} className="label-chip" title={label.name}>
            {label.name}
          </span>
        ))}
        {labels.length > ROW_LABELS && (
          <span
            className="label-chip more"
            title={labels
              .slice(ROW_LABELS)
              .map((label) => label.name)
              .join(", ")}
          >
            +{labels.length - ROW_LABELS}
          </span>
        )}
      </span>
    ) : null;
  const button = (action: Action, size: number, className: string) => (
    <button
      key={action.id}
      type="button"
      className={className}
      title={actionTitle(action)}
      aria-label={action.label}
      onClick={(event) => action.run(anchorOf(event.currentTarget, "end"))}
    >
      <Icon name={action.icon} size={size} />
    </button>
  );
  return (
    <li
      className={[
        "row",
        item.seen ? "" : "unread",
        open ? "open" : "",
        cursor ? "cursor" : "",
        picked ? "picked" : "",
        item.done ? "done-row" : "",
        screen ? "screening" : "",
        item.blocked ? "blocked" : "",
      ].join(" ")}
      onMouseEnter={() => {
        on.enter(item);
      }}
      onMouseLeave={() => {
        on.leave(item);
      }}
      onContextMenu={(event) => {
        event.preventDefault();
        on.menu(item);
      }}
    >
      {/* Done, read/unread and delete, stacked in place of the dot. */}
      <span className="row-gutter">
        {picked ? (
          <button type="button" className="gutter-check" aria-label={t("Unselect")} aria-pressed onClick={() => on.toggle(item)}>
            <Icon name="check" size={11} />
          </button>
        ) : (
          choose(actions, "archive", "read", "unread", "delete").map((action) =>
            // Done (archive) shows a check here, as in the reader's Back | Done.
            button(action.id === "archive" ? { ...action, icon: "check" } : action, 13, "gutter-btn"),
          )
        )}
      </span>
      <button
        type="button"
        className="row-main"
        draggable
        onDragStart={(event) => on.drag(event, item)}
        onClick={(event) => on.click(event, item)}
      >
        <span className="sr-only">{rowState(item, snoozedUntil)}</span>
        <span className="dot" aria-hidden="true" />
        <RowAvatar person={correspondent(item, own)} colour={accountColour(prefs, item.accountId)} blocked={item.blocked} />
        <RowFrom person={correspondent(item, own)} text={who(item, own)} />
        <span className={labels.length > 0 && labelsInSubject ? "subject with-labels" : "subject"}>
          {item.pinned && <Icon name="pinFilled" size={13} className="pinned" />}
          {item.muted && (
            <span className="muted-mark" title={t("Muted: new mail here tells of nothing")}>
              <Icon name="bellOff" size={13} />
            </span>
          )}
          {labels.length > 0 && labelsInSubject ? (
            <>
              {/* The subject stands first, and the labels give way to it. */}
              <span className="subject-text">{item.subject || t("(no subject)")}</span>
              {chips}
            </>
          ) : (
            item.subject || t("(no subject)")
          )}
        </span>
        <span className="marks">
          {item.thread_size !== undefined && item.thread_size > 1 && (
            <span className="thread-count" title={tn(item.thread_size ?? 0, "1 message", "{count} messages")}>
              {item.thread_size}
            </span>
          )}
          {item.has_attachments && <Icon name="paperclip" size={14} className="clip" />}
          {(item.reminded || item.remind_at !== null) && (
            <span
              className={item.reminded ? "reminder due" : "reminder"}
              title={item.reminded ? t("No reply yet") : t("Reminds you {when} if nobody replies", { when: laterDate(item.remind_at ?? 0) })}
            >
              <Icon name="bell" size={14} />
            </span>
          )}
          {item.answered && <Icon name="reply" size={14} className="answered" />}
          {item.flagged && <Icon name="flagFilled" size={14} className="flagged" />}
        </span>
        {snoozedUntil !== null ? (
          <span className="date snoozed" title={t("Comes back then")}>
            <Icon name="clock" size={13} />
            {laterDate(snoozedUntil)}
          </span>
        ) : (
          <span className="date">{listDate(item.received_at)}</span>
        )}
        {mode === "split" && !screen && (item.preview || labels.length > 0) && (
          // The labels trail the preview: its text yields first, they stay.
          <span className="preview">
            {item.preview && <span className="preview-text">{item.preview}</span>}
            {chips}
          </span>
        )}
      </button>
      {screen && canScreen && (
        // A new sender: let them in (People), or block them (their mail goes to Junk).
        <span className="screen-actions">
          <button type="button" className="screen-btn accept" title={t("Accept: their mail goes to People")} onClick={() => on.accept(item)}>
            <Icon name="thumbUp" size={14} />
            <span className="screen-label">{t("Accept")}</span>
          </button>
          <button type="button" className="screen-btn block" title={t("Block: their mail goes to Junk")} onClick={() => on.block(item)}>
            <Icon name="thumbDown" size={14} />
            <span className="screen-label">{t("Block")}</span>
          </button>
        </span>
      )}
      {mode === "single" && !screen && (
        // Alone, the row's actions take the place of the date.
        <span className="row-actions">
          {choose(actions, "delete", "flag", "read", "unread", "pin", "aside", "snooze").map((action) =>
            button(action, 16, "icon-btn small"),
          )}
          <button
            type="button"
            className="icon-btn small"
            title={withKey(t("More"), "commands")}
            aria-label={t("More")}
            onClick={() => on.menu(item)}
          >
            <Icon name="more" size={16} />
          </button>
        </span>
      )}
    </li>
  );
}, same);

/** A row's marks in words, for screen readers: the dot, pin, flag and the rest are pictures. */
function rowState(item: ListItem, snoozedUntil: number | null): string {
  const marks = [
    item.seen ? null : t("Unread"),
    item.pinned ? t("pinned") : null,
    item.flagged ? t("flagged") : null,
    item.has_attachments ? t("attachment") : null,
    item.answered ? t("answered") : null,
    item.reminded ? t("no reply yet") : item.remind_at !== null ? t("reminder set") : null,
    item.thread_size !== undefined && item.thread_size > 1 ? tn(item.thread_size, "1 message", "{count} messages") : null,
    snoozedUntil !== null ? t("snoozed until {when}", { when: laterDate(snoozedUntil) }) : null,
    item.blocked ? t("blocked sender") : null,
  ].filter(Boolean);
  return marks.length > 0 ? `${marks.join(", ")}: ` : "";
}

/**
 * The row's picture: a contact's photo or coloured initials; a grey monogram
 * for someone not in the person's contacts, once they have some.
 */
function RowAvatar({ person, colour, blocked }: { person: Person | null; colour: string | null; blocked?: boolean }) {
  const known = useKnownContact(person?.address);
  return (
    <span className="row-avatar">
      {blocked ? (
        // A blocked sender: a struck circle in place of their face, and the row dimmed.
        <span className="avatar sm plain avatar-blocked" title={t("Blocked sender")} aria-hidden="true">
          <Icon name="junk" size={14} />
        </span>
      ) : (
        <Avatar person={person} size="sm" colour={colour} plain={known === false} />
      )}
    </span>
  );
}

/** The row's name; for someone not in the contacts, their address after it, so a stranger reads as one. */
function RowFrom({ person, text }: { person: Person | null; text: string }) {
  const known = useKnownContact(person?.address);
  const address = person?.address ?? "";
  const stranger = known === false && Boolean(person?.name) && text !== address;
  return (
    <span className="from">
      {text}
      {stranger && <span className="from-address">{address}</span>}
    </span>
  );
}

/** Mail the person sent: from the Sent folder, or from one of their addresses. */
function mine(item: ListItem, own: ReadonlySet<string>): boolean {
  const from = item.from?.address?.toLowerCase();
  return item.role === "sent" || (from !== undefined && own.has(from));
}

/** Who a row is about: the sender, or for mail one sent, its first recipient. */
function correspondent(item: ListItem, own: ReadonlySet<string>) {
  return mine(item, own) && item.to.length > 0 ? item.to[0] : item.from;
}

/** "Lena Okafor", or for mail one sent, "to Lena Okafor, Bob" (summaries carry the first three). */
function who(item: ListItem, own: ReadonlySet<string>): string {
  if (!mine(item, own) || item.to.length === 0) return personName(item.from);
  const people = peopleShort(item.to.slice(0, 2));
  return item.to.length > 2 ? t("to {people} and others", { people }) : t("to {people}", { people });
}

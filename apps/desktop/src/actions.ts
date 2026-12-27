import {
  type MarkResult,
  type MoveResult,
  archiveMessages,
  conversationIds,
  copyMessages,
  deleteForever,
  moveMessages,
  muteMessages,
  prioritizeMessages,
  pinMessages,
  remindMessages,
  setAside,
  setFlags,
  trashMessages,
} from "./accounts";
import { t, tn } from "./i18n";
import { type BaseSet, OTHER_APP_KEYS, baseOf } from "./keysets";
import { type KeySet, getPrefs } from "./prefs";
import type { Person } from "./accounts";
import { type Draft, againDraft, forwardDraft, replyDraft } from "./compose";
import type { ConfirmRequest } from "./Confirm";
import type { IconName } from "./icons";
import type { Anchor } from "./Menu";
import { type Shortcuts, keyText } from "./shortcuts";
import { setSender } from "./smart";
import { snoozeMessages } from "./snooze";

/** The messages an action applies to, and what they have in common. */
export interface Target {
  ids: number[];
  /** The message, when there is exactly one: replying and forwarding need it. */
  single: number | null;
  /** The account they all belong to, if they do: moving needs it. */
  accountId: string | null;
  /** The folder they are all in, if they are: not offered as a place to move to. */
  mailboxId: number | null;
  /** All read. */
  seen: boolean;
  /** All flagged. */
  flagged: boolean;
  /** All in Trash or Junk, where deleting is for good. */
  disposable: boolean;
  /** All pinned. */
  pinned: boolean;
  /** Its conversation is muted. */
  muted?: boolean;
  /** Its conversation was made a priority. */
  priority?: boolean;
  /** The one message is mail the person sent (in a Sent folder): Send again is offered. */
  sent?: boolean;
  /** All set aside. */
  aside: boolean;
  /** All snoozed. */
  snoozed: boolean;
  /** All waiting for a reply, with a reminder set. */
  reminding: boolean;
  /** Some are reminders that came due, shown in the inbox. */
  reminded: boolean;
  /** One newsletter or notification: Unsubscribe is offered, naming who sent it. */
  unsubscribe?: { from: Person | null } | null;
  /** All Done mail shown in the inbox (Show Done): Done takes them back to it. */
  done?: boolean;
  /**
   * Rows of the list, or the message open in the reader: Done, Delete, Move,
   * Junk and Mark read cover the rest of each one's conversation in its
   * folder too. Not for one message of a conversation (a card's ⋯).
   */
  conversation?: boolean;
  /**
   * In a conversation of several messages, Delete says what goes: a card's ⋯
   * deletes that message, the toolbar the conversation (#546). Absent when
   * there is only one message to delete.
   */
  scope?: "message" | "conversation";
  /** Senders still to screen among them (New senders): Done accepts them first, "accept and Done". */
  accept?: { accountId: string; address: string }[];
}

/** Accept new senders: their mail goes to People from then on. */
const acceptSenders = (senders: { accountId: string; address: string }[]) =>
  Promise.all(senders.map((sender) => setSender(sender.accountId, sender.address, { policy: "people", priority: false })));

/** The senders of these New senders mail, once each: Done accepts them. */
export function newSendersOf(
  messages: { accountId: string; section?: string | null; from: Person | null }[],
): { accountId: string; address: string }[] {
  const seen = new Map<string, { accountId: string; address: string }>();
  for (const message of messages) {
    const address = message.from?.address;
    if (message.section !== "new_senders" || !address) continue;
    seen.set(`${message.accountId} ${address.toLowerCase()}`, { accountId: message.accountId, address });
  }
  return [...seen.values()];
}

/** What actions need from the app around them. */
export interface ActionHost {
  /** Open the composer on a draft being started. */
  compose: (start: Promise<Draft>) => void;
  /** The messages left their folder; `result.undo` reverses it when it can be. */
  moved: (ids: number[], result: MoveResult | null) => void;
  /** A mark changed (pin) and the messages stay where they are; `result.undo` reverses it. */
  marked: (result: MarkResult) => void;
  failed: (error: unknown) => void;
  confirm: (request: ConfirmRequest) => Promise<boolean>;
  /** Ask which of the account's folders to move (or copy) to, other than `current`: its id, or null if cancelled. */
  pickFolder: (accountId: string, current: number | null, anchor: Anchor | null, purpose?: "move" | "copy") => Promise<number | null>;
  /** Copies are on their way to a folder: say so. Without it, there is no Copy to. */
  copied?: (count: number, mailboxId: number) => void;
  /** Ask until when to snooze: a time (Unix ms), "someday", or null if cancelled. */
  /** A time to snooze until, and whether it comes back quietly; `null` if none was chosen. */
  pickSnooze: (anchor: Anchor | null) => Promise<{ until: number | "someday"; quiet: boolean } | null>;
  /** Ask when to be reminded if nobody replies: a time (Unix ms), or null if cancelled. */
  pickReminder: (anchor: Anchor | null) => Promise<number | null>;
  /** The account's Junk folder, if it has one (for Mark as junk). */
  junkFolder?: (accountId: string) => number | null;
  /** Whether the account has labels (Gmail). */
  hasLabels?: (accountId: string) => boolean;
  /** Add or remove the account's labels on these messages. */
  pickLabels?: (ids: number[], accountId: string, anchor: Anchor | null) => void;
  /** Leave the mailing list a message came from, after asking. */
  unsubscribe?: (id: number, from: Person | null) => void;
  /** The account's inbox (for Back to inbox, on Done mail). */
  inboxFolder?: (accountId: string) => number | null;
}

export type ActionId =
  | "reply"
  | "replyAll"
  | "forward"
  | "again"
  | "unread"
  | "read"
  | "flag"
  | "pin"
  | "snooze"
  | "remind"
  | "aside"
  | "archive"
  | "move"
  | "junk"
  | "delete"
  | "unsubscribe"
  | "label"
  | "copy"
  | "mute"
  | "priority";

export interface Action {
  id: ActionId;
  label: string;
  icon: IconName;
  /** The keyboard shortcuts that run it. */
  keys: string[];
  /** False for the half of a toggle that does not apply (Mark read on a read message). */
  shown: boolean;
  danger?: boolean;
  run: (anchor?: Anchor | null) => void;
}

/** Each action's keys in each full key set (Settings › Shortcuts); another mail app's differ from the standard ones. */
const ACTION_KEYS: Record<BaseSet, Record<ActionId, string[]>> = {
  standard: {
    reply: ["Shift+R"],
    replyAll: ["r"],
    forward: ["f"],
    again: ["Mod+Shift+J"],
    unread: ["u"],
    read: ["u"],
    flag: ["i"],
    pin: ["d"],
    snooze: ["s"],
    remind: [],
    aside: ["g"],
    archive: ["e"],
    move: ["Mod+Shift+M"],
    junk: ["Shift+1"],
    delete: ["Delete", "Backspace"],
    unsubscribe: [],
    label: ["l"],
    copy: [],
    mute: [],
    priority: [],
  },
  classic: {
    reply: ["r"],
    replyAll: ["a"],
    forward: ["f"],
    again: [],
    unread: ["Shift+U"],
    read: ["Shift+I"],
    flag: ["s"],
    pin: ["p"],
    snooze: ["b"],
    remind: ["Shift+R"],
    aside: ["Shift+A"],
    archive: ["e"],
    move: ["v"],
    junk: ["!"],
    delete: ["#", "Delete"],
    unsubscribe: [],
    label: ["l"],
    copy: [],
    mute: ["m"],
    priority: [],
  },
};

/** Each action's keys: the key set's, or the ones the person chose instead. */
export function keysFor(set: KeySet, mine: Record<string, string[]>): Record<ActionId, string[]> {
  const keys = { ...ACTION_KEYS[baseOf(set)] };
  const own = OTHER_APP_KEYS[set];
  for (const id of Object.keys(keys) as ActionId[]) {
    const chosen = mine[id] ?? own?.[id];
    if (Array.isArray(chosen)) keys[id] = chosen;
  }
  return keys;
}

/** The message actions whose keys can be changed, as Settings › Shortcuts names them. */
export const KEYED_ACTIONS: { id: ActionId; label: string; icon: IconName }[] = [
  { id: "archive", label: t("Done (archive)"), icon: "archive" },
  { id: "delete", label: t("Delete"), icon: "trash" },
  { id: "reply", label: t("Reply"), icon: "reply" },
  { id: "replyAll", label: t("Reply all"), icon: "replyAll" },
  { id: "forward", label: t("Forward"), icon: "forward" },
  { id: "again", label: t("Send again"), icon: "send" },
  { id: "read", label: t("Mark read"), icon: "mailOpen" },
  { id: "unread", label: t("Mark unread"), icon: "mail" },
  { id: "flag", label: t("Flag or unflag"), icon: "flag" },
  { id: "pin", label: t("Pin or unpin"), icon: "pin" },
  { id: "snooze", label: t("Snooze"), icon: "clock" },
  { id: "remind", label: t("Remind me if nobody replies"), icon: "bell" },
  { id: "aside", label: t("Set aside"), icon: "aside" },
  { id: "move", label: t("Move to a folder"), icon: "move" },
  { id: "copy", label: t("Copy to a folder"), icon: "copy" },
  { id: "label", label: t("Labels (Gmail)"), icon: "tag" },
  { id: "junk", label: t("Mark as junk"), icon: "junk" },
  { id: "mute", label: t("Mute the conversation"), icon: "bellOff" },
  { id: "priority", label: t("Make the conversation a priority"), icon: "bolt" },
  { id: "unsubscribe", label: t("Unsubscribe"), icon: "unsubscribe" },
];

/** An action's name with its first key, for a tooltip. */
export const actionTitle = (action: Action) =>
  action.keys.length > 0 ? `${action.label} (${keyText(action.keys[0])})` : action.label;

/**
 * Everything that can be done to some messages. The reading pane's toolbar,
 * the list's hover buttons, the right-click menu and the keyboard shortcuts
 * are all made from this one list.
 */
export function messageActions(target: Target, host: ActionHost): Action[] {
  const { ids } = target;
  // What leaves the folder or is marked read: with the rest of each conversation
  // there, so a Done leaves nothing of it behind. `host.moved` still gets the rows.
  const all = (): Promise<number[]> => (target.conversation ? conversationIds(ids) : Promise.resolve(ids));
  const flags = (change: { seen?: boolean; flagged?: boolean }) => {
    (change.seen === undefined ? Promise.resolve(ids) : all()).then((list) => setFlags(list, change)).catch(host.failed);
  };
  const move = (start: () => Promise<MoveResult>) => {
    start()
      .then((result) => host.moved(ids, result))
      .catch(host.failed);
  };

  const keys = keysFor(getPrefs().keySet, getPrefs().myKeys);
  // A key that both marks read and unread belongs to the half that shows.
  const half = (id: "unread" | "read", shown: boolean) =>
    shown ? keys[id] : keys[id].filter((key) => !keys[id === "read" ? "unread" : "read"].includes(key));

  const actions: Action[] = [];
  if (target.single !== null) {
    const id = target.single;
    actions.push(
      { id: "reply", label: t("Reply"), icon: "reply", keys: keys.reply, shown: true, run: () => host.compose(replyDraft(id, false)) },
      { id: "replyAll", label: t("Reply all"), icon: "replyAll", keys: keys.replyAll, shown: true, run: () => host.compose(replyDraft(id, true)) },
      { id: "forward", label: t("Forward"), icon: "forward", keys: keys.forward, shown: true, run: () => host.compose(forwardDraft(id)) },
      { id: "again", label: t("Send again"), icon: "send", keys: keys.again, shown: target.sent === true, run: () => host.compose(againDraft(id)) },
    );
  }
  actions.push(
    // Drawn as the row's dot: a ring on read mail, filled on unread mail.
    { id: "unread", label: t("Mark unread"), icon: "circle", keys: half("unread", target.seen), shown: target.seen, run: () => flags({ seen: false }) },
    { id: "read", label: t("Mark read"), icon: "circleFilled", keys: half("read", !target.seen), shown: !target.seen, run: () => flags({ seen: true }) },
    {
      id: "flag",
      label: target.flagged ? t("Unflag") : t("Flag"),
      icon: target.flagged ? "flagFilled" : "flag",
      keys: keys.flag,
      shown: true,
      run: () => flags({ flagged: !target.flagged }),
    },
    {
      id: "pin",
      label: target.pinned ? t("Unpin") : t("Pin"),
      icon: target.pinned ? "pinFilled" : "pin",
      keys: keys.pin,
      shown: true,
      run: () => {
        pinMessages(ids, !target.pinned).then(host.marked).catch(host.failed);
      },
    },
    {
      id: "mute",
      label: target.muted ? t("Unmute conversation") : t("Mute conversation"),
      icon: target.muted ? "bell" : "bellOff",
      keys: keys.mute,
      shown: true,
      // The whole conversation: new mail in it tells of nothing from then on.
      run: () => {
        all()
          .then((list) => muteMessages(list, !target.muted))
          .then(host.marked)
          .catch(host.failed);
      },
    },
    {
      id: "priority",
      label: target.priority ? t("No longer a priority") : t("Make the conversation a priority"),
      icon: target.priority ? "boltFilled" : "bolt",
      keys: keys.priority,
      shown: true,
      // The whole conversation, and what comes in it later: in Priority, whoever sends it.
      run: () => {
        all()
          .then((list) => prioritizeMessages(list, !target.priority))
          .then(host.marked)
          .catch(host.failed);
      },
    },
    {
      id: "snooze",
      label: target.snoozed ? t("Unsnooze") : t("Snooze…"),
      icon: "clock",
      keys: keys.snooze,
      shown: true,
      run: (anchor) => {
        // Snoozed or set aside, a message leaves the inbox: as for a move, the next one opens.
        const left = (result: MarkResult) => host.moved(ids, { moved: result.changed, undo: result.undo });
        if (target.snoozed) {
          snoozeMessages(ids, null).then(host.marked).catch(host.failed);
          return;
        }
        void host.pickSnooze(anchor ?? null).then((picked) => {
          if (picked) snoozeMessages(ids, picked.until, picked.quiet).then(left).catch(host.failed);
        });
      },
    },
    {
      id: "remind",
      label: target.reminding ? t("No reminder") : t("Remind me…"),
      icon: "bell",
      keys: keys.remind,
      shown: true,
      run: (anchor) => {
        if (target.reminding) {
          remindMessages(ids, null).then(host.marked).catch(host.failed);
          return;
        }
        // A reminder that came due leaves the inbox again until the new time.
        const after = (result: MarkResult) =>
          target.reminded ? host.moved(ids, { moved: result.changed, undo: result.undo }) : host.marked(result);
        void host.pickReminder(anchor ?? null).then((at) => {
          if (at !== null) remindMessages(ids, at).then(after).catch(host.failed);
        });
      },
    },
    {
      id: "aside",
      label: target.aside ? t("Back to inbox") : t("Set aside"),
      icon: "aside",
      keys: keys.aside,
      shown: true,
      run: () => {
        setAside(ids, !target.aside)
          .then((result) =>
            target.aside ? host.marked(result) : host.moved(ids, { moved: result.changed, undo: result.undo }),
          )
          .catch(host.failed);
      },
    },
    {
      id: "archive",
      label: t("Archive"),
      icon: "archive",
      keys: keys.archive,
      shown: true,
      // Settings › General: archiving a pinned message can also unpin it.
      // New senders are accepted first: Done on their mail is "accept and Done".
      run: () =>
        move(() =>
          acceptSenders(target.accept ?? []).then(() =>
            target.pinned && getPrefs().pinnedArchive === "unpin"
              ? pinMessages(ids, false).then(all).then(archiveMessages)
              : all().then(archiveMessages),
          ),
        ),
    },
  );
  if (target.accountId !== null) {
    const account = target.accountId;
    actions.push({
      id: "move",
      label: t("Move to…"),
      icon: "move",
      keys: keys.move,
      shown: true,
      run: (anchor) => {
        void host.pickFolder(account, target.mailboxId, anchor ?? null).then((folder) => {
          if (folder !== null) move(() => all().then((list) => moveMessages(list, folder)));
        });
      },
    });
    // A copy in another folder, the message staying where it is. Gmail has labels for that.
    if (host.copied && !host.hasLabels?.(account)) {
      const copied = host.copied;
      actions.push({
        id: "copy",
        label: t("Copy to…"),
        icon: "copy",
        keys: keys.copy,
        shown: true,
        run: (anchor) => {
          void host.pickFolder(account, target.mailboxId, anchor ?? null, "copy").then((folder) => {
            if (folder === null) return;
            all()
              .then((list) => copyMessages(list, folder))
              .then((result) => copied(result.copied, folder))
              .catch(host.failed);
          });
        },
      });
    }
    // Junk is a move to the account's Junk folder, when it has one and they are not there already.
    const junk = host.junkFolder?.(account) ?? null;
    if (junk !== null && junk !== target.mailboxId) {
      actions.push({
        id: "junk",
        label: t("Mark as junk"),
        icon: "junk",
        keys: keys.junk,
        shown: true,
        run: () => move(() => all().then((list) => moveMessages(list, junk))),
      });
    }
  }
  // Gmail: labels, each a copy in the label's folder (ADR-0009 §6).
  if (target.accountId !== null && host.hasLabels?.(target.accountId) && host.pickLabels) {
    const [account, pick] = [target.accountId, host.pickLabels];
    actions.push({ id: "label", label: t("Label…"), icon: "tag", keys: keys.label, shown: true, run: (anchor) => pick(ids, account, anchor ?? null) });
  }
  if (target.single !== null && target.unsubscribe && host.unsubscribe) {
    const [id, from, leave] = [target.single, target.unsubscribe.from, host.unsubscribe];
    actions.push({ id: "unsubscribe", label: t("Unsubscribe…"), icon: "unsubscribe", keys: keys.unsubscribe, shown: true, run: () => leave(id, from) });
  }
  actions.push({
    id: "delete",
    label: deleteLabel(target),
    icon: "trash",
    keys: keys.delete,
    shown: true,
    danger: target.disposable,
    run: () => {
      if (!target.disposable) {
        move(() => all().then(trashMessages));
        return;
      }
      // Counted with the rest of their conversations, so the question says how many go.
      void all()
        .then(async (list) => {
          const ok = await host.confirm({
            title: tn(list.length, "Delete this message for good?", "Delete {count} messages for good?"),
            body: tn(list.length, "It is removed from the server. This cannot be undone.", "They are removed from the server. This cannot be undone."),
            confirm: t("Delete forever"),
            danger: true,
          });
          if (!ok) return;
          await deleteForever(list);
          host.moved(ids, null);
        })
        .catch(host.failed);
    },
  });
  // Show Done: on Done mail, Done (E) takes it back to the inbox.
  const inbox = target.done && target.accountId !== null ? (host.inboxFolder?.(target.accountId) ?? null) : null;
  const archive = actions.findIndex((action) => action.id === "archive");
  if (inbox !== null && archive !== -1) {
    actions[archive] = { ...actions[archive], label: t("Back to inbox"), icon: "inbox", run: () => move(() => moveMessages(ids, inbox)) };
  }
  // Their keys act on the whole conversation: not shown beside what acts on one message.
  if (target.scope === "message") {
    return actions.map((action) => (COVERS_CONVERSATION.includes(action.id) ? { ...action, keys: [] } : action));
  }
  return actions;
}

/** Delete, naming what goes when the conversation has other messages. */
function deleteLabel({ scope, disposable }: Target): string {
  if (scope === "message") return disposable ? t("Delete this message forever") : t("Delete this message");
  if (scope === "conversation") return disposable ? t("Delete the conversation forever") : t("Delete the conversation");
  return disposable ? t("Delete forever") : t("Delete");
}

/** What covers the rest of the conversation too from the toolbar or by its key, but not from a card's ⋯. */
const COVERS_CONVERSATION: ActionId[] = ["archive", "delete", "move", "copy", "junk", "read", "unread"];

/** The shown actions with these ids, in this order. */
export function choose(actions: Action[], ...ids: ActionId[]): Action[] {
  return ids.flatMap((id) => actions.filter((action) => action.id === id && action.shown));
}

/** The actions' keyboard shortcuts, for `useShortcuts`. */
export function actionKeys(actions: Action[]): Shortcuts {
  const keys: Shortcuts = {};
  for (const action of actions) {
    for (const key of action.keys) keys[key] = () => action.run(null);
  }
  return keys;
}

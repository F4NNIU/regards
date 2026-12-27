import { type MouseEvent, type Ref, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  type MailboxSummary,
  type MessageDetail,
  type Person,
  type Role,
  type ThreadDraft,
  type ThreadUnsent,
  type ThreadEntry,
  conversationIds,
  getMessage,
  getThread,
  messageHtmlUrl,
  setFlags,
} from "./accounts";
import { type Action, type Target, actionKeys, actionTitle, choose, newSendersOf } from "./actions";
import { AttachmentTiles } from "./AttachmentTiles";
import { FindBar } from "./FindBar";
import { InvitationCard } from "./InvitationCard";
import { Avatar } from "./Avatar";
import { useChanges } from "./changes";
import { fullDate, peopleFull, peopleShort, personName } from "./format";
import { Icon } from "./icons";
import type { ListItem } from "./mail";
import { type Anchor, type MenuEntry, anchorOf } from "./Menu";
import { MARK_READ_AFTER, STEP_DWELL, getPrefs, usePrefs } from "./prefs";
import { senderImages, setSenderImages } from "./smart";
import { asMarkdown, goesTo, printMessage, printMessages, textParts } from "./messageText";
import { type OutboxHost, OutboxStatus, useCountdown } from "./OutboxList";
import { rememberOpened } from "./recent-opened";
import { openUrl } from "./background";
import { useDark } from "./theme";
import { SourceDialog } from "./SourceDialog";
import { useShortcuts, withKey } from "./shortcuts";
import { useSteadyScroll } from "./steadyScroll";
import { appLocale, t, tn } from "./i18n";

type Load = { state: "loading" } | { state: "ready"; detail: MessageDetail } | { state: "failed"; message: string };

const disposable = (role: Role | null | undefined) => role === "trash" || role === "junk";

/** How tall a message's frame may grow, against pages that grow with it (`100vh`). */
const MAX_FRAME_HEIGHT = 30_000;

/** The command palette for these actions, with any extra entries (a message's own view options). */
export type Palette = (actions: Action[], title: string, extra?: MenuEntry[]) => void;

/** The sender card for one of the thread's messages. */
export type SenderOpener = (anchor: Anchor, messageId: number, person: Person) => void;

/** One message with its body, kept current (the body is cached, so refreshing is cheap). */
function useDetail(id: number, enabled: boolean): Load {
  const [load, setLoad] = useState<Load>({ state: "loading" });
  useEffect(() => {
    if (!enabled) return;
    let current = true;
    setLoad({ state: "loading" });
    getMessage(id)
      .then((detail) => current && setLoad({ state: "ready", detail }))
      .catch((error: unknown) => current && setLoad({ state: "failed", message: String(error) }));
    return () => {
      current = false;
    };
  }, [id, enabled]);
  const refresh = useCallback(() => {
    if (!enabled) return;
    getMessage(id)
      .then((detail) => setLoad((now) => (now.state === "ready" ? { state: "ready", detail } : now)))
      .catch(() => {});
  }, [id, enabled]);
  useChanges(refresh);
  return load;
}

/** Up to two names, then "+N": "Ada, Bob +3". */
function recipients(people: Person[]): string {
  if (people.length === 0) return "";
  const names = people.slice(0, 2).map((person) => personName(person));
  return people.length > 2 ? `${names.join(", ")} +${people.length - 2}` : names.join(", ");
}

/**
 * The open message and the rest of its conversation, oldest first, as cards.
 * The open one is expanded; the others are one line each until clicked.
 */
export function ReadingPane({
  item,
  folders,
  mode,
  actionsFor,
  onPalette,
  onSender,
  onAssistant,
  assistant,
  onClose,
  onStep,
  labels = [],
  onLabel,
  onDraft,
  outbox,
  onOwnWindow,
  stepped = false,
}: {
  item: ListItem;
  /** The folders of the message's account. */
  folders: MailboxSummary[];
  /** "single": the message is shown in place of the list, with a way back. */
  mode: "single" | "split";
  actionsFor: (target: Target) => Action[];
  onPalette: Palette;
  onSender?: SenderOpener;
  /** Ask the assistant about a message; absent while it is off. */
  onAssistant?: (messageId: number, kind: "summary" | "reply") => void;
  /** The assistant's button at the bar's end, named for its provider ("Claude"), with its menu. */
  assistant?: { name: string; onMenu: (anchor: Anchor) => void };
  onClose: () => void;
  /** The next (1) or previous (-1) message of the list, when the list is not beside it. */
  onStep?: (by: number) => void;
  /** Its Gmail labels, each opening its folder. */
  labels?: { id: number; name: string }[];
  onLabel?: (id: number) => void;
  /** Go on writing a reply being written in the conversation (its draft). */
  onDraft?: (id: number) => void;
  /** Act on a reply that has not gone out yet, as in the Outbox. */
  outbox?: OutboxHost;
  /** Open the conversation in a window of its own; absent in that window. */
  onOwnWindow?: () => void;
  /** Opened by stepping through the list with the keyboard: read only if one stays. */
  stepped?: boolean;
}) {
  const load = useDetail(item.id, true);
  const [thread, setThread] = useState<ThreadEntry[]>([]);
  const [drafts, setDrafts] = useState<ThreadDraft[]>([]);
  const [unsent, setUnsent] = useState<ThreadUnsent[]>([]);
  const [expanded, setExpanded] = useState<Set<number>>(() => new Set([item.id]));
  const prefs = usePrefs();
  const currentCard = useRef<HTMLLIElement>(null);
  // The pane holds still while the conversation changes height (steadyScroll.ts).
  const pane = useRef<HTMLDivElement>(null);
  const threadList = useRef<HTMLOListElement>(null);
  const threadEnd = useRef<HTMLDivElement>(null);
  const threadRoom = useRef<HTMLDivElement>(null);
  const markedRead = useRef(false);

  // An opened message is marked read as Settings › General says: at once, after
  // a few seconds, or never; one only passed with the keyboard stays unread.
  useEffect(() => {
    if (load.state !== "ready" || markedRead.current || load.detail.message.seen) return;
    const after = MARK_READ_AFTER[prefs.markRead];
    if (after === null) return;
    const timer = window.setTimeout(
      () => {
        markedRead.current = true;
        // With the rest of its conversation in the folder, as a row's Mark read.
        conversationIds([item.id])
          .then((ids) => setFlags(ids, { seen: true }))
          .catch(() => {});
      },
      stepped ? Math.max(after, STEP_DWELL) : after,
    );
    return () => window.clearTimeout(timer);
  }, [load, item.id, prefs.markRead, stepped]);

  // The rest of the conversation is a nicety: without it, the message still shows.
  const loadThread = useCallback(() => {
    getThread(item.id)
      .then((result) => {
        setThread(result.messages);
        setDrafts(result.drafts ?? []);
        setUnsent(result.unsent ?? []);
      })
      .catch(() => setThread([]));
  }, [item.id]);
  useEffect(loadThread, [loadThread]);
  useChanges(loadThread);

  useEffect(() => {
    if (thread.length > 1) currentCard.current?.scrollIntoView({ block: "nearest" });
  }, [thread.length]);

  const detail = load.state === "ready" ? load.detail : null;
  // Remembered for the search page's "Recently opened".
  useEffect(() => {
    if (!detail) return;
    rememberOpened({
      link: detail.link ?? `regards://message/${detail.message.id}`,
      subject: detail.message.subject,
      from: detail.message.from,
      at: Date.now(),
    });
  }, [detail]);
  const message = detail?.message ?? item;
  const mailboxId = detail?.mailbox_id ?? item.mailboxId;
  const folder = folders.find((f) => f.id === mailboxId);
  // The toolbar acts on the conversation, as its row does; a card's ⋯ on that one message.
  const target: Target = {
    conversation: true,
    scope: thread.filter((entry) => entry.mailbox_id === mailboxId).length > 1 ? "conversation" : undefined,
    ids: [item.id],
    single: item.id,
    accountId: item.accountId,
    mailboxId,
    seen: message.seen,
    flagged: message.flagged,
    disposable: disposable(folder?.role ?? item.role),
    pinned: message.pinned,
    muted: message.muted === true,
    priority: message.priority === true,
    sent: (folder?.role ?? item.role) === "sent",
    aside: message.aside,
    snoozed: message.snoozed_until !== null,
    reminding: message.remind_at !== null,
    reminded: message.reminded,
    unsubscribe: message.section === "newsletters" || message.section === "notifications" ? { from: message.from } : null,
    done: item.done === true,
    accept: newSendersOf([{ accountId: item.accountId, section: message.section, from: message.from }]),
  };
  const actions = actionsFor(target);
  const done = choose(actions, "archive")[0];
  const subject = message.subject || "(no subject)";
  const standard = prefs.keySet === "standard";
  useShortcuts({
    Escape: onClose,
    ...(onStep ? { next: () => onStep(1), previous: () => onStep(-1) } : {}),
    ...(onStep && standard ? { ArrowRight: () => onStep(1), ArrowLeft: () => onStep(-1) } : {}),
    ...(load.state === "ready" ? actionKeys(actions) : {}),
    ...(load.state === "ready" ? { print: () => printMessage(load.detail) } : {}),
  });

  const entries: ThreadEntry[] =
    thread.some((entry) => entry.message.id === item.id)
      ? thread
      : [{ message, mailbox_id: mailboxId, mailbox_name: folder?.name ?? "", mailbox_role: folder?.role ?? null }];

  // Settings › General: older messages folded to one line, or all open.
  const steady = useSteadyScroll({ pane, thread: threadList, end: threadEnd, room: threadRoom, roomy: entries.length > 1, live: load.state !== "failed" });
  const allIds = entries.map((entry) => entry.message.id).join(",");
  useEffect(() => {
    if (!prefs.collapseOlder && allIds) setExpanded(new Set(allIds.split(",").map(Number)));
  }, [prefs.collapseOlder, allIds]);

  // Every message of the conversation open, or the older ones folded again (Shift+O, o unless changed).
  const conversation =
    entries.length > 1
      ? {
          openAll: () => {
            steady.hold(item.id);
            setExpanded(new Set(entries.map((entry) => entry.message.id)));
          },
          foldOlder: () => {
            steady.hold(item.id);
            setExpanded(new Set([item.id]));
          },
          // Every message's text, oldest first; one that cannot be loaded is left out.
          print: () =>
            void Promise.allSettled(entries.map((entry) => getMessage(entry.message.id))).then((loaded) => {
              const details = loaded.flatMap((result) => (result.status === "fulfilled" ? [result.value] : []));
              if (details.length > 0) printMessages(details, subject);
            }),
        }
      : undefined;
  useShortcuts(conversation ? { openAll: conversation.openAll, foldOlder: conversation.foldOlder } : {});

  // A card opened or folded keeps its head where it was on screen.
  const toggle = (id: number) => {
    steady.hold(id);
    setExpanded((now) => {
      const next = new Set(now);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };
  const { settle } = steady;
  useLayoutEffect(() => settle(), [expanded, drafts.length, unsent.length, entries.length, settle]);

  const tool = (action: Action) => (
    <button
      key={action.id}
      type="button"
      className="icon-btn"
      title={actionTitle(action)}
      aria-label={action.label}
      aria-pressed={action.id === "flag" ? message.flagged : action.id === "pin" ? message.pinned : undefined}
      disabled={load.state !== "ready"}
      onClick={(event) => action.run(anchorOf(event.currentTarget, "end"))}
    >
      <Icon name={action.icon} size={17} />
    </button>
  );

  return (
    <section className={`reader ${mode}`} aria-label={t("Message")}>
      <header className="reader-bar" role="toolbar" aria-label={t("Message actions")} data-tauri-drag-region>
        <div className="segmented">
          <button
            type="button"
            title={mode === "single" ? t("Back to the list (Esc)") : t("Close (Esc)")}
            aria-label={mode === "single" ? t("Back to the list") : t("Close")}
            onClick={onClose}
          >
            <Icon name={mode === "single" ? "back" : "close"} size={14} />
          </button>
          {done && (
            <button
              type="button"
              title={t("Done: {action}", { action: actionTitle(done) })}
              aria-label={done.label}
              disabled={load.state !== "ready"}
              onClick={() => done.run(null)}
            >
              <Icon name="check" size={14} />
            </button>
          )}
        </div>
        <div className="reader-tools">
          {choose(actions, "delete", "flag", "unread", "read", "pin", "aside", "snooze", "label", "unsubscribe").map(tool)}
          <button
            type="button"
            className="icon-btn"
            title={withKey(t("More"), "commands")}
            aria-label={t("More")}
            disabled={load.state !== "ready"}
            onClick={() => onPalette(actions, subject)}
          >
            <Icon name="more" size={17} />
          </button>
        </div>
        {assistant && (
          <button
            type="button"
            className="reader-ask"
            title={t("Ask {assistant} about this conversation", { assistant: assistant.name })}
            aria-label={t("Ask {assistant}", { assistant: assistant.name })}
            aria-haspopup="true"
            disabled={load.state !== "ready"}
            onClick={(event) => assistant.onMenu(anchorOf(event.currentTarget, "end"))}
          >
            <Icon name="agent" size={15} />
            <span className="reader-ask-name">{assistant.name}</span>
            <Icon name="chevronDown" size={12} />
          </button>
        )}
      </header>
      <div className="reader-scroll" ref={pane}>
        <h1 className="reader-subject">{subject}</h1>
        {labels.length > 0 && (
          <div className="reader-labels" aria-label={t("Labels")}>
            {labels.map((label) => (
              <button
                key={label.id}
                type="button"
                className="label-chip"
                title={t("Open {name}", { name: label.name })}
                onClick={() => onLabel?.(label.id)}
              >
                {label.name}
              </button>
            ))}
          </div>
        )}
        {load.state === "failed" ? (
          <p className="error reader-error" role="alert">{load.message}</p>
        ) : (
          <ol className="thread" ref={threadList}>
            {entries.map((entry) => {
              const current = entry.message.id === item.id;
              return (
                <ThreadMessage
                  key={entry.message.id}
                  ref={current ? currentCard : undefined}
                  entry={entry}
                  accountId={item.accountId}
                  detail={current ? load : null}
                  expanded={expanded.has(entry.message.id)}
                  otherFolder={entry.mailbox_id !== mailboxId}
                  onToggle={() => toggle(entry.message.id)}
                  actionsFor={actionsFor}
                  onPalette={onPalette}
                  onSender={onSender}
                  conversation={conversation}
                  onAssistant={onAssistant}
                  onOwnWindow={onOwnWindow}
                />
              );
            })}
          </ol>
        )}
        {unsent.length > 0 && outbox && <UnsentReplies unsent={unsent} host={outbox} />}
        {drafts.length > 0 && onDraft && (
          // Replies being written here, not sent yet: where they will go, under the conversation.
          <ul className="thread-drafts" aria-label={t("Replies being written")}>
            {drafts.map((draft) => (
              <li key={draft.id}>
                <button type="button" className="draft-card" onClick={() => onDraft(draft.id)}>
                  <span className="draft-head">
                    <span className="chip draft-chip">
                      <Icon name="draft" size={12} />
                      {t("Draft")}
                    </span>
                    <span className="draft-to">{draft.to.length > 0 ? t("to {people}", { people: peopleShort(draft.to) }) : t("no recipient yet")}</span>
                    <time className="when">{fullDate(draft.updated_at)}</time>
                  </span>
                  <span className="draft-preview">{draft.preview || t("Nothing written yet")}</span>
                  <span className="draft-open">{t("Continue writing")}</span>
                </button>
              </li>
            ))}
          </ul>
        )}
        <div ref={threadEnd} />
        {/* Room for the last message to be read from the top, as the others can. */}
        <div ref={threadRoom} className="reader-room" aria-hidden="true" />
      </div>
    </section>
  );
}

/** Replies in the Outbox, under the conversation they answer: when each goes, or why it did not (#545). Exported for its tests. */
export function UnsentReplies({ unsent, host }: { unsent: ThreadUnsent[]; host: OutboxHost }) {
  const now = useCountdown(unsent.map(({ entry }) => entry));
  return (
    <ul className="thread-drafts" aria-label={t("Replies not sent yet")}>
      {unsent.map(({ entry, preview }) => (
        <li key={entry.id} className="draft-card unsent-card">
          <span className="draft-head">
            <span className="chip draft-chip">
              <Icon name="send" size={12} />
              {t("Outbox")}
            </span>
            <span className="draft-to">{t("to {people}", { people: peopleShort(entry.recipients) })}</span>
          </span>
          {preview && <span className="draft-preview">{preview}</span>}
          <OutboxStatus entry={entry} now={now} {...host} />
        </li>
      ))}
    </ul>
  );
}

/** One message of a conversation: folded to a line, or open with its head and body. Exported for its tests. */
export function ThreadMessage({
  ref,
  entry,
  accountId,
  detail: given,
  expanded,
  otherFolder,
  onToggle,
  actionsFor,
  onPalette,
  onSender,
  conversation,
  onAssistant,
  onOwnWindow,
}: {
  ref?: Ref<HTMLLIElement>;
  entry: ThreadEntry;
  accountId: string;
  /** The open message's body, loaded by the pane; null for the others, which load their own. */
  detail: Load | null;
  expanded: boolean;
  /** In another folder than the open message (a reply in Sent, say). */
  otherFolder: boolean;
  /** Expand or collapse: every card folds, the only one of a conversation too (#400). */
  onToggle: () => void;
  actionsFor: (target: Target) => Action[];
  onPalette: Palette;
  onSender?: SenderOpener;
  /** A conversation of several messages: open them all, or fold the older ones. */
  conversation?: { openAll: () => void; foldOlder: () => void; print: () => void };
  onAssistant?: (messageId: number, kind: "summary" | "reply") => void;
  onOwnWindow?: () => void;
}) {
  const own = useDetail(entry.message.id, given === null && expanded);
  const load = given ?? own;
  const [showText, setShowText] = useState(false);
  const dark = useDark();
  // Settings › General: images from the web load in every message, or only when asked.
  const [allowRemote, setAllowRemote] = useState(() => getPrefs().remoteImages);
  const [details, setDetails] = useState(false);
  const [source, setSource] = useState(false);
  // Find in this message (Ctrl+Shift+F), the open one's only: in its frame, or its text here.
  const [finding, setFinding] = useState(false);
  const textBody = useRef<HTMLPreElement>(null);
  useShortcuts(given !== null && given.state === "ready" ? { find: () => setFinding(true) } : {});
  // The HTML frame is as tall as the message: its own script says how tall (mail_frame.rs).
  // It also passes on keys pressed in the message, and where the link under the pointer goes.
  const frame = useRef<HTMLIFrameElement>(null);
  const [frameHeight, setFrameHeight] = useState<number | null>(null);
  const [linkGoes, setLinkGoes] = useState<string | null>(null);
  useEffect(() => setLinkGoes(null), [entry.message.id]);
  useEffect(() => {
    const heard = (event: MessageEvent) => {
      if (!frame.current || event.source !== frame.current.contentWindow) return;
      const data = event.data as { regardsMailHeight?: unknown; regardsMailKey?: unknown; regardsMailLink?: unknown } | null;
      const height = data?.regardsMailHeight;
      if (typeof height === "number" && Number.isFinite(height)) {
        setFrameHeight(Math.min(Math.max(Math.ceil(height), 40), MAX_FRAME_HEIGHT));
      }
      const key = data?.regardsMailKey as Record<string, unknown> | undefined;
      if (key && typeof key.key === "string") {
        // As if pressed here: the shortcuts decide, as for any key.
        window.dispatchEvent(
          new KeyboardEvent("keydown", {
            key: key.key,
            code: typeof key.code === "string" ? key.code : "",
            ctrlKey: key.ctrlKey === true,
            metaKey: key.metaKey === true,
            shiftKey: key.shiftKey === true,
            altKey: key.altKey === true,
            modifierAltGraph: key.altGraph === true,
            cancelable: true,
          }),
        );
      }
      if (data && "regardsMailLink" in data) {
        const goes = data.regardsMailLink;
        setLinkGoes(typeof goes === "string" ? goesTo(goes).slice(0, 2048) : null);
      }
    };
    window.addEventListener("message", heard);
    return () => window.removeEventListener("message", heard);
  }, []);
  const { message } = entry;
  const ready = load.state === "ready" ? load.detail : null;
  const when = fullDate(message.sent_at ?? message.received_at);
  // This sender's (or its domain's) images load: the person said so once, for all their mail.
  const [fromSender, setFromSender] = useState<boolean | null>(null);
  const trusted = fromSender ?? ready?.images_from_sender === true;
  const [imagesError, setImagesError] = useState<string | null>(null);
  const unconfirmed = ready?.sender_unconfirmed === true;
  const address = message.from?.address ?? null;
  const domain = address?.includes("@") ? `@${address.split("@")[1].toLowerCase()}` : null;
  const alwaysFrom = (who: string) => {
    setImagesError(null);
    setSenderImages(accountId, who, true).then(
      () => {
        setFromSender(true);
        setAllowRemote(true);
      },
      (failure: unknown) => setImagesError(String(failure)),
    );
  };
  const stopFrom = () => {
    setImagesError(null);
    // Allowed by address, by domain, or both: block every way it was allowed.
    senderImages(accountId)
      .then((allowed) =>
        Promise.all(
          [address?.toLowerCase(), domain]
            .filter((who): who is string => !!who && allowed.includes(who))
            .map((who) => setSenderImages(accountId, who, false)),
        ),
      )
      .then(
        () => {
          setFromSender(false);
          setAllowRemote(getPrefs().remoteImages);
        },
        (failure: unknown) => setImagesError(String(failure)),
      );
  };

  if (!expanded) {
    return (
      <li className="mail-card collapsed" ref={ref} data-message={message.id}>
        <button type="button" className="mail-line" aria-expanded={false} onClick={onToggle}>
          <Avatar person={message.from} size="sm" />
          <span className={message.seen ? "who" : "who unread"}>{personName(message.from)}</span>
          {/* The start of its text: what the folded message says, without opening it. */}
          <span className="mail-snippet">{message.preview ?? ""}</span>
          {otherFolder && entry.mailbox_name && <span className="chip">{entry.mailbox_name}</span>}
          <span className="when">{when}</span>
        </button>
      </li>
    );
  }

  const actions = actionsFor({
    scope: conversation ? "message" : undefined,
    ids: [message.id],
    single: message.id,
    accountId,
    mailboxId: ready?.mailbox_id ?? entry.mailbox_id,
    seen: ready?.message.seen ?? message.seen,
    flagged: ready?.message.flagged ?? message.flagged,
    disposable: disposable(entry.mailbox_role),
    pinned: ready?.message.pinned ?? message.pinned,
    aside: ready?.message.aside ?? message.aside,
    snoozed: (ready?.message.snoozed_until ?? message.snoozed_until) !== null,
    reminding: (ready?.message.remind_at ?? message.remind_at) !== null,
    reminded: ready?.message.reminded ?? message.reminded,
    sent: entry.mailbox_role === "sent",
  });
  // The message's own view options join its actions in the palette.
  const more = () => {
    const extra: MenuEntry[] = [];
    if (ready?.has_html) {
      extra.push({ label: showText ? t("Show formatted") : t("Show plain text"), icon: "text", onSelect: () => setShowText(!showText) });
    }
    if (ready?.has_html && ready.remote_images > 0 && !allowRemote && !trusted) {
      extra.push({ label: t("Load remote images"), icon: "image", onSelect: () => setAllowRemote(true) });
    }
    if (ready?.has_html && ready.remote_images > 0 && address && !trusted && !unconfirmed) {
      extra.push({ label: t("Always load images from {address}", { address }), icon: "image", onSelect: () => alwaysFrom(address) });
      if (domain) extra.push({ label: t("Always load images from anyone at {domain}", { domain: domain.slice(1) }), icon: "image", onSelect: () => alwaysFrom(domain) });
    }
    if (ready?.has_html && trusted) {
      extra.push({ label: t("Stop loading images from this sender"), icon: "shield", onSelect: stopFrom });
    }
    if (conversation) {
      extra.push(
        { label: t("Open every message"), icon: "expand", keys: "Shift+O", onSelect: conversation.openAll },
        { label: t("Fold the older messages"), icon: "shrink", keys: "o", onSelect: conversation.foldOlder },
      );
    }
    if (ready) {
      extra.push(
        { label: t("Find in this message…"), icon: "search", keys: "Mod+Shift+F", onSelect: () => setFinding(true) },
        ...(onOwnWindow ? [{ label: t("Open in its own window"), icon: "popOut" as const, onSelect: onOwnWindow }] : []),
        {
          label: t("Copy link"),
          icon: "link",
          onSelect: () => void navigator.clipboard?.writeText(ready.link ?? `regards://message/${message.id}`).catch(() => {}),
        },
        {
          label: t("Copy as Markdown"),
          icon: "copy",
          onSelect: () => void navigator.clipboard?.writeText(asMarkdown(ready)).catch(() => {}),
        },
        { label: t("Print…"), icon: "text", onSelect: () => printMessage(ready) },
        ...(conversation ? [{ label: t("Print the whole conversation…"), icon: "text" as const, onSelect: conversation.print }] : []),
        { label: t("See the original message"), icon: "quote", onSelect: () => setSource(true) },
      );
    }
    if (onAssistant) {
      extra.push(
        { label: t("Summarise with the assistant…"), icon: "bolt", onSelect: () => onAssistant(message.id, "summary") },
        { label: t("Draft a reply with the assistant…"), icon: "bolt", onSelect: () => onAssistant(message.id, "reply") },
      );
    }
    extra.push({ label: details ? t("Hide details") : t("Show details"), icon: "info", onSelect: () => setDetails(!details) });
    const from = message.from;
    if (onSender && from) {
      extra.push({
        label: t("The sender, and why this is here…"),
        icon: "people",
        onSelect: () => onSender({ x: window.innerWidth / 2 - 160, y: window.innerHeight / 4 }, message.id, from),
      });
    }
    onPalette(actions, message.subject || "(no subject)", extra);
  };
  const to = ready?.to ?? [];
  const cc = ready?.cc ?? [];
  const who = (
    <>
      <strong>{personName(message.from)}</strong>
      {ready && (to.length > 0 || cc.length > 0) && (
        <span className="mail-to">
          {t("to")} <span className="people">{recipients([...to, ...cc])}</span>
        </span>
      )}
    </>
  );

  // The head of an open card folds it, as the line of a folded one opens it,
  // except on its own controls: the sender's card, the details, the ⋯ menu.
  const foldFromHead = (event: MouseEvent<HTMLDivElement>) => {
    if ((event.target as HTMLElement).closest("button, a, input")) return;
    // Text selected in the head (to copy an address or a date) is not a click to fold.
    if (window.getSelection()?.toString()) return;
    onToggle();
  };

  return (
    <li className="mail-card" ref={ref} data-message={message.id}>
      {/* The folding is the sender's button's too, for the keyboard; this is the pointer's larger target. */}
      <div className="mail-head foldable" onClick={foldFromHead}>
        {onSender && message.from ? (
          <button
            type="button"
            className="mail-avatar"
            title={t("About the sender")}
            aria-label={t("About {who}", { who: personName(message.from) })}
            onClick={(event) => message.from && onSender(anchorOf(event.currentTarget), message.id, message.from)}
          >
            <Avatar person={message.from} size="sm" />
          </button>
        ) : (
          <Avatar person={message.from} size="sm" />
        )}
        <button type="button" className="mail-who" aria-expanded onClick={onToggle} title={message.from?.address ?? undefined}>
          {who}
        </button>
        {ready && (
          <button
            type="button"
            className={details ? "icon-btn small details-toggle open" : "icon-btn small details-toggle"}
            aria-expanded={details}
            aria-controls={`mail-details-${message.id}`}
            title={details ? t("Hide details") : t("Show details")}
            aria-label={details ? t("Hide details") : t("Show details")}
            onClick={() => setDetails(!details)}
          >
            <Icon name="chevronDown" size={12} />
          </button>
        )}
        {/* Where it is, when not with the open message: in Trash, what is still in the inbox (#546). */}
        {otherFolder && entry.mailbox_name && <span className="chip mail-folder">{entry.mailbox_name}</span>}
        <time className="when">{when}</time>
        <button type="button" className="icon-btn small" title={withKey(t("More"), "commands")} aria-label={t("More")} aria-haspopup="dialog" onClick={more}>
          <Icon name="more" size={15} />
        </button>
      </div>
      {details && ready && <Details detail={ready} id={`mail-details-${message.id}`} />}
      {source && (
        <SourceDialog messageId={message.id} subject={message.subject || "(no subject)"} onClose={() => setSource(false)} />
      )}
      <div className="mail-body">
        {load.state === "loading" && <p className="muted">{t("Opening…")}</p>}
        {load.state === "failed" && <p className="error" role="alert">{load.message}</p>}
        {ready && (
          <>
            {finding && <FindBar frame={frame} text={textBody} onClose={() => setFinding(false)} />}
            {given !== null && <InvitationCard messageId={message.id} sender={message.from?.address ?? null} onFailed={setImagesError} />}
            {ready.has_html && !showText && ready.remote_images > 0 && !allowRemote && !trusted && (
              <div className="notice images-notice">
                <Icon name="shield" size={16} />
                <span>
                  {tn(
                    ready.remote_images,
                    "1 remote image is blocked. It can tell the sender you opened this message.",
                    "{count} remote images are blocked. They can tell the sender you opened this message.",
                  )}
                  {unconfirmed && ` ${t("Your mail server could not confirm who sent it.")}`}
                </span>
                <button type="button" className="btn small" onClick={() => setAllowRemote(true)}>
                  {t("Load once")}
                </button>
                {address && !unconfirmed && (
                  <button type="button" className="btn small" title={t("Images from {address} load from now on", { address })} onClick={() => alwaysFrom(address)}>
                    {t("Always from this sender")}
                  </button>
                )}
              </div>
            )}
            {imagesError && <p className="error" role="alert">{imagesError}</p>}
            {ready.has_html && !showText ? (
              // Only our script, which says how tall the message is and passes on keys and
              // where links go (its page's CSP allows no other); no same-origin access, no
              // forms, popups or navigation.
              <iframe
                // Loaded again when the sender's images are allowed or blocked, or the theme changes.
                key={`${fromSender}:${dark}`}
                ref={frame}
                className={dark ? "html-body dark" : "html-body"}
                style={frameHeight === null ? undefined : { height: frameHeight }}
                sandbox="allow-scripts"
                referrerPolicy="no-referrer"
                title={t("Message content")}
                src={messageHtmlUrl(message.id, allowRemote || fromSender === true, dark)}
                onMouseLeave={() => setLinkGoes(null)}
              />
            ) : (
              <TextBody ref={textBody} text={ready.text.trim()} onFailed={setImagesError} />
            )}
            {linkGoes && ready.has_html && !showText && (
              // Where the link under the pointer goes, as a browser shows it.
              <div className="link-goes" role="status">
                <span>{linkGoes}</span>
              </div>
            )}
            <AttachmentTiles messageId={message.id} attachments={ready.attachments} spaceOpens={given !== null} />
          </>
        )}
      </div>
      {ready && (
        <div className="mail-foot">
          {choose(actions, "reply", "forward", "again").map((action) => (
            <button
              key={action.id}
              type="button"
              className="icon-btn small"
              title={actionTitle(action)}
              aria-label={action.label}
              onClick={() => action.run(null)}
            >
              <Icon name={action.icon} size={16} />
            </button>
          ))}
        </div>
      )}
    </li>
  );
}

/** A message's plain text, its web addresses as links that open in the browser. */
function TextBody({
  ref,
  text,
  onFailed,
}: {
  ref?: Ref<HTMLPreElement>;
  text: string;
  onFailed: (problem: string) => void;
}) {
  const parts = useMemo(() => textParts(text), [text]);
  if (!text)
    return (
      <pre ref={ref} className="text-body">
        {t("(no text)")}
      </pre>
    );
  return (
    <pre ref={ref} className="text-body">
      {parts.map((part, at) =>
        part.url ? (
          <a
            key={at}
            href={part.url}
            title={goesTo(part.url)}
            rel="noreferrer"
            onClick={(event) => {
              // Never in the app's own window: in the browser.
              event.preventDefault();
              openUrl(part.url).catch((failure: unknown) => onFailed(String(failure)));
            }}
            onAuxClick={(event) => event.preventDefault()}
          >
            {part.text}
          </a>
        ) : (
          part.text
        ),
      )}
    </pre>
  );
}

function Details({ detail, id }: { detail: MessageDetail; id: string }) {
  const row = (label: string, people: Person[]) =>
    people.length > 0 && (
      <>
        <dt>{label}</dt>
        <dd>{peopleFull(people)}</dd>
      </>
    );
  const { message } = detail;
  return (
    <dl className="mail-details" id={id}>
      {row(t("From"), message.from ? [message.from] : [])}
      {row(t("To"), detail.to)}
      {row(t("Cc"), detail.cc)}
      <dt>{t("Date")}</dt>
      <dd>{new Date(message.sent_at ?? message.received_at).toLocaleString(appLocale())}</dd>
      <dt>{t("Subject")}</dt>
      <dd>{message.subject || t("(no subject)")}</dd>
    </dl>
  );
}

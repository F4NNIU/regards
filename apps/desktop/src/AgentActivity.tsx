import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { applyUndo } from "./accounts";
import { type ActivityKind, type AgentActivity as Entry, type AgentDecision, activityKind, listAgentActivity } from "./agents";
import { fullDate } from "./format";
import { Icon } from "./icons";
import { t, tc, tn } from "./i18n";
import { Choice, Select } from "./SettingsControls";

/** How often the list looks for new entries while it is shown (recording wakes no client). */
const POLL_MS = 5000;
/** Entries a session shows before "Show all". */
const FOLDED = 5;
/** How often the time left to undo is counted again. */
const TICK_MS = 10_000;

/** How long a change can still be undone, never rounded up: "23 h left", "7 min left". */
export function undoLeft(until: number, now: number): string {
  const left = until - now;
  if (left >= 3_600_000) return t("{count} h left", { count: Math.floor(left / 3_600_000) });
  if (left >= 60_000) return t("{count} min left", { count: Math.floor(left / 60_000) });
  return t("Under a minute left");
}

/**
 * What agents did, in plain words, kept as `did|…` in the tables; other
 * methods show as named. A test holds this to every method the `regards`
 * command and MCP server call.
 */
export const ACTIONS: Record<string, string> = {
  "account.list": "Listed accounts",
  "mailbox.list": "Listed folders",
  "message.list": "Listed messages",
  "message.view": "Listed pinned, set-aside or snoozed mail",
  "message.get": "Read a message",
  "message.html": "Read a message",
  "thread.get": "Read a conversation",
  "message.explain": "Asked why a message is where it is",
  "smart.overview": "Counted the Smart Inbox",
  "search.query": "Searched",
  "search.server": "Searched on the server",
  "contacts.search": "Searched the contacts",
  "contacts.lookup": "Looked up a contact",
  "people.suggest": "Looked for people",
  "memory.get": "Read your voice and notes",
  "signature.list": "Listed your signatures",
  "draft.list": "Listed drafts",
  "draft.get": "Read a draft",
  "draft.create": "Started a message",
  "draft.reply": "Started a reply",
  "draft.forward": "Started a forward",
  "draft.again": "Started a message again",
  "draft.update": "Changed a draft",
  "draft.revise": "Revised a draft",
  "draft.add_file": "Added a file to a draft",
  "draft.copy_file": "Copied a file to a draft",
  "draft.detach": "Took a file off a draft",
  "draft.delete": "Deleted a draft",
  "draft.send": "Sent a message",
  "message.archive": "Archived",
  "message.trash": "Deleted",
  "message.delete": "Deleted for good",
  "message.move": "Moved",
  "message.set_flags": "Marked read, unread or flagged",
  "message.labels": "Read labels",
  "message.set_labels": "Changed labels",
  "message.pin": "Pinned",
  "message.snooze": "Snoozed",
  "message.set_aside": "Set aside",
  "message.remind": "Set a reminder",
  "sender.set": "Chose where a sender's mail goes",
  "sender.block": "Blocked a sender",
  "voice.suggest": "Suggested a voice",
  "signature.suggest": "Suggested a signature",
  "note.add": "Added a note about someone",
  "note.remove": "Removed a note about someone",
  "account.set_agent_access": "Tried to change what agents may do",
  "agent.activity": "Tried to read this list",
  "server.status": "Checked what the mail server has",
  "hold.get": "Checked on what it asked for",
  "access.ask": "Asked you for access",
};

/** Which requests the list shows: all, those of one kind, or the refused ones. */
type Filter = "all" | ActivityKind | "refused";
const FILTERS: { id: Filter; label: string; none: string }[] = [
  { id: "all", label: t("Everything"), none: t("No agent has used Regards yet. What they do will be listed here.") },
  { id: "reading", label: t("Reading"), none: t("No agent has read any mail.") },
  { id: "sorting", label: t("Sorting"), none: t("No agent has moved or marked any mail.") },
  { id: "sending", label: t("Sending"), none: t("No agent has written or sent anything.") },
  { id: "refused", label: t("Refused"), none: t("No agent has been refused.") },
];

const DECISIONS: Partial<Record<AgentDecision, { label: string; tone: string }>> = {
  denied: { label: t("Refused"), tone: "refused" },
  held: { label: t("Waiting for you"), tone: "held" },
  approved: { label: t("Approved"), tone: "approved" },
  rejected: { label: t("Rejected"), tone: "refused" },
};

/** The daemon's answer to an agent going faster than its pace (RATE_LIMITED). */
const RATE_LIMITED = -32015;
const slowed = (entry: Entry) => entry.decision === "denied" && entry.error_code === RATE_LIMITED;

/** How a request was answered, for its chip: refused, or only slowed down. */
function decisionOf(entry: Entry): { label: string; tone: string } | undefined {
  if (slowed(entry)) {
    // Too many at once, or too many already waiting for the person.
    return /wait/i.test(entry.error ?? "") && !/try again/i.test(entry.error ?? "")
      ? { label: t("Too many waiting"), tone: "held" }
      : { label: t("Too fast"), tone: "held" };
  }
  return DECISIONS[entry.decision];
}

/** The action in words: what was searched for, which flags, how many messages. */
function describe(entry: Entry): string {
  const args = (entry.args ?? {}) as { query?: unknown; ids?: unknown; seen?: unknown; flagged?: unknown };
  const words = ACTIONS[entry.method];
  let action = words ? tc("did", words) : entry.method;
  if (entry.method === "message.set_flags") {
    const parts = [
      args.seen === true ? t("Marked read") : args.seen === false ? t("Marked unread") : null,
      args.flagged === true ? tc("did", "Flagged") : args.flagged === false ? tc("did", "Unflagged") : null,
    ].filter(Boolean) as string[];
    if (parts.length > 0) action = parts.length === 2 ? t("{first} and {second}", { first: parts[0], second: parts[1].charAt(0).toLowerCase() + parts[1].slice(1) }) : parts[0];
  }
  if ((entry.method.startsWith("search.") || entry.method === "contacts.search") && typeof args.query === "string" && args.query) {
    return t("{action} “{query}”", { action, query: args.query });
  }
  const count = Array.isArray(args.ids) ? args.ids.length : 0;
  return count > 1 ? t("{action}: {messages}", { action, messages: tn(count, "1 message", "{count} messages") }) : action;
}

/** How one thing an agent changed stood before: a message, a draft or a sender. */
function wasText(item: Record<string, unknown>, folderName: (id: number) => string | null): string {
  if (typeof item.address === "string") {
    const policy = typeof item.policy === "string" ? t("always {policy}", { policy: item.policy }) : t("sorted automatically");
    return [item.address, policy, item.priority ? t("priority") : null, item.blocked ? t("blocked") : null].filter(Boolean).join(", ");
  }
  const subject = typeof item.subject === "string" && item.subject ? `“${item.subject}”` : "(no subject)";
  if ("sending" in item || "bcc" in item) return t("The draft {subject}", { subject });
  const folder = typeof item.mailbox_id === "number" ? folderName(item.mailbox_id) : null;
  return [
    subject,
    folder ? t("in {folder}", { folder }) : null,
    item.seen === false ? "unread" : item.seen === true ? "read" : null,
    item.flagged ? "flagged" : null,
    item.pinned ? "pinned" : null,
    item.aside ? "set aside" : null,
    item.snoozed_until ? "snoozed" : null,
    item.remind_at ? "with a reminder" : null,
  ]
    .filter(Boolean)
    .join(", ");
}

const time = (at: number) => new Date(at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });

/**
 * Requests made through one agent connection under one heading, the
 * sessions ordered by their newest request. Two agents at once interleave
 * in the log, so a session is gathered from everything loaded, not from
 * runs of neighbours.
 */
function bySession(entries: Entry[]): { session: string; client: string; entries: Entry[] }[] {
  const groups = new Map<string, { session: string; client: string; entries: Entry[] }>();
  for (const entry of entries) {
    const group = groups.get(entry.session);
    if (group) group.entries.push(entry);
    else groups.set(entry.session, { session: entry.session, client: entry.client, entries: [entry] });
  }
  return [...groups.values()];
}

/**
 * Settings › Agents: every request agents made, allowed or refused, newest
 * first and grouped by session; kept 90 days by the daemon.
 */
export function AgentActivity({
  accounts,
  folderName,
}: {
  accounts: { id: string; email: string }[];
  /** A folder's name, for "Was: in Archive". */
  folderName: (mailboxId: number) => string | null;
}) {
  const [accountId, setAccountId] = useState<string | null>(null);
  const [only, setOnly] = useState<Filter>("all");
  const [entries, setEntries] = useState<Entry[] | null>(null);
  const [next, setNext] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loadingOlder, setLoadingOlder] = useState(false);
  const scope = useRef(accountId);
  scope.current = accountId;
  // The first page is in: later ones only add what is new.
  const loaded = useRef(false);

  // The newest page; new entries join the top of what is shown.
  const refresh = useCallback(() => {
    const asked = accountId;
    listAgentActivity({ accountId: asked }).then(
      (page) => {
        if (scope.current !== asked) return;
        setError(null);
        if (!loaded.current) {
          loaded.current = true;
          setEntries(page.entries);
          setNext(page.next);
          return;
        }
        setEntries((now) => {
          if (now === null) return page.entries;
          const known = new Set(now.map((entry) => entry.id));
          const latest = new Map(page.entries.map((entry) => [entry.id, entry]));
          const fresh = page.entries.filter((entry) => !known.has(entry.id));
          return [...fresh, ...now.map((entry) => latest.get(entry.id) ?? entry)];
        });
      },
      (failure: unknown) => setError(String(failure)),
    );
  }, [accountId]);

  useEffect(() => {
    loaded.current = false;
    setEntries(null);
    setNext(null);
    refresh();
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible") refresh();
    }, POLL_MS);
    window.addEventListener("focus", refresh);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("focus", refresh);
    };
  }, [refresh]);

  const older = () => {
    if (next === null) return;
    const asked = accountId;
    setLoadingOlder(true);
    listAgentActivity({ accountId: asked, before: next })
      .then(
        (page) => {
          if (scope.current !== asked) return;
          setEntries((now) => [...(now ?? []), ...page.entries]);
          setNext(page.next);
        },
        (failure: unknown) => setError(String(failure)),
      )
      .finally(() => setLoadingOlder(false));
  };

  const shown = useMemo(
    () =>
      (entries ?? []).filter((entry) =>
        only === "all"
          ? true
          : only === "refused"
            ? entry.decision === "denied" || entry.decision === "rejected"
            : activityKind(entry.method) === only,
      ),
    [entries, only],
  );
  const emailOf = (id: string | null) => accounts.find((account) => account.id === id)?.email ?? null;

  // The time left to undo counts down while something shown can still be undone.
  const [now, setNow] = useState(() => Date.now());
  const counting = (entries ?? []).some((entry) => entry.undoable && (entry.undo_until ?? 0) > now);
  useEffect(() => {
    if (!counting) return;
    const tick = () => setNow(Date.now());
    tick();
    const timer = window.setInterval(tick, TICK_MS);
    return () => window.clearInterval(timer);
  }, [counting]);

  return (
    <section className="agent-activity" aria-label={t("Agent activity")}>
      <div className="activity-head">
        <h4>{t("Activity")}</h4>
        <Choice label={t("Which requests")} value={only} options={FILTERS} onChange={setOnly} />
        {accounts.length > 1 && (
          <Select
            className="agent-level"
            label={t("Which account")}
            value={accountId ?? ""}
            options={[{ id: "", label: t("All accounts") }, ...accounts.map((account) => ({ id: account.id, label: account.email }))]}
            onChange={(id) => setAccountId(id || null)}
          />
        )}
      </div>
      {error && <p className="error" role="alert">{error}</p>}
      {entries === null ? (
        !error && <p className="muted activity-empty">{t("Loading…")}</p>
      ) : shown.length === 0 ? (
        <p className="muted activity-empty">
          {FILTERS.find((option) => option.id === only)?.none}
        </p>
      ) : (
        <ol className="activity-sessions">
          {bySession(shown).map((group) => (
            <Session
              key={group.session}
              client={group.client}
              entries={group.entries}
              emailOf={accounts.length > 1 ? emailOf : () => null}
              folderName={folderName}
              now={now}
              onChanged={refresh}
            />
          ))}
        </ol>
      )}
      {next !== null && entries !== null && (
        <button type="button" className="btn small activity-older" onClick={older} disabled={loadingOlder}>
          {loadingOlder ? t("Loading…") : t("Show older")}
        </button>
      )}
    </section>
  );
}

function Session({
  client,
  entries,
  emailOf,
  folderName,
  now,
  onChanged,
}: {
  client: string;
  entries: Entry[];
  emailOf: (id: string | null) => string | null;
  folderName: (mailboxId: number) => string | null;
  now: number;
  onChanged: () => void;
}) {
  const [open, setOpen] = useState(false);
  const newest = entries[0];
  const oldest = entries[entries.length - 1];
  const refused = entries.filter((entry) => entry.decision === "denied" && !slowed(entry)).length;
  const tooFast = entries.filter(slowed).length;
  const shown = open ? entries : entries.slice(0, FOLDED);
  return (
    <li className="activity-session">
      <div className="activity-session-head">
        <Icon name={client === "mcp" ? "agent" : "keyboard"} size={15} />
        <strong>{client === "mcp" ? t("An assistant (MCP)") : t("The command line")}</strong>
        <span className="muted">
          {fullDate(oldest.at)}
          {newest.at - oldest.at > 60_000 ? ` – ${time(newest.at)}` : ""} · {tn(entries.length, "1 request", "{count} requests")}
          {refused > 0 && ` · ${t("{count} refused", { count: refused })}`}
          {tooFast > 0 && ` · ${t("{count} slowed down", { count: tooFast })}`}
        </span>
      </div>
      <ul className="activity-entries">
        {shown.map((entry) => (
          <Row key={entry.id} entry={entry} email={emailOf(entry.account_id)} folderName={folderName} now={now} onChanged={onChanged} />
        ))}
      </ul>
      {entries.length > FOLDED && (
        <button type="button" className="activity-more" onClick={() => setOpen(!open)}>
          {open ? t("Show fewer") : t("Show all {count}", { count: entries.length })}
        </button>
      )}
    </li>
  );
}

function Row({
  entry,
  email,
  folderName,
  now,
  onChanged,
}: {
  entry: Entry;
  email: string | null;
  folderName: (mailboxId: number) => string | null;
  /** The time the countdown is at. */
  now: number;
  onChanged: () => void;
}) {
  const decision = decisionOf(entry);
  // What was done about it here: undone (or nothing left to undo), or why that failed.
  const [done, setDone] = useState<{ label: string; tone: string } | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const before = Array.isArray(entry.before)
    ? (entry.before as Record<string, unknown>[])
    : entry.before && typeof entry.before === "object"
      ? [entry.before as Record<string, unknown>]
      : [];

  // Until when it can be undone; a daemon that does not say leaves only the button.
  const until = entry.undo_until ?? null;
  const reversible = entry.undo_id !== null;
  const open = reversible && entry.undoable && (until === null || until > now);
  // Why it no longer can be: it was undone, or its time ended (here, or as the daemon says).
  const over = !reversible || open ? null : entry.undo_state === "used" ? "used" : entry.undoable || entry.undo_state === "expired" ? "expired" : "unknown";

  const undo = (event: { preventDefault: () => void; stopPropagation: () => void }) => {
    // Inside the row's summary: act, without opening the details.
    event.preventDefault();
    event.stopPropagation();
    setBusy(true);
    setProblem(null);
    applyUndo(entry.undo_id ?? 0)
      .then(
        (result) => {
          const skipped = result.skipped ?? 0;
          if (result.undone > 0 && skipped > 0) {
            // Part of it came back: say how much did not, not a plain "Undone".
            setDone({ label: t("Undone in part"), tone: "held" });
            setProblem(tn(skipped, "1 change could not be put back.", "{count} changes could not be put back."));
          } else if (result.undone > 0) {
            setDone({ label: t("Undone"), tone: "approved" });
          } else {
            // The undo ran and found nothing it could set back: say so, not "Undone".
            setDone({ label: t("Nothing to undo"), tone: "held" });
            setProblem(t("Nothing was set back: what it changed has since been changed again, moved or deleted for good."));
          }
          onChanged();
        },
        (failure: unknown) => setProblem(String(failure)),
      )
      .finally(() => setBusy(false));
  };

  return (
    <li className="activity-entry">
      <details>
        <summary>
          <span className="activity-when">{time(entry.at)}</span>
          <span className="activity-what">{describe(entry)}</span>
          {email && <span className="activity-account muted">{email}</span>}
          {decision && <span className={`chip activity-decision ${decision.tone}`}>{decision.label}</span>}
          {!decision && entry.error && <span className="chip activity-decision refused">{t("Failed")}</span>}
          {done ? (
            <span className={`chip activity-decision ${done.tone}`}>{done.label}</span>
          ) : open ? (
            <>
              {until !== null && (
                <span
                  className={until - now < 60_000 ? "activity-left soon" : "activity-left"}
                  title={t("Can be undone until {when}", { when: fullDate(until) })}
                >
                  {undoLeft(until, now)}
                </span>
              )}
              <button type="button" className="activity-undo" onClick={undo} disabled={busy}>
                {t("Undo")}
              </button>
            </>
          ) : over === "used" ? (
            <span className="chip activity-decision approved">{t("Undone")}</span>
          ) : over === "expired" ? (
            <span className="activity-left">{t("Undo expired")}</span>
          ) : over === "unknown" ? (
            <span className="activity-left">{t("Can no longer be undone")}</span>
          ) : null}
        </summary>
        {problem && <p className="error activity-problem" role="alert">{problem}</p>}
        <div className="activity-details">
          {entry.error && <p className={entry.decision === "denied" ? "activity-error" : "error"}>{entry.error}</p>}
          <dl>
            <dt>{t("Request")}</dt>
            <dd>
              <code>{entry.method}</code> · {entry.duration_ms} ms
              {entry.access && ` · ${t("account allowed {level}", { level: entry.access })}`}
            </dd>
          </dl>
          {before.length > 0 && (
            <dl className="activity-before">
              <dt>{t("Was")}</dt>
              <dd>
                <ul>
                  {before.slice(0, 10).map((item, index) => (
                    <li key={index}>{wasText(item, folderName)}</li>
                  ))}
                  {before.length > 10 && <li className="muted">and {before.length - 10} more</li>}
                </ul>
              </dd>
            </dl>
          )}
          {entry.args !== null && entry.args !== undefined && <pre>{JSON.stringify(entry.args, null, 2)}</pre>}
        </div>
      </details>
    </li>
  );
}

import { useCallback, useEffect, useRef, useState } from "react";
import { type AccessAccount, AccessRequests, usePendingAccessRequests } from "./AccessRequests";
import type { ConfirmRequest } from "./Confirm";
import { applyUndo } from "./accounts";
import { type Hold, approveHold, listHolds, rejectHold } from "./agents";
import { useChanges } from "./changes";
import { type Draft, getDraft, undoSend } from "./compose";
import { fullDate, personName } from "./format";
import { Icon } from "./icons";
import { useDialogFocus } from "./dialogFocus";
import { VOICE_MAX } from "./identities";
import { stylesForMail } from "./images";
import { SendCard } from "./SendCard";
import { type SignatureDraft, SignatureHold, heldSignature } from "./SignatureHold";
import { useShortcuts } from "./shortcuts";
import { t } from "./i18n";
import { fromService } from "./i18n-daemon";

/** The text an agent wrote for a voice or a note hold: what is decided on. */
function heldText(hold: Hold): string | null {
  if (hold.reason !== "voice" && hold.reason !== "note") return null;
  const text = (hold.params as { text?: unknown } | null)?.text;
  return typeof text === "string" ? text : null;
}

/** The holds still waiting, kept current (holding and deciding are ordinary changes). */
export function usePendingHolds(): Hold[] {
  const [holds, setHolds] = useState<Hold[]>([]);
  const refresh = useCallback(() => {
    listHolds(true).then(setHolds, () => setHolds([]));
  }, []);
  useEffect(refresh, [refresh]);
  useChanges(refresh);
  return holds;
}

const until = (at: number) => {
  const hours = Math.round((at - Date.now()) / 3_600_000);
  return hours >= 1 ? t("in {hours} h", { hours }) : t("within the hour");
};

/** How long ago, within the day a repeat is looked for: "just now", "5 min ago", "3 h ago". */
function ago(at: number, now: number): string {
  const minutes = Math.floor((now - at) / 60_000);
  if (minutes < 1) return t("just now");
  if (minutes < 60) return t("{count} min ago", { count: minutes });
  return t("{count} h ago", { count: Math.floor(minutes / 60) });
}

/**
 * The warning on a send an agent already asked for: when the same message
 * was asked before and what became of that request, so it is not sent twice
 * unseen. Nothing when it repeats nothing.
 */
export function repeatWarning(repeats: Hold["repeats"], now = Date.now()): string | null {
  if (!repeats) return null;
  const when = ago(repeats.asked_at, now);
  switch (repeats.status) {
    case "approved":
      return t("The same message was already asked {when}, and you approved it. Sending this one sends it a second time.", { when });
    case "pending":
      return t("The same message was already asked {when} and is still waiting for you. Sending both sends it twice.", { when });
    case "rejected":
      return t("The same message was already asked {when}, and you rejected it.", { when });
    case "expired":
      return t("The same message was already asked {when}, and that request expired undecided.", { when });
    case "failed":
      return t("The same message was already asked {when} and approved, but it could not be sent.", { when });
    default:
      // No request it waited as: it went by itself, after the account's undo window.
      return t("The same message already went {when}, without waiting for you. Sending this one sends it a second time.", { when });
  }
}

/**
 * Settings › Agents: what agents asked for and is waiting for the person:
 * every send, changes to more than 50 messages, deleting for good. Each can
 * be approved (it runs as asked) or rejected; a send shows its draft first.
 */
export function AgentHolds({
  accounts,
  focus = null,
}: {
  accounts: { id: string; email: string }[];
  /** One a link asked to see: shown and scrolled to, even once decided. */
  focus?: number | null;
}) {
  const pending = usePendingHolds();
  // Decided here: shown with how it went until the page closes.
  const [decided, setDecided] = useState<Hold[]>([]);
  const waiting = pending.filter((hold) => !decided.some((done) => done.id === hold.id));
  // The hold a link named, when it no longer waits: how it went, or that it is gone.
  const [looked, setLooked] = useState<Hold | "gone" | null>(null);
  const focusWaits = focus !== null && pending.some((hold) => hold.id === focus);
  const focusDecidedHere = focus !== null && decided.some((hold) => hold.id === focus);
  useEffect(() => {
    setLooked(null);
    if (focus === null || focusWaits || focusDecidedHere) return;
    listHolds(false).then(
      (all) => setLooked(all.find((hold) => hold.id === focus) ?? "gone"),
      () => setLooked("gone"),
    );
  }, [focus, focusWaits, focusDecidedHere]);
  if (waiting.length === 0 && decided.length === 0 && looked === null) return null;
  const emailOf = (id: string) => accounts.find((account) => account.id === id)?.email ?? null;
  return (
    <section className="agent-holds" aria-label={t("Waiting for you")}>
      <h4>
        {t("Waiting for you")}
        {waiting.length > 0 && <span className="smart-card-count">{waiting.length}</span>}
      </h4>
      <ul>
        {looked === "gone" && (
          <li className="hold-card decided focused">
            <p className="muted">{t("That request is no longer here: requests are kept for a while after they are decided.")}</p>
          </li>
        )}
        {looked && looked !== "gone" && (
          <Outcome hold={looked} focused onDismiss={() => setLooked(null)} />
        )}
        {waiting.map((hold) => (
          <HoldCard
            key={hold.id}
            focused={hold.id === focus}
            hold={hold}
            accounts={accounts.map((account) => account.id)}
            emails={new Map(accounts.map((account) => [account.id, account.email]))}
            email={accounts.length > 1 ? emailOf(hold.account_id) : null}
            onDecided={(result) => setDecided((now) => [result, ...now.filter((done) => done.id !== result.id)])}
          />
        ))}
        {decided.map((hold) => (
          <Outcome
            key={hold.id}
            hold={hold}
            focused={hold.id === focus}
            onDismiss={() => setDecided((now) => now.filter((done) => done.id !== hold.id))}
          />
        ))}
      </ul>
    </section>
  );
}

/** A card a link asked to see: brought into view once. */
function useFocused(focused: boolean) {
  const card = useRef<HTMLLIElement>(null);
  useEffect(() => {
    if (focused) card.current?.scrollIntoView({ block: "center" });
  }, [focused]);
  return card;
}

/** Shown at first; the others on request. */
const FEW = 5;

/** The messages a request would change: who from, what about, and where they are. */
function HeldMessages({ about, emails }: { about: NonNullable<Hold["about"]>; emails: Map<string, string> }) {
  const [all, setAll] = useState(false);
  const { messages } = about;
  const shown = all ? messages : messages.slice(0, FEW);
  // Of several accounts: which, on each.
  const several = new Set(messages.map((message) => message.account_id)).size > 1;
  return (
    <div className="hold-messages">
      {about.to_folder && <p className="muted">{t("To the folder {folder}", { folder: about.to_folder })}</p>}
      <ul aria-label={t("Messages")}>
        {shown.map((message) => (
          <li key={message.id}>
            <strong title={message.from?.address ?? undefined}>{personName(message.from)}</strong>
            <span>{message.subject.trim() || t("(no subject)")}</span>
            <span className="muted">
              {message.folder}
              {several && emails.has(message.account_id) && ` · ${emails.get(message.account_id)}`} · {fullDate(message.received_at)}
            </span>
          </li>
        ))}
      </ul>
      {messages.length > shown.length && (
        <button type="button" className="btn small" onClick={() => setAll(true)}>
          {t("Show all {count}", { count: messages.length })}
        </button>
      )}
    </div>
  );
}

/** When a send goes once approved, and whether it can still be called back. */
function whenItGoes(hold: Hold): string | null {
  if (hold.reason !== "sending") return null;
  const asked = (hold.params ?? {}) as { send_at?: unknown; undo_seconds?: unknown };
  if (typeof asked.send_at === "number") return t("Once approved, it goes {when}.", { when: fullDate(asked.send_at) });
  if (asked.undo_seconds === 0) return t("Once approved, it goes at once and can't be called back.");
  return null;
}

function HoldCard({
  hold,
  accounts,
  emails,
  email,
  focused,
  onDecided,
}: {
  hold: Hold;
  /** Each account's address. */
  emails: Map<string, string>;
  /** Every account's id. */
  accounts: string[];
  email: string | null;
  focused: boolean;
  onDecided: (hold: Hold) => void;
}) {
  const card = useFocused(focused);
  const [draft, setDraft] = useState<Draft | "gone" | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const suggested = heldText(hold);
  const goes = whenItGoes(hold);
  // The same message was asked before: said first, above the draft.
  const repeated = repeatWarning(hold.repeats);
  // A suggested voice, as the person edits it before approving.
  const [voice, setVoice] = useState<string | null>(null);
  // A suggested signature, as the person edits it before approving.
  const signature = heldSignature(hold);
  const [signatureDraft, setSignatureDraft] = useState<SignatureDraft | null>(null);
  useEffect(() => {
    if (hold.draft_id === null) return;
    getDraft(hold.draft_id).then(setDraft, () => setDraft("gone"));
  }, [hold.draft_id]);

  const decide = (call: (id: number) => Promise<Hold>) => () => {
    setBusy(true);
    setProblem(null);
    call(hold.id)
      .then(onDecided, (failure: unknown) => setProblem(String(failure)))
      .finally(() => setBusy(false));
  };
  const approve =
    hold.reason === "sending"
      ? t("Send")
      : hold.reason === "delete"
        ? t("Delete for good")
        : hold.reason === "note"
          ? t("Save anyway")
          : signature?.action === "remove"
            ? t("Delete")
            : t("Approve");
  // Approved as edited, when it was.
  const approveAsEdited = (id: number) =>
    signature && signatureDraft
      ? approveHold(id, undefined, {
          ...signature,
          name: signatureDraft.name.trim(),
          html: stylesForMail(signatureDraft.html),
          body: signatureDraft.body,
          default_for: signatureDraft.defaults,
          account_id: signatureDraft.account ?? undefined,
        })
      : approveHold(id, voice !== null && voice.trim() !== (suggested ?? "").trim() ? voice.trim() : undefined);
  const editedEmpty = signatureDraft !== null && (signatureDraft.name.trim() === "" || signatureDraft.body.trim() === "");
  // A note that waits looks risky: rejecting it is the safe, main choice.
  const rejectFirst = hold.reason === "note";

  return (
    <li ref={card} className={`hold-card ${hold.reason}${focused ? " focused" : ""}`}>
      <div className="hold-head">
        <Icon name={hold.reason === "sending" ? "send" : hold.reason === "delete" ? "trash" : hold.reason === "signature" ? "signature" : "agent"} size={16} />
        <span className="hold-what">
          <strong>{fromService(hold.description)}</strong>
          <span className="muted">
            {hold.client === "mcp"
              ? t("An assistant (MCP) asked {when}", { when: fullDate(hold.created_at) })
              : t("The command line asked {when}", { when: fullDate(hold.created_at) })}
            {email && ` · ${email}`} · {t("expires {when}", { when: until(hold.expires_at) })}
          </span>
        </span>
      </div>
      {repeated !== null && (
        <p className="hold-repeat" role="alert">
          <Icon name="warning" size={14} />
          <span>{repeated}</span>
        </p>
      )}
      {hold.reason === "bulk" && (
        <p className="hold-why muted">{t("It changes many messages: an agent needs you for that.")}</p>
      )}
      {hold.reason === "delete" && (
        <p className="hold-why muted">{t("Deleted for good, these can't be brought back.")}</p>
      )}
      {hold.about && hold.about.messages.length > 0 && <HeldMessages about={hold.about} emails={emails} />}
      {goes !== null && <p className="hold-why">{goes}</p>}
      {hold.reason === "voice" &&
        suggested !== null &&
        (voice === null ? (
          <p className="hold-said">{suggested}</p>
        ) : (
          <div className="hold-edit">
            <textarea
              aria-label={t("Suggested voice")}
              rows={7}
              maxLength={VOICE_MAX}
              value={voice}
              onChange={(event) => setVoice(event.target.value)}
              autoFocus
            />
            <span className="muted small">
              {voice.length} / {VOICE_MAX.toLocaleString()}
            </span>
          </div>
        ))}
      {hold.reason === "voice" && (
        <p className="hold-why muted">{t("It describes how you write, not what you wrote about. Nothing changes until you approve.")}</p>
      )}
      {hold.reason === "note" && suggested !== null && <p className="hold-said">{suggested}</p>}
      {signature && (
        <SignatureHold accounts={accounts} suggestion={signature} draft={signatureDraft} onDraft={setSignatureDraft} disabled={busy} />
      )}
      {signature && signatureDraft === null && <p className="hold-why muted">{t("Nothing changes until you approve.")}</p>}
      {hold.draft_id !== null &&
        (draft === null ? (
          <p className="muted hold-why">{t("Loading the message…")}</p>
        ) : draft === "gone" ? (
          <p className="error hold-why" role="alert">{t("The draft is gone: approving won't send anything.")}</p>
        ) : (
          <SendCard draft={draft} />
        ))}
      {problem && <p className="error hold-why" role="alert">{problem}</p>}
      <div className="hold-buttons">
        {rejectFirst ? (
          // The safe choice is the main one, at the end.
          <>
            <button type="button" className="btn small" onClick={decide(approveHold)} disabled={busy}>
              {approve}
            </button>
            <button type="button" className="btn small primary" onClick={decide(rejectHold)} disabled={busy}>
              {t("Reject")}
            </button>
          </>
        ) : (
          <>
            <button type="button" className="btn small" onClick={decide(rejectHold)} disabled={busy}>
              {t("Reject")}
            </button>
            {signature?.action === "save" && signatureDraft === null && (
              <button
                type="button"
                className="btn small"
                onClick={() =>
                  setSignatureDraft({
                    name: signature.name ?? "",
                    html: signature.html ?? "",
                    body: signature.body ?? "",
                    defaults: signature.default_for ?? [],
                    account: signature.account_id ?? null,
                  })
                }
                disabled={busy}
              >
                {t("Edit")}
              </button>
            )}
            {hold.reason === "voice" && suggested !== null && voice === null && (
              <button type="button" className="btn small" onClick={() => setVoice(suggested)} disabled={busy}>
                {t("Edit")}
              </button>
            )}
            <button
              type="button"
              className={hold.reason === "delete" || signature?.action === "remove" ? "btn small danger-fill" : "btn small primary"}
              onClick={decide(hold.reason === "voice" || hold.reason === "signature" ? approveAsEdited : approveHold)}
              disabled={busy || draft === "gone" || (voice !== null && voice.trim() === "") || editedEmpty}
            >
              {approve}
            </button>
          </>
        )}
      </div>
    </li>
  );
}

/**
 * How a hold decided here went, with a way back while there is one: a
 * send's undo while it lasts (the agent may have set none), a scheduled
 * send's "take back" until it goes, or a change's undo.
 */
function Outcome({ hold, focused = false, onDismiss }: { hold: Hold; focused?: boolean; onDismiss: () => void }) {
  const card = useFocused(focused);
  const [undone, setUndone] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const result = (hold.result ?? {}) as {
    outbox_id?: unknown;
    undo_until?: unknown;
    send_at?: unknown;
    undo?: { id?: unknown } | null;
  };
  const outbox = typeof result.outbox_id === "number" ? result.outbox_id : null;
  const undoUntil = typeof result.undo_until === "number" ? result.undo_until : 0;
  const sendAt = typeof result.send_at === "number" ? result.send_at : null;
  const scheduled = outbox !== null && sendAt !== null && sendAt > now;
  const sendUndo = outbox !== null && (scheduled || undoUntil > now) ? outbox : null;
  const changeUndo = typeof result.undo?.id === "number" ? result.undo.id : null;
  // Look again when the way back ends, so no dead button stays.
  useEffect(() => {
    const ends = scheduled ? (sendAt ?? 0) : undoUntil;
    if (outbox === null || ends <= now) return;
    const timer = window.setTimeout(() => setNow(Date.now()), Math.min(ends - now + 50, 2 ** 31 - 1));
    return () => window.clearTimeout(timer);
  }, [outbox, scheduled, sendAt, undoUntil, now]);
  const undo = () => {
    setProblem(null);
    const work = sendUndo !== null ? undoSend(sendUndo).then(() => t("Taken back: the message is in Drafts.")) : applyUndo(changeUndo ?? 0).then(() => t("Undone."));
    work.then(setUndone, (failure: unknown) => setProblem(String(failure)));
  };
  const said =
    hold.status === "approved"
      ? hold.reason === "sending"
        ? sendAt !== null && sendAt > Date.now()
          ? t("Scheduled for {when}.", { when: fullDate(sendAt) })
          : t("Sent to the Outbox.")
        : hold.reason === "voice"
          ? t("Voice saved. Agents use it from now on.")
          : hold.reason === "signature"
            ? t("Done: your signatures changed.")
            : hold.reason === "note"
            ? t("Saved on their card, marked as an agent's note.")
            : t("Done.")
      : hold.status === "rejected"
        ? hold.reason === "voice"
          ? t("Rejected: your voice did not change.")
          : hold.reason === "signature"
            ? t("Rejected: your signatures did not change.")
            : t("Rejected: nothing was done.")
        : hold.status === "failed"
          ? hold.error
            ? t("Not done: {problem}", { problem: hold.error })
            : t("Not done: it could not run")
          : hold.status === "expired"
            ? t("It waited too long and expired.")
            : hold.status === "pending"
              ? t("Still waiting.")
              : "";
  return (
    <li ref={card} className={`hold-card decided ${hold.status}${focused ? " focused" : ""}`}>
      <div className="hold-head">
        <Icon name={hold.status === "approved" ? "check" : hold.status === "failed" ? "alert" : "close"} size={16} />
        <span className="hold-what">
          <strong>{fromService(hold.description)}</strong>
          <span className={hold.status === "failed" ? "error" : "muted"}>{undone ?? said}</span>
          {problem && <span className="error" role="alert">{problem}</span>}
        </span>
        {!undone && hold.status === "approved" && (sendUndo !== null || changeUndo !== null) && (
          <button type="button" className="activity-undo" onClick={undo}>
            {sendUndo !== null ? (scheduled ? t("Take back") : t("Undo send")) : t("Undo")}
          </button>
        )}
        <button type="button" className="icon-btn small" title={t("Dismiss")} aria-label={t("Dismiss")} onClick={onDismiss}>
          <Icon name="close" size={13} />
        </button>
      </div>
    </li>
  );
}

/**
 * What agents wait for, over the mail (from "Agents are waiting for you"):
 * each request decided here as in Settings › Agents, which the foot opens.
 */
export function HoldsDialog({
  accounts,
  confirm,
  onSettings,
  onClose,
}: {
  accounts: AccessAccount[];
  /** Asked before letting agents send. */
  confirm: (request: ConfirmRequest) => Promise<boolean>;
  /** Settings › Agents: what each agent may do, and their activity. */
  onSettings: () => void;
  onClose: () => void;
}) {
  const box = useRef<HTMLElement>(null);
  useDialogFocus(box);
  useShortcuts({ Escape: onClose }, { modal: true });
  const waiting = usePendingHolds();
  const asking = usePendingAccessRequests();
  return (
    <div className="backdrop" onMouseDown={onClose}>
      <section
        ref={box}
        tabIndex={-1}
        className="dialog holds-dialog"
        role="dialog"
        aria-modal="true"
        aria-label={t("What agents are waiting for")}
        onMouseDown={(event) => event.stopPropagation()}
      >
        <AccessRequests accounts={accounts} confirm={confirm} />
        <AgentHolds accounts={accounts} />
        {waiting.length === 0 && asking.length === 0 && <p className="muted">{t("Nothing more is waiting for you.")}</p>}
        <div className="dialog-actions">
          <button type="button" className="btn small" onClick={onSettings}>
            {t("Agent settings…")}
          </button>
          <span className="spacer" />
          <button type="button" className="btn small primary" onClick={onClose}>
            {t("Done")}
          </button>
        </div>
      </section>
    </div>
  );
}

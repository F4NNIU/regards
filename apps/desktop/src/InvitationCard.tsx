import { useEffect, useState } from "react";
import { peopleFull } from "./format";
import { Icon } from "./icons";
import { type Invitation, type InvitationAnswer, answerInvitation, getInvitation, whenText } from "./invitations";
import { t } from "./i18n";

const ANSWERS: { answer: InvitationAnswer; label: string; done: string }[] = [
  { answer: "accepted", label: t("Accept"), done: t("You accepted") },
  { answer: "tentative", label: t("Maybe"), done: t("You said maybe") },
  { answer: "declined", label: t("Decline"), done: t("You declined") },
];

/**
 * The invitation a message carries, over its text: what, when (in local
 * time), where and from whom, and its answers. Answering sends the
 * organizer a reply at once (iMIP); it can be changed later, which sends
 * another. A cancellation only says so.
 *
 * The invitation itself says who its organizer is, so the answer may go to
 * anyone: the address always shows, and when it is not the message's
 * `sender`, the card says that too.
 */
export function InvitationCard({
  messageId,
  sender,
  onFailed,
}: {
  messageId: number;
  sender: string | null;
  onFailed: (problem: string) => void;
}) {
  const [invitation, setInvitation] = useState<Invitation | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let current = true;
    setInvitation(null);
    getInvitation(messageId).then(
      (found) => current && setInvitation(found),
      () => {},
    );
    return () => {
      current = false;
    };
  }, [messageId]);
  if (!invitation) return null;

  const cancelled = invitation.method === "cancel";
  const answerable = invitation.method === "request" && invitation.organizer !== null;
  const chosen = ANSWERS.find((option) => option.answer === invitation.answered);
  const answer = (choice: InvitationAnswer) => {
    setBusy(true);
    answerInvitation(messageId, choice)
      .then(setInvitation, (failure: unknown) => onFailed(String(failure)))
      .finally(() => setBusy(false));
  };
  const organizer = invitation.organizer ? peopleFull([invitation.organizer]) : null;
  const goesTo = invitation.organizer?.address ?? null;
  const elsewhere = answerable && goesTo !== null && goesTo.toLowerCase() !== sender?.toLowerCase();
  const others = Math.max(0, invitation.attendees - 1);

  return (
    <section className={cancelled ? "invitation cancelled" : "invitation"} aria-label={t("Invitation")}>
      <span className="invitation-icon" aria-hidden="true">
        <Icon name="calendar" size={20} />
      </span>
      <div className="invitation-what">
        <strong>{invitation.summary || t("(no title)")}</strong>
        <span>
          {cancelled ? t("Cancelled · ") : ""}
          {whenText(invitation.start, invitation.end)}
          {invitation.repeats ? t(" · repeats") : ""}
        </span>
        {invitation.location && <span className="muted">{invitation.location}</span>}
        <span className="muted small">
          {[
            organizer && t("From {organizer}", { organizer }),
            others === 1 && t("1 other invited"),
            others > 1 && t("{count} others invited", { count: others }),
          ]
            .filter(Boolean)
            .join(" · ")}
        </span>
        {elsewhere && <span className="small">{t("Your answer goes to {address}, not to the sender.", { address: goesTo })}</span>}
      </div>
      {answerable && (
        <div className="invitation-answers" role="group" aria-label={t("Your answer")}>
          {chosen && (
            <span className="invitation-answered" role="status">
              {chosen.done}
            </span>
          )}
          {ANSWERS.map((option) => (
            <button
              key={option.answer}
              type="button"
              className={option.answer === invitation.answered ? "btn small primary" : "btn small"}
              aria-pressed={option.answer === invitation.answered}
              disabled={busy}
              title={organizer ? t("{answer}: a reply goes to {organizer}", { answer: option.label, organizer }) : t("{answer}: a reply goes to the organizer", { answer: option.label })}
              onClick={() => answer(option.answer)}
            >
              {option.label}
            </button>
          ))}
        </div>
      )}
    </section>
  );
}

import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { MoveResult, Person } from "./accounts";
import { usePendingHolds } from "./AgentHolds";
import { Avatar } from "./Avatar";
import type { MessageSummary } from "./accounts";
import { type Contact, type Labelled, lookupContacts, saveContactCard } from "./contacts";
import { dayDate, listDate } from "./format";
import { Icon } from "./icons";
import { type Note, NOTE_MAX, addNote, listNotes, noteSettings, removeNote, updateNote } from "./notes";
import type { Anchor } from "./Menu";
import { searchMessages, searchTerm } from "./search";
import { useShortcuts } from "./shortcuts";
import { type Explanation, type Policy, SECTION_LABELS, blockSender, blockableDomain, explain, reasonText, setSender, setSenderQuiet } from "./smart";
import { useDialogFocus } from "./dialogFocus";
import { t, tn } from "./i18n";
import { composing } from "./ime";
import { Select } from "./SettingsControls";

/** Where a sender's mail goes: sorted by Regards, or always one section. */
const sections = (): { id: string; label: string }[] => [
  { id: "auto", label: t("Sorted automatically") },
  { id: "people", label: t("Always People") },
  { id: "notifications", label: t("Always Notifications") },
  { id: "newsletters", label: t("Always Newsletters") },
];

export interface SenderRequest {
  anchor: Anchor;
  /** The message that led here: "why is this here?" is about it. */
  messageId: number;
  accountId: string;
  person: Person;
}

const MARGIN = 8;
/** A label a card gives a phone or an address, in words: `cell` → "mobile". */
function labelWords(label: string | undefined): string | null {
  switch (label?.toLowerCase()) {
    case undefined:
    case "":
    case "main":
    case "pref":
      return null;
    case "work":
      return t("work");
    case "home":
      return t("home");
    case "cell":
    case "mobile":
    case "iphone":
      return t("mobile");
    case "fax":
      return t("fax");
    case "other":
      return t("other");
    default:
      return label ?? null;
  }
}

/** A section's name, or how the rules sort, for a fold's summary line. */
const policyWords = (policy: Policy | "auto" | null | undefined) => sections().find((one) => one.id === (policy ?? "auto"))?.label ?? "";

/** Subjects shown under "Recent with …". */
const RECENT = 3;

/** Notes shown before "Show all". */
const NOTES_SHOWN = 3;

/**
 * Who sent a message, and what to do about them: where their mail goes (or
 * let the rules decide), whether they are a priority, why this message is
 * where it is, and blocking them.
 */
export function SenderCard({
  request,
  onClose,
  onWrite,
  onSearch,
  onBlocked,
  grouped,
  onGroup,
  onFailed,
  onHolds,
}: {
  request: SenderRequest;
  onClose: () => void;
  /** Settings › Agents, where an agent's note about them waits. */
  onHolds?: () => void;
  /** Start a message to them. */
  onWrite: (person: Person) => void;
  /** Search all mail from them. */
  onSearch?: (address: string) => void;
  onBlocked: (result: MoveResult) => void;
  /** Whether the search `query` is one of the inbox's groups (Settings › Inbox › Your groups). */
  grouped?: (query: string) => boolean;
  /** Show the mail `query` finds as one row of the inbox (`on`), or no longer; `name` names a new one. */
  onGroup?: (query: string, name: string, on: boolean) => void;
  onFailed: (error: unknown) => void;
}) {
  const [explanation, setExplanation] = useState<Explanation | null>(null);
  const [copied, setCopied] = useState(false);
  const [position, setPosition] = useState<{ left: number; top: number } | null>(null);
  const card = useRef<HTMLDivElement>(null);
  useDialogFocus(card);
  useShortcuts({ Escape: onClose }, { modal: true });
  const { person, accountId, messageId } = request;
  const address = explanation?.sender?.address ?? person.address ?? "";
  const sender = explanation?.sender ?? null;

  const load = useCallback(() => {
    explain(messageId).then(setExplanation, onFailed);
  }, [messageId, onFailed]);
  useEffect(load, [load]);

  // Who they are in the person's contacts (ADR-0022), if they are there.
  const [contact, setContact] = useState<Contact | null>(null);
  useEffect(() => {
    setContact(null);
    if (!address) return;
    let current = true;
    lookupContacts(address).then(
      (found) => {
        if (current) setContact(found[0] ?? null);
      },
      () => {},
    );
    return () => {
      current = false;
    };
  }, [address]);
  const otherAddresses: Labelled[] = contact?.emails.filter((email) => email.value !== address.toLowerCase()) ?? [];
  const role = contact ? [contact.title, contact.organization].filter(Boolean).join(" · ") : "";
  const who = contact?.name || person.name || address;
  const first = who.split(/[\s@]/)[0] || who;

  // Their last few messages, from this computer's index.
  const [recent, setRecent] = useState<MessageSummary[] | null>(null);
  useEffect(() => {
    setRecent(null);
    if (!address) return;
    let current = true;
    searchMessages(searchTerm("from", address), { accountId, limit: RECENT }).then(
      (result) => {
        if (current) setRecent(result.messages);
      },
      () => {
        if (current) setRecent([]);
      },
    );
    return () => {
      current = false;
    };
  }, [address, accountId]);
  const [saved, setSaved] = useState(false);
  const saveCard = () => {
    saveContactCard(person.name, address).then((path) => setSaved(path !== null), onFailed);
  };

  useLayoutEffect(() => {
    const box = card.current?.getBoundingClientRect();
    if (!box) return;
    const { anchor } = request;
    let left = "rect" in anchor ? anchor.rect.left : anchor.x;
    let top = "rect" in anchor ? anchor.rect.bottom + 6 : anchor.y;
    if (top + box.height > window.innerHeight - MARGIN && "rect" in anchor) top = anchor.rect.top - box.height - 6;
    left = Math.max(MARGIN, Math.min(left, window.innerWidth - box.width - MARGIN));
    top = Math.max(MARGIN, Math.min(top, window.innerHeight - box.height - MARGIN));
    setPosition({ left, top });
  }, [request, explanation]);

  const choose = (policy: Policy | null, priority: boolean) => {
    if (!address) return;
    setSender(accountId, address, { policy, priority }).then(load, onFailed);
  };
  const block = () => {
    if (!address) return;
    onClose();
    blockSender(accountId, address, !sender?.blocked).then(onBlocked, onFailed);
  };
  // Everyone at their company or service; not offered for gmail.com and the like.
  const company = blockableDomain(address);
  const domain = sender?.blocked ? null : company;
  const everyone = explanation?.domain ?? null;
  // Their domain's choice, as one value: a section, priority, or the rules.
  const domainChoice = everyone?.policy ?? (everyone?.priority ? "priority" : "auto");
  const chooseForDomain = (value: string) => {
    if (!company) return;
    const policy = value === "auto" || value === "priority" ? null : (value as Policy);
    setSender(accountId, company, { policy, priority: value === "priority" }).then(load, onFailed);
  };
  const blockDomain = () => {
    if (!domain) return;
    onClose();
    blockSender(accountId, domain).then(onBlocked, onFailed);
  };
  const copy = () => {
    void navigator.clipboard?.writeText(address).then(() => setCopied(true), () => {});
  };
  // Their mail, or everyone's at their company, as one row of the inbox: a saved search shown as a group.
  const groupRow = (query: string, name: string, label: string) => {
    const on = grouped?.(query) ?? false;
    return (
      <button
        type="button"
        className="sender-row"
        role="switch"
        aria-checked={on}
        onClick={() => onGroup?.(query, name, !on)}
      >
        <Icon name="sections" size={16} />
        <span>
          {label}
          <span className="muted sender-row-detail">{t("One row in the inbox by priority")}</span>
        </span>
        <span className={on ? "toggle on" : "toggle"} aria-hidden="true" />
      </button>
    );
  };

  return (
    <div className="menu-layer" onMouseDown={onClose}>
      <div
        ref={card}
        className={position ? "sender-card" : "sender-card measuring"}
        role="dialog"
        aria-label={t("About {who}", { who: person.name || address })}
        tabIndex={-1}
        style={position ?? undefined}
        onMouseDown={(event) => event.stopPropagation()}
      >
        <div className="sender-head">
          <Avatar person={person} size="xl" />
          <div className="sender-who">
            <strong>{who}</strong>
            {role && <span className="sender-role">{role}</span>}
            <span className="sender-address">
              {address}
              <button type="button" className="icon-btn small" title={copied ? t("Copied") : t("Copy the address")} aria-label={t("Copy the address")} onClick={copy}>
                <Icon name={copied ? "check" : "copy"} size={13} />
              </button>
            </span>
          </div>
        </div>
        {/* Where they stand: in the contacts or not, a priority, blocked. */}
        <div className="sender-pills">
          {contact ? (
            <span className="sender-pill ok">
              <Icon name="check" size={12} />
              {contact.book ? t("In your contacts · {book}", { book: contact.book }) : t("In your contacts")}
            </span>
          ) : (
            <span className="sender-pill">{t("Not in your contacts")}</span>
          )}
          {sender?.priority && (
            <span className="sender-pill warm">
              <Icon name="bolt" size={12} />
              {t("Priority")}
            </span>
          )}
          {sender?.blocked && <span className="sender-pill danger">{t("Blocked")}</span>}
        </div>
        {sender?.first_at != null && (
          <p className="sender-since muted small">
            {(sender.received ?? 0) > 1
              ? t("First wrote on {date} · {count} since", { date: dayDate(sender.first_at), count: String((sender.received ?? 0) - 1) })
              : t("First wrote on {date}", { date: dayDate(sender.first_at) })}
          </p>
        )}
        {contact && (contact.phones.length > 0 || otherAddresses.length > 0 || (contact.addresses ?? []).length > 0) && (
          <ul className="sender-contact" aria-label={t("From your contacts")}>
            {contact.phones.map((phone) => (
              <li key={`tel:${phone.value}`}>
                <Icon name="phone" size={14} />
                <span className="sender-contact-value">{phone.value}</span>
                {labelWords(phone.label) && <span className="muted">{labelWords(phone.label)}</span>}
              </li>
            ))}
            {otherAddresses.map((email) => (
              <li key={`mail:${email.value}`}>
                <Icon name="mail" size={14} />
                <span className="sender-contact-value">{email.value}</span>
                {labelWords(email.label) && <span className="muted">{labelWords(email.label)}</span>}
              </li>
            ))}
            {(contact.addresses ?? []).map((place) => (
              <li key={`adr:${place.value}`}>
                <Icon name="place" size={14} />
                <span className="sender-contact-value">{place.value}</span>
                {labelWords(place.label) && <span className="muted">{labelWords(place.label)}</span>}
              </li>
            ))}
          </ul>
        )}
        {recent && recent.length > 0 && (
          <section className="sender-recent" aria-label={t("Recent mail from {who}", { who: first })}>
            <h4 className="sender-group">{t("Recent with {who}", { who: first })}</h4>
            <ul>
              {recent.map((message) => (
                <li key={message.id}>
                  <span className="sender-recent-subject">{message.subject || t("(no subject)")}</span>
                  <span className="muted">{listDate(message.received_at)}</span>
                </li>
              ))}
            </ul>
            {onSearch && (
              <button type="button" className="link sender-recent-all" onClick={() => onSearch(address)}>
                {t("All mail from them")}
              </button>
            )}
          </section>
        )}
        <div className="sender-actions">
          <button type="button" className="btn small primary" onClick={() => onWrite(person)}>
            <Icon name="compose" size={15} />
            {t("Write")}
          </button>
          {!contact && address && (
            <button type="button" className="btn small" onClick={saveCard} title={t("A .vcf file for your contacts app: Regards never writes to the server.")}>
              <Icon name={saved ? "check" : "download"} size={15} />
              {saved ? t("Saved") : t("Save as .vcf…")}
            </button>
          )}
          {onSearch && (!recent || recent.length === 0) && (
            <button type="button" className="btn small" title={address} onClick={() => onSearch(address)} disabled={!address}>
              <Icon name="search" size={15} />
              {t("All mail from them")}
            </button>
          )}
        </div>
        {/* The mail rules, folded: one line says what is chosen. */}
        <details className="sender-fold">
          <summary>
            <Icon name="mail" size={16} />
            <span>
              <strong>{t("Mail from {who}", { who: first })}</strong>
              <span className="muted">
                {sender
                  ? [sender.priority ? t("Priority") : null, policyWords(sender.policy), sender.quiet ? t("no notifications") : null].filter(Boolean).join(" · ")
                  : "…"}
              </span>
            </span>
            <Icon name="chevronRight" size={14} className="fold-chevron" />
          </summary>
          <div className="sender-rows">
            <div className="sender-row why">
              <Icon name="info" size={16} />
              <span>
                <strong>{t("Why is this here?")}</strong>
                <span className="muted">
                  {explanation ? t("In {section}. {reason}", { section: SECTION_LABELS[explanation.section], reason: reasonText(explanation) }) : "…"}
                </span>
              </span>
            </div>
            <label className="sender-row">
              <Icon name="inbox" size={16} />
              <span>{t("Section")}</span>
              <Select
                className="sender-section"
                label={t("Where their mail goes")}
                value={sender?.policy ?? "auto"}
                disabled={!sender}
                options={sections()}
                onChange={(value) => choose(value === "auto" ? null : (value as Policy), sender?.priority ?? false)}
              />
            </label>
            <button
              type="button"
              className="sender-row"
              role="switch"
              aria-checked={sender?.priority ?? false}
              onClick={() => choose(sender?.policy ?? null, !(sender?.priority ?? false))}
              disabled={!sender || everyone?.priority === true}
            >
              <Icon name="bolt" size={16} />
              <span>
                {t("Priority sender")}
                {everyone?.priority && (
                  <span className="muted sender-row-detail">{t("Everyone at {domain} is", { domain: company?.slice(1) ?? "" })}</span>
                )}
              </span>
              <span className={sender?.priority ? "toggle on" : "toggle"} aria-hidden="true" />
            </button>
            <button
              type="button"
              className="sender-row"
              role="switch"
              aria-checked={sender?.quiet ?? false}
              disabled={!sender}
              onClick={() => {
                if (address) setSenderQuiet(accountId, address, !(sender?.quiet ?? false)).then(load, onFailed);
              }}
            >
              <Icon name="bellOff" size={16} />
              <span>
                {t("No notifications")}
                <span className="muted sender-row-detail">{t("Their mail comes in quietly")}</span>
              </span>
              <span className={sender?.quiet ? "toggle on" : "toggle"} aria-hidden="true" />
            </button>
            {onGroup && address && groupRow(searchTerm("from", address), person.name || address, t("Group their mail"))}
          </div>
        </details>
        {company && (
          <details className="sender-fold">
            <summary>
              <Icon name="people" size={16} />
              <span>
                <strong>{t("Everyone at {domain}", { domain: company.slice(1) })}</strong>
                <span className="muted">{explanation ? (domainChoice === "priority" ? t("Priority") : policyWords(domainChoice)) : "…"}</span>
              </span>
              <Icon name="chevronRight" size={14} className="fold-chevron" />
            </summary>
            <div className="sender-rows">
              <label className="sender-row">
                <Icon name="people" size={16} />
                <span>{t("Section")}</span>
                <Select
                  className="sender-section"
                  label={t("Where mail from everyone at {domain} goes", { domain: company.slice(1) })}
                  value={domainChoice}
                  disabled={!explanation}
                  options={[sections()[0], { id: "priority", label: t("Priority") }, ...sections().slice(1)]}
                  onChange={chooseForDomain}
                />
              </label>
              {onGroup && groupRow(searchTerm("from", company), company.slice(1), t("Group everyone at {domain}", { domain: company.slice(1) }))}
            </div>
          </details>
        )}
        {address && (
          <SenderNotes
            accountId={accountId}
            address={address}
            name={person.name ?? null}
            onHolds={onHolds}
            onFailed={onFailed}
          />
        )}
        <details className="sender-fold danger">
          <summary>
            <Icon name="thumbDown" size={16} />
            <span>
              <strong>{sender?.blocked ? t("Blocked") : t("Block")}</strong>
              <span className="muted">{sender?.blocked ? t("Their mail goes to Junk") : domain ? t("Sender, or everyone at this domain") : t("Their mail goes to Junk")}</span>
            </span>
            <Icon name="chevronRight" size={14} className="fold-chevron" />
          </summary>
          <div className="sender-rows">
          <button type="button" className="sender-row danger" onClick={block} disabled={!address}>
            <Icon name="thumbDown" size={16} />
            <span>{sender?.blocked ? t("Unblock sender") : t("Block sender")}</span>
          </button>
          {domain && (
            <button type="button" className="sender-row danger" onClick={blockDomain}>
              <Icon name="thumbDown" size={16} />
              <span>
                {t("Block everyone at {domain}", { domain: domain.slice(1) })}
                <span className="muted sender-row-detail">{t("Their mail goes to Junk, and so does what anyone there sends later")}</span>
              </span>
            </button>
          )}
          </div>
        </details>
      </div>
    </div>
  );
}

/**
 * What the account knows of them (ADR-0020): one fact per note, by the
 * person or an agent, kept on this computer. Each can be edited (it is the
 * person's then) or removed; a new one is added at the bottom. Hidden while
 * notes are off.
 */
function SenderNotes({
  accountId,
  address,
  name,
  onHolds,
  onFailed,
}: {
  accountId: string;
  address: string;
  name: string | null;
  onHolds?: () => void;
  onFailed: (error: unknown) => void;
}) {
  const [on, setOn] = useState<boolean | null>(null);
  const [notes, setNotes] = useState<Note[]>([]);
  const [all, setAll] = useState(false);
  const [editing, setEditing] = useState<{ id: number; text: string } | null>(null);
  const [adding, setAdding] = useState("");
  const load = useCallback(() => {
    listNotes(accountId, address).then(setNotes, onFailed);
  }, [accountId, address, onFailed]);
  useEffect(load, [load]);
  useEffect(() => {
    noteSettings().then(
      (settings) => setOn(settings.on),
      () => setOn(false),
    );
  }, []);
  // Agents' notes about them that wait for the person.
  const waiting = usePendingHolds().filter((hold) => {
    const about = (hold.params as { address?: unknown } | null)?.address;
    return hold.reason === "note" && hold.account_id === accountId && String(about ?? "").toLowerCase() === address.toLowerCase();
  }).length;
  if (on !== true) return null;

  const who = name || address;
  const first = who.split(/[\s@]/)[0] || who;
  const shown = all ? notes : notes.slice(0, NOTES_SHOWN);
  const add = () => {
    const text = adding.trim();
    if (!text) return;
    addNote({ account_id: accountId, address, text }).then(() => {
      setAdding("");
      setAll(true);
      load();
    }, onFailed);
  };
  const save = () => {
    const text = editing?.text.trim();
    if (!editing || !text) return;
    updateNote(editing.id, text).then(() => {
      setEditing(null);
      load();
    }, onFailed);
  };
  const remove = (id: number) => {
    removeNote(id).then(load, onFailed);
  };
  const about = (note: Note) =>
    [
      note.by === "person" ? t("You") : null,
      listDate(note.updated_at),
      note.from_subject ? t("from “{subject}”", { subject: note.from_subject }) : null,
      note.from_address && note.from_address !== note.address ? t("sent by {address}", { address: note.from_address }) : null,
    ]
      .filter(Boolean)
      .join(" · ");

  return (
    <section className="sender-notes" aria-label={t("Notes about {who}", { who })}>
      <div className="notes-head">
        <Icon name="text" size={16} />
        <strong>{t("Notes")}</strong>
        {notes.length > 0 && <span className="muted">{notes.length}</span>}
        <span className="notes-where muted">{t("On this computer only")}</span>
      </div>
      {notes.length === 0 && (
        <p className="notes-empty muted">{t("Nothing yet. Add what's worth remembering: who decides, what they prefer.")}</p>
      )}
      {notes.length > 0 && (
        <ul className="notes-list">
          {shown.map((note) => (
            <li key={note.id} className="note-item">
              {editing?.id === note.id ? (
                <div className="note-edit">
                  <input
                    aria-label={t("Note")}
                    maxLength={NOTE_MAX}
                    value={editing.text}
                    onChange={(event) => setEditing({ id: note.id, text: event.target.value })}
                    onKeyDown={(event) => {
                      if (composing(event)) return;
                      if (event.key === "Enter") save();
                      if (event.key === "Escape") {
                        event.stopPropagation();
                        setEditing(null);
                      }
                    }}
                    autoFocus
                  />
                  <div className="note-edit-buttons">
                    <button type="button" className="btn small" onClick={() => setEditing(null)}>
                      {t("Cancel")}
                    </button>
                    <button type="button" className="btn small primary" onClick={save} disabled={!editing.text.trim()}>
                      {t("Save")}
                    </button>
                  </div>
                </div>
              ) : (
                <>
                  <p className="note-text">{note.text}</p>
                  <p className="note-meta muted">
                    {note.by === "agent" && (
                      <span className="note-agent">
                        <Icon name="agent" size={11} />
                        {t("Agent")}
                      </span>
                    )}
                    <span>{about(note)}</span>
                  </p>
                  <span className="note-actions">
                    <button
                      type="button"
                      className="icon-btn small"
                      title={t("Edit the note")}
                      aria-label={t("Edit the note")}
                      onClick={() => setEditing({ id: note.id, text: note.text })}
                    >
                      <Icon name="compose" size={13} />
                    </button>
                    <button
                      type="button"
                      className="icon-btn small"
                      title={t("Remove the note")}
                      aria-label={t("Remove the note")}
                      onClick={() => remove(note.id)}
                    >
                      <Icon name="trash" size={13} />
                    </button>
                  </span>
                </>
              )}
            </li>
          ))}
        </ul>
      )}
      {notes.length > NOTES_SHOWN && (
        <button type="button" className="notes-more" onClick={() => setAll(!all)}>
          {all ? t("Show fewer") : t("Show all {count}", { count: notes.length })}
        </button>
      )}
      {waiting > 0 && onHolds && (
        <button type="button" className="notes-waiting" onClick={onHolds}>
          <Icon name="agent" size={13} />
          <span>{tn(waiting, "1 note from an agent waits for you", "{count} notes from agents wait for you")}</span>
          <Icon name="chevronRight" size={13} />
        </button>
      )}
      <div className="notes-add">
        <input
          aria-label={t("Add a note about {who}", { who })}
          placeholder={t("Add a note about {who}…", { who: first })}
          maxLength={NOTE_MAX}
          value={adding}
          onChange={(event) => setAdding(event.target.value)}
          onKeyDown={(event) => {
            if (composing(event)) return;
            if (event.key === "Enter") add();
          }}
        />
        <button type="button" className="btn small primary" onClick={add} disabled={!adding.trim()}>
          {t("Add")}
        </button>
      </div>
    </section>
  );
}

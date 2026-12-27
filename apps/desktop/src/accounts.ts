import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import type { OutboxEntry } from "./compose";
import type { Section } from "./smart";

export type ConnectionSecurity = "tls" | "starttls";

export interface ServerSettings {
  host: string;
  port: number;
  security: ConnectionSecurity;
}

/** Providers Regards can sign in with by OAuth (ADR-0018). */
export type Provider = "microsoft" | "google";

/** How an account signs in. */
export type SignIn = "password" | Provider;

/** Mirrors `AccountSummary` in `regards-ipc` (wire names are snake_case). */
export interface AccountSummary {
  id: string;
  display_name: string;
  email: string;
  username: string;
  imap: ServerSettings;
  smtp: ServerSettings;
  imap_capabilities: string[];
  created_at: number;
  /** What agents may do with it (see agents.ts); "off" until its owner allows them. */
  agent_access?: import("./agents").AgentAccess;
  /** The copy every new draft gets, if any. */
  auto_copy?: AutoCopy;
  /**
   * An agent's send goes after this many seconds, which the person can call
   * it back in (see `setAgentSend`); absent: each waits for approval.
   */
  agent_send_window?: number;
  /** How it signs in; "password" when the daemon does not say. */
  sign_in?: SignIn;
  /**
   * Its OAuth sign-in expired or was withdrawn: it neither syncs nor sends
   * until signed in again (`startOauth` with its provider and address).
   */
  needs_sign_in?: boolean;
}

/** Mirrors `AccountInput` in `src-tauri/src/main.rs`. IMAP always uses TLS. */
export interface AccountInput {
  displayName: string;
  email: string;
  username: string | null;
  password: string;
  imapHost: string;
  imapPort: number;
  smtpHost: string;
  smtpPort: number;
  smtpSecurity: ConnectionSecurity;
  /**
   * Add it without signing in to the SMTP server first (a network that
   * blocks the mail ports): the first send says what is wrong instead.
   */
  skipSendCheck?: boolean;
}

/** Why a server turned an account down; mirrors `AccountCheckFailure` in `regards-ipc`. */
export type AccountCheckFailure =
  | "connect"
  | "tls"
  | "no_common_encryption"
  | "timeout"
  | "not_imap"
  | "auth_failed"
  | "login_disabled"
  | "protocol";

/** Mirrors `AccountCheckDetails` in `regards-ipc`: what failed, so the form can say what to change. */
export interface AccountCheckDetails {
  reason: AccountCheckFailure;
  /** "imap": receiving; "smtp": sending (the receiving check passed). */
  server: "imap" | "smtp";
  /** The user names the server refused, in the order tried. */
  tried?: string[];
}

/**
 * How `addAccount` and `setLogin` fail. `check` says what a server refused;
 * it is null when no server was asked (a duplicate address, a missing
 * field, no daemon).
 */
export class AccountCheckError extends Error {
  readonly check: AccountCheckDetails | null;

  constructor(message: string, check: AccountCheckDetails | null) {
    super(message);
    this.name = "AccountCheckError";
    this.check = check;
  }

  /** Only the message, as the plain text these calls failed with before. */
  override toString(): string {
    return this.message;
  }
}

async function checked<T>(call: Promise<T>): Promise<T> {
  try {
    return await call;
  } catch (failure) {
    const { message, check } = (failure ?? {}) as { message?: unknown; check?: AccountCheckDetails };
    throw new AccountCheckError(typeof message === "string" ? message : String(failure), check ?? null);
  }
}

export function listAccounts(): Promise<AccountSummary[]> {
  return invoke<AccountSummary[]>("account_list");
}

/**
 * Signs in to the servers to check the details, then saves the account.
 * Without a user name it tries the address, then the part before its @.
 * Fails with an `AccountCheckError`.
 */
export function addAccount(input: AccountInput): Promise<AccountSummary> {
  return checked(invoke<AccountSummary>("account_add", { input }));
}

/**
 * Rename an account (as listed in Regards). The name it sends with follows,
 * unless it was set to something else (identities).
 */
export function updateAccount(id: string, displayName: string): Promise<AccountSummary> {
  return invoke<AccountSummary>("account_update", { id, displayName });
}

/**
 * The order every screen lists the accounts in, first to last; any left out
 * keep their order after these. Answers with the accounts in their new order.
 */
export function saveAccountOrder(ids: string[]): Promise<AccountSummary[]> {
  return invoke<AccountSummary[]>("account_reorder", { ids });
}

/**
 * A password account's new sign-in. `password: null` keeps the one it has,
 * so only the servers or user name change. IMAP always uses TLS.
 */
export interface LoginInput {
  id: string;
  username: string | null;
  password: string | null;
  imapHost: string;
  imapPort: number;
  smtpHost: string;
  smtpPort: number;
  smtpSecurity: ConnectionSecurity;
}

/**
 * Change a password account's password, user name or servers, for example
 * after the password was changed at the provider. The daemon signs in to
 * the IMAP server with them first: on refusal it throws an
 * `AccountCheckError`, as `addAccount` does, and nothing changes. The
 * account keeps its mail, drafts and outbox, syncs again, and what waited
 * to be sent goes.
 */
export function setLogin(input: LoginInput): Promise<AccountSummary> {
  return checked(invoke<AccountSummary>("account_set_login", { input }));
}

/** A copy every new draft of an account gets: Cc or Bcc to one address. */
export interface AutoCopy {
  kind: "cc" | "bcc";
  address: string;
}

/**
 * Always copy new drafts of an account (`null`: no longer). Applied when a
 * draft is made, by the daemon, so drafts from the CLI and agents get it
 * too; not added when the address is already a recipient.
 */
export function setAutoCopy(accountId: string, autoCopy: AutoCopy | null): Promise<void> {
  return invoke<void>("account_set_auto_copy", { accountId, autoCopy });
}

/**
 * Download recent inbox mail ahead (off by default): the inboxes' messages
 * of the last 30 days, up to 25 MB each, so they open at once, offline too,
 * and their whole text is searchable. It costs data and disk space.
 */
/** How messages are shown, kept by the service. */
export interface ReadingSettings {
  /**
   * Links in messages lose their tracking parameters (`utm_…`, `fbclid` …)
   * before they can be opened. On by default. Links through a click-counting
   * address stay so: only the parameters go.
   */
  clean_links: boolean;
}

export const readingSettings = () => invoke<ReadingSettings>("reading_settings");
export const setReadingSettings = (settings: ReadingSettings) =>
  invoke<void>("set_reading_settings", { settings });

export const prefetchOn = () => invoke<boolean>("prefetch_get");
export const setPrefetch = (on: boolean) => invoke<void>("prefetch_set", { on });

export function removeAccount(id: string): Promise<void> {
  return invoke<void>("account_remove", { id });
}

/** Where `discoverAccount` found the servers. */
export type DiscoverSource = "known" | "mx" | "dns" | "file" | "database" | "guess";

/** Mirrors `DiscoverResult`: a proposal for the form, checked when the account is added. */
export interface Discovered {
  /** `null`: nothing found; ask for the servers. */
  source: DiscoverSource | null;
  /**
   * What people know the provider as ("Infomaniak", "Google Workspace"),
   * or the name its settings file gives; absent for servers found by DNS or by their usual names.
   */
  provider_name?: string;
  imap: ServerSettings | null;
  smtp: ServerSettings | null;
  /** The provider's OAuth sign-in, if Regards knows one: offer it when `oauthProviders()` has it. */
  oauth?: Provider;
  /** Only OAuth works (Outlook.com, Hotmail): no password form. */
  oauth_only: boolean;
  /** What to tell the person about the password, such as making an app password. */
  password_help?: string;
  /**
   * The provider lets no mail app in (Proton Mail, Tuta, HEY): what to tell
   * the person, instead of asking for a password or servers.
   */
  no_imap?: string;
  /** Servers only the domain's DNS records name, and not on the domain: name them before the password is typed. */
  elsewhere?: string[];
}

/**
 * An address's mail servers, before the person types any: known providers
 * at once; otherwise DNS (Microsoft 365 or Google Workspace behind a
 * domain, SRV records) and the usual names (`imap.`, `mail.`, `smtp.`),
 * each checked. A few seconds at most; call it once the address is typed.
 */
export function discoverAccount(email: string): Promise<Discovered> {
  return invoke<Discovered>("account_discover", { email });
}

/** Mirrors `ServerCheckResult`: whether one server answered. Nothing signed in. */
export interface ServerCheck {
  /** Absent: it answered, with a certificate valid for it. */
  reason?: AccountCheckFailure;
  /**
   * A sending server that did not answer: other settings on the same host
   * that did ("Use 465"), best first.
   */
  suggestion?: ServerSettings;
}

/**
 * Check one server of the server form as it is left: "imap" (always TLS)
 * or "smtp". Takes a few seconds at most; a wrong password still shows
 * only when the account is added.
 */
export function checkServer(server: "imap" | "smtp", settings: ServerSettings): Promise<ServerCheck> {
  return invoke<ServerCheck>("account_check_server", { server, settings });
}

/** The providers this version can sign in with; the others take a password (or app password). */
export async function oauthProviders(): Promise<Provider[]> {
  const result = await invoke<{ providers: Provider[] }>("account_oauth_providers");
  return result.providers;
}

export interface OauthStarted {
  /** For `finishOauth` and `cancelOauth`. */
  flow_id: string;
  /** The provider's sign-in page, already opened in the browser; to show if none opened. */
  url: string;
}

/**
 * Begin signing in with a provider: its page opens in the system browser.
 * Then call `finishOauth`, and offer to cancel while it waits.
 */
export function startOauth(provider: Provider, email: string | null): Promise<OauthStarted> {
  return invoke<OauthStarted>("account_oauth_start", { provider, email });
}

/**
 * Waits for the person to sign in in the browser (up to 10 minutes), then
 * adds the account, or renews the sign-in of the account with that address.
 * Rejects with the reason if they said no, gave up or took too long.
 */
export function finishOauth(flowId: string): Promise<AccountSummary> {
  return invoke<AccountSummary>("account_oauth_finish", { flowId });
}

/** Give up a sign-in; the waiting `finishOauth` rejects. */
export function cancelOauth(flowId: string): Promise<void> {
  return invoke<void>("account_oauth_cancel", { flowId });
}

const PROVIDER_DOMAINS: Record<string, Provider> = {
  "outlook.com": "microsoft",
  "hotmail.com": "microsoft",
  "live.com": "microsoft",
  "msn.com": "microsoft",
  "outlook.fr": "microsoft",
  "hotmail.fr": "microsoft",
  "live.fr": "microsoft",
  "hotmail.co.uk": "microsoft",
  "outlook.de": "microsoft",
  "hotmail.de": "microsoft",
  "gmail.com": "google",
  "googlemail.com": "google",
};

/**
 * The provider whose sign-in to offer for an address, as the daemon judges
 * it (`Provider::for_address`). Work and school addresses on Microsoft 365 or
 * Google Workspace are not recognised: offer the buttons anyway.
 */
export function providerFor(email: string): Provider | null {
  const at = email.lastIndexOf("@");
  if (at === -1) return null;
  return PROVIDER_DOMAINS[email.slice(at + 1).trim().toLowerCase()] ?? null;
}

export type Role = "inbox" | "sent" | "drafts" | "trash" | "junk" | "archive" | "all" | "flagged";

export interface MailboxSummary {
  id: number;
  name: string;
  delimiter: string | null;
  role: Role | null;
  selectable: boolean;
  /** Unread messages (for the inbox, not counting those set aside or snoozed), when the daemon says. */
  unread?: number;
}

export interface SyncState {
  running: boolean;
  last_success_at: number | null;
  last_error: string | null;
  /** A push connection is waiting for new mail. */
  push_active: boolean;
  /** Why the push connection keeps failing, until it works again: new mail then arrives only when synced. */
  push_error?: string;
}

export interface MailboxListResult {
  mailboxes: MailboxSummary[];
  sync: SyncState;
}

/**
 * A new folder on the server, at the top of the account (`parentId: null`)
 * or inside another (Spark: Ctrl+Shift+U). Throws the server's words if it
 * says no, and "there is a folder with that name already".
 */
export function createFolder(accountId: string, parentId: number | null, name: string): Promise<MailboxSummary> {
  return invoke<MailboxSummary>("mailbox_create", { accountId, parentId, name });
}

/**
 * Rename a folder: its own name, not its path. The folders inside follow,
 * and all keep their mail. Not Inbox, Sent, Drafts, Trash, Junk or Archive.
 */
export function renameFolder(mailboxId: number, name: string): Promise<MailboxSummary> {
  return invoke<MailboxSummary>("mailbox_rename", { mailboxId, name });
}

/**
 * Delete a folder, the folders inside it and all their mail, on the server.
 * It cannot be undone: confirm first, saying how much mail goes. Not a role folder.
 */
export function deleteFolder(mailboxId: number): Promise<void> {
  return invoke<void>("mailbox_delete", { mailboxId });
}

/** Delete everything in Trash or Junk for good. It cannot be undone: confirm first. */
export function emptyFolder(mailboxId: number): Promise<{ deleted: number }> {
  return invoke("mailbox_empty", { mailboxId });
}

/** The roles an account files mail into, in the order Settings shows them. */
export type FiledRole = "sent" | "drafts" | "trash" | "archive" | "junk";

/** One of the folders an account files mail into, and which folder it is. */
export interface MailboxRoleView {
  role: FiledRole;
  /** Where Regards files that mail (for Archive on Gmail, All Mail); null: the account has none. */
  mailbox_id: number | null;
  /** The person chose that folder; false: the server marks or names it so, or Regards made it. */
  chosen: boolean;
  /** The folder Regards files it in when the person chose none: the one the server marks or names so. */
  automatic: number | null;
  /** Why the server would not make the missing folder, in its words, if it refused. */
  refusal: string | null;
}

export interface MailboxRolesResult {
  /** Sent, Drafts, Trash, Archive and Junk, in that order. */
  roles: MailboxRoleView[];
}

/**
 * Which folder each of Sent, Drafts, Trash, Archive and Junk is. Regards makes
 * the ones a server lacks on its own; `refusal` says why one is still missing.
 */
export function folderRoles(accountId: string): Promise<MailboxRolesResult> {
  return invoke<MailboxRolesResult>("mailbox_roles", { accountId });
}

/**
 * Choose the folder for a role, or `null`: the one the server marks or names
 * so. Throws for the inbox, a folder that holds no mail, or one that already
 * is another role.
 */
export function setFolderRole(accountId: string, role: FiledRole, mailboxId: number | null): Promise<MailboxRolesResult> {
  return invoke<MailboxRolesResult>("mailbox_set_role", { accountId, role, mailboxId });
}

/** Ask the server now to make the missing folder for a role (Settings' "Try again"). */
export function makeFolderRole(accountId: string, role: FiledRole): Promise<MailboxRolesResult> {
  return invoke<MailboxRolesResult>("mailbox_make_role", { accountId, role });
}

export function listMailboxes(accountId: string): Promise<MailboxListResult> {
  return invoke<MailboxListResult>("mailbox_list", { accountId });
}

/** Syncs now; resolves when the sync is done, rejects with the reason if it failed. */
export function syncAccount(accountId: string): Promise<unknown> {
  return invoke("account_sync", { accountId });
}

/**
 * Support › Troubleshooting: drop an account's mail on this device and fetch
 * it again, newest first, as after adding it. The account and its settings,
 * drafts, outbox, pins, snoozes and reminders stay; a reply still waiting
 * goes out, but its original is not marked answered. Resolves with how many
 * messages were dropped, once the mail starts coming back.
 */
export function resyncAccount(accountId: string): Promise<number> {
  return invoke<number>("account_resync", { accountId });
}

export interface Person {
  name: string | null;
  address: string | null;
}

export interface MessageCursor {
  received_at: number;
  id: number;
}

export interface MessageSummary {
  id: number;
  /** The folder it is in, or on its way to. */
  mailbox_id: number;
  uid: number;
  subject: string;
  from: Person | null;
  /** The first few recipients (To, then Cc). */
  to: Person[];
  received_at: number;
  sent_at: number | null;
  seen: boolean;
  flagged: boolean;
  answered: boolean;
  size: number | null;
  /** Pinned on this device. */
  pinned: boolean;
  /** Its conversation is muted: new mail in it tells of nothing. */
  muted?: boolean;
  /** Its conversation was made a priority: its mail goes in Priority, whoever sends it. */
  priority?: boolean;
  /** Set aside: out of the inbox until brought back. */
  aside: boolean;
  /** Out of the inbox until then (Unix ms), if snoozed. */
  snoozed_until: number | null;
  /** "Remind me if no reply by" then (Unix ms). */
  remind_at: number | null;
  /** A reminder came due with no reply: shown in the inbox until done (archive). */
  reminded: boolean;
  /**
   * Its place in the list: `received_at`, except in the inbox for what came
   * back to it (a snooze that ended, a reminder), listed by when it did.
   */
  listed_at: number;
  /** The start of its text, for the list's third line, when the daemon has it. */
  preview?: string | null;
  /** It has attached files (not inline images), when the daemon says. */
  has_attachments?: boolean;
  /** How many messages its conversation has, when the daemon says. */
  thread_size?: number;
  /** Its Smart Inbox section, once sorted (inbox mail). */
  section?: Section | null;
  /** Its sender is blocked in its account (address or domain): the list dims it. */
  blocked?: boolean;
}

export interface MessageListResult {
  messages: MessageSummary[];
  next: MessageCursor | null;
}

/** A page of a mailbox's messages, newest first; pass `next` back for the following page. */
/**
 * A page of a folder. In the inbox, of one Smart Inbox section (see
 * smart.ts) when `section` is given, and only read (`true`) or unread
 * (`false`) mail when `seen` is: the card view's cards.
 * With `withDone`, the inbox (with neither) also lists the account's Done
 * mail by date, as Spark's Show Done (Ctrl+E): those rows have the
 * Archive's (or All Mail's) `mailbox_id`; show them as done, greyed.
 */
export function listMessages(
  mailboxId: number,
  before: MessageCursor | null,
  limit: number | null = null,
  section: string | null = null,
  seen: boolean | null = null,
  withDone = false,
): Promise<MessageListResult> {
  return invoke<MessageListResult>("message_list", { mailboxId, before, limit, section, seen, withDone });
}

/**
 * How an attachment may be opened: "warn" (web pages, SVG, macro-enabled
 * Office files, archives, no extension) after a confirmation; "save_only"
 * (programs, scripts, shortcuts, disguised names) not from Regards at all.
 */
export type AttachmentRisk = "open" | "warn" | "save_only";

export interface Attachment {
  /** The sender's name for it, without folders or direction marks. */
  name: string | null;
  /** As the sender declared it: not to be trusted. */
  mime: string;
  size: number;
  /** Shown inside the message (an image the HTML refers to) rather than attached. */
  inline: boolean;
  risk: AttachmentRisk;
  /** What the app can show of it by itself (attachments.ts), judged by its bytes. */
  preview: "image" | "text" | null;
}

export interface MessageDetail {
  message: MessageSummary;
  /** The folder it is in, or on its way to. */
  mailbox_id: number;
  to: Person[];
  cc: Person[];
  text: string;
  has_html: boolean;
  /** Remote images in the HTML version, not loaded unless asked for. */
  remote_images: number;
  /**
   * The person lets this sender's (or its domain's) remote images load: the
   * HTML shows them without asking (`setSenderImages` in smart.ts).
   */
  images_from_sender?: boolean;
  /** The mail server checked who it is from and could not confirm it: what the person allows that sender is not for this message. */
  sender_unconfirmed?: boolean;
  attachments: Attachment[];
  /** A link that opens it in Regards: by its Message-ID, so it still works once the message has moved. */
  link?: string;
}

/** One message with its body; downloaded from the server the first time. */
export function getMessage(id: number): Promise<MessageDetail> {
  return invoke<MessageDetail>("message_get", { id });
}

/** The stored message a `regards://message-id/…` link names, or null if none is. */
export function locateMessage(messageId: string): Promise<number | null> {
  return invoke<{ id: number | null }>("message_locate", { messageId }).then((result) => result.id);
}

/** Mirrors `MessageSource`: a message as it came, headers and all. */
export interface MessageSource {
  /** The RFC 5322 text. Show it as text (a <pre>), never as HTML. */
  text: string;
  /** Only the first megabyte is in `text`. */
  truncated: boolean;
  /** The whole message's size, in bytes. */
  size: number;
}

/** "See the original message": downloaded from the server the first time. */
export function messageSource(id: number): Promise<MessageSource> {
  return invoke<MessageSource>("message_source", { id });
}

export interface ThreadEntry {
  message: MessageSummary;
  mailbox_id: number;
  mailbox_name: string;
  mailbox_role: Role | null;
}

/** A reply being written in a conversation, not sent yet. */
export interface ThreadDraft {
  id: number;
  to: Person[];
  /** Its first words, without the quoted message under them. */
  preview: string;
  updated_at: number;
}

/** A reply in the Outbox: scheduled, waiting, or not sent. */
export interface ThreadUnsent {
  entry: OutboxEntry;
  /** Its first words; empty when its draft is gone. */
  preview: string;
}

/** The conversation a message belongs to, across folders, oldest first, and the replies being written in it or not gone yet. */
export function getThread(id: number): Promise<{ messages: ThreadEntry[]; drafts?: ThreadDraft[]; unsent?: ThreadUnsent[] }> {
  return invoke("thread_get", { id });
}

/**
 * Where the sandboxed reading frame loads a message's sanitised HTML from
 * (the `regards-mail` scheme, served by the desktop bridge with a strict CSP).
 * With `dark`, the page is darkened for the dark theme: the message inverted
 * with its hues kept and its pictures as sent, on the dark card's colour
 * (`--bg-elev`). Load it again when the theme changes.
 */
export function messageHtmlUrl(id: number, allowRemote: boolean, dark = false): string {
  return convertFileSrc(`message/${id}?remote=${allowRemote ? 1 : 0}${dark ? "&dark=1" : ""}`, "regards-mail");
}

/** Mark messages read or unread, flagged or not. Applied at once; the server is told in the background. */
/** Mark read or unread, flag or unflag; undoable (undo leaves alone what was changed again since). */
export function setFlags(
  ids: number[],
  flags: { seen?: boolean; flagged?: boolean },
): Promise<{ changed: number; undo: UndoInfo | null }> {
  return invoke("message_set_flags", { ids, seen: flags.seen ?? null, flagged: flags.flagged ?? null });
}

/**
 * "Mark all as read": every unread message of a folder, or of one Smart
 * Inbox section of it, with one undo. Only what is on this device: older
 * mail still being fetched keeps its state.
 */
export function markAllRead(
  mailboxId: number,
  section: Section | null = null,
): Promise<{ changed: number; undo: UndoInfo | null }> {
  return invoke("message_mark_all_read", { mailboxId, section });
}

export interface UndoInfo {
  id: number;
  description: string;
}

export interface MoveResult {
  moved: number;
  undo: UndoInfo | null;
}

/**
 * What unsubscribing did: the sender took a one-click request (`done`); an
 * email asking to leave is in the Outbox, undoable as a send (`sent`, its
 * `queued` as `sendDraft` gives it); or the list's page is to be opened in
 * the browser to finish there (`web`, always `https://`, through `openUrl`).
 */
export type UnsubscribeResult =
  | { kind: "done" }
  | { kind: "sent"; queued: { outbox_id: number; undo_until: number; send_at: number | null } }
  | { kind: "web"; url: string };

/**
 * Leave the mailing list a message came from (its `List-Unsubscribe`
 * header): one click where the sender takes one, else an email to the
 * list's address (from the address it writes to), else its page. Throws
 * when the message gives no way; newsletters and notifications usually do.
 * It acts outside the app: ask first, naming the sender.
 */
export function unsubscribe(id: number, undoSeconds: number | null = null): Promise<UnsubscribeResult> {
  return invoke<UnsubscribeResult>("message_unsubscribe", { id, undoSeconds });
}

/**
 * Each message with the rest of its conversation in the same folder (not
 * deleted): what an action on a conversation's row covers. Archive, trash,
 * move and mark read these, so a Done leaves nothing of the conversation
 * behind. The ones given come first, each once. Not for an action on one
 * message of a conversation (a card's ⋯ in the reading pane).
 */
export function conversationIds(ids: number[]): Promise<number[]> {
  return invoke<number[]>("message_conversation_ids", { ids });
}

/** One message's Gmail labels: the ids of the label folders holding a copy of it. */
export interface MessageLabels {
  id: number;
  labels: number[];
}

/**
 * Gmail labels. Gmail shows each label as a folder holding a copy of every
 * message with it; a label added here counts at once, before the copy is
 * made on the server. Only for accounts whose server has X-GM-EXT-1 (`isGmail`).
 */
export function messageLabels(ids: number[]): Promise<MessageLabels[]> {
  return invoke<{ messages: MessageLabels[] }>("message_labels", { ids }).then((result) => result.messages);
}

/**
 * Add and remove Gmail labels on messages: each label added is a copy in its
 * folder, each removed is that copy deleted (the mail stays in All Mail).
 * `gone`: copies deleted, any of `ids` among them (it left that folder).
 * `undo`: set when a label changed; undoing puts the labels back as they were.
 */
export function setLabels(
  ids: number[],
  add: number[],
  remove: number[],
): Promise<{ messages: MessageLabels[]; gone: number[]; undo: UndoInfo | null }> {
  return invoke("message_set_labels", { ids, add, remove });
}

/** The account is on Gmail (labels, not only folders). */
export const isGmail = (account: AccountSummary) => account.imap_capabilities.includes("X-GM-EXT-1");

/**
 * The folders of a Gmail account that are labels: its own folders, not the
 * system ones (with a role) nor Gmail's under "[Gmail]".
 */
export function labelFolders(mailboxes: MailboxSummary[]): MailboxSummary[] {
  return mailboxes.filter(
    (mailbox) =>
      mailbox.role === null &&
      mailbox.selectable &&
      !mailbox.name.startsWith("[Gmail]/") &&
      !mailbox.name.startsWith("[Google Mail]/"),
  );
}

export function archiveMessages(ids: number[]): Promise<MoveResult> {
  return invoke<MoveResult>("message_archive", { ids });
}

export function trashMessages(ids: number[]): Promise<MoveResult> {
  return invoke<MoveResult>("message_trash", { ids });
}

/** Delete for good, from Trash or Junk only. This cannot be undone: confirm first. */
export function deleteForever(ids: number[]): Promise<{ deleted: number }> {
  return invoke("message_delete", { ids });
}

export function moveMessages(ids: number[], mailboxId: number): Promise<MoveResult> {
  return invoke<MoveResult>("message_move", { ids, mailboxId });
}

/** Copy messages to another folder of their account; the copies show once that folder syncs. */
export function copyMessages(ids: number[], mailboxId: number): Promise<{ copied: number }> {
  return invoke<{ copied: number }>("message_copy", { ids, mailboxId });
}

/** Reverse a recent action. Each undo id works once, for a few minutes. */
/**
 * `undone` counts what was put back; `skipped` what could not be (gone
 * from the server, or changed again since), when the daemon says.
 */
export function applyUndo(id: number): Promise<{ undone: number; skipped?: number }> {
  return invoke("undo_apply", { id });
}

export interface MarkResult {
  changed: number;
  undo: UndoInfo | null;
}

/** Pin or unpin (kept on this device); the result can be undone like a move. */
export function pinMessages(ids: number[], pinned: boolean): Promise<MarkResult> {
  return invoke<MarkResult>("message_pin", { ids, pinned });
}

/** Mute conversations (their new mail tells of nothing), or unmute them; undoable. */
export function muteMessages(ids: number[], muted: boolean): Promise<MarkResult> {
  return invoke<MarkResult>("message_mute", { ids, muted });
}

/** Make conversations a priority (their mail, later mail too, goes in Priority), or no longer; undoable. */
export function prioritizeMessages(ids: number[], priority: boolean): Promise<MarkResult> {
  return invoke<MarkResult>("message_priority", { ids, priority });
}

/** Set aside (out of the inbox) or bring back; undoable. */
export function setAside(ids: number[], aside: boolean): Promise<MarkResult> {
  return invoke<MarkResult>("message_set_aside", { ids, aside });
}

/**
 * "Remind me if no reply by" `at` (Unix ms, in the future), or no reminder
 * (`null`, also done with one that came due); undoable. If nobody else has
 * written in the conversation by then, the message comes back on top of the
 * inbox, from wherever it is filed (Sent, usually).
 */
export function remindMessages(ids: number[], at: number | null): Promise<MarkResult> {
  return invoke<MarkResult>("message_remind", { ids, at });
}

export type MessageView = "pinned" | "aside" | "snoozed" | "reminders" | "invitations" | "invitation_replies";

/** An account's pinned, set-aside, snoozed or reminder messages, or its invitations to answer, newest first; pass `next` back for more. */
export function listView(
  accountId: string,
  view: MessageView,
  before: MessageCursor | null,
  limit: number | null = null,
): Promise<MessageListResult> {
  return invoke<MessageListResult>("message_view", { accountId, view, before, limit });
}

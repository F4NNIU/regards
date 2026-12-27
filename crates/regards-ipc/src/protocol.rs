//! JSON-RPC 2.0 messages and the typed Regards methods.

use crate::token::UiToken;
pub use regards_core::agents::Access as AgentAccess;
pub use regards_core::assistant::{Kind as AssistantKind, LocalApp as LocalModelApp, Task as AssistantTask};
use regards_core::body::Attachment;
pub use regards_core::compose::{AutoCopy, CopyKind, SendCheck};
pub use regards_core::executor::Executor;
pub use regards_core::headers::Person;
use regards_core::mailbox::Role;
pub use regards_core::oauth::Provider;
pub use regards_core::rules::{
    Condition as RuleCondition, Field as RuleField, MatchMode as RuleMatchMode, Operator as RuleOperator,
};
use regards_core::secret::Secret;
pub use regards_core::smart::{Policy, Reason, Screening, Section};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Protocol versions this build speaks, oldest first.
pub const PROTOCOL_VERSIONS: &[u32] = &[1];

/// The JSON-RPC version marker.
pub const JSONRPC: &str = "2.0";

/// Method names.
pub mod methods {
    /// Handshake; must be the first request on a connection.
    pub const HELLO: &str = "hello";
    /// Daemon health and identity.
    pub const DAEMON_HEALTH: &str = "daemon.health";
    /// Ask the daemon to stop.
    pub const DAEMON_SHUTDOWN: &str = "daemon.shutdown";
    /// Remove everything Regards keeps on this computer (Support): every
    /// credential at once, then the daemon stops and its files go once
    /// nothing holds them ([`DaemonEraseParams`] → [`DaemonErased`]). `ui` only.
    pub const DAEMON_ERASE: &str = "daemon.erase";
    /// What waits for the daemon to be running ([`DaemonWaitingResult`]):
    /// sends from this computer, snoozes and reminders, for a word before
    /// quitting. `ui` only.
    pub const DAEMON_WAITING: &str = "daemon.waiting";
    /// List mail accounts. `ui` only, until agent access levels exist (ADR-0012).
    pub const ACCOUNT_LIST: &str = "account.list";
    /// Verify a password sign-in and add the account. `ui` only (ADR-0006).
    pub const ACCOUNT_ADD: &str = "account.add";
    /// Remove an account and its stored password. `ui` only (ADR-0006).
    pub const ACCOUNT_REMOVE: &str = "account.remove";
    /// Rename an account; the name it sends with follows if it was the same. `ui` only.
    pub const ACCOUNT_UPDATE: &str = "account.update";
    /// The order accounts are listed in, by the app and to agents alike.
    /// `ui` only.
    pub const ACCOUNT_REORDER: &str = "account.reorder";
    /// A password account's new sign-in (user name, password, servers),
    /// checked with its IMAP server before it is kept. `ui` only.
    pub const ACCOUNT_SET_LOGIN: &str = "account.set_login";
    /// A copy (Cc or Bcc to an address) every new draft of an account gets,
    /// or none. `ui` only.
    pub const ACCOUNT_SET_AUTO_COPY: &str = "account.set_auto_copy";
    /// An address's mail servers, found before the person types them
    /// (known providers, DNS, then the usual names, checked). `ui` only.
    pub const ACCOUNT_DISCOVER: &str = "account.discover";
    /// Whether one server answers, before any password is typed; for a
    /// sending server that does not, other settings that do. `ui` only.
    pub const ACCOUNT_CHECK_SERVER: &str = "account.check_server";
    /// The providers this build can sign in with (ADR-0018). `ui` only.
    pub const ACCOUNT_OAUTH_PROVIDERS: &str = "account.oauth_providers";
    /// Begin signing in with a provider: the daemon waits for the browser to
    /// come back and answers with the page to open in it. `ui` only.
    pub const ACCOUNT_OAUTH_START: &str = "account.oauth_start";
    /// Wait for the browser, then add the account, or renew the sign-in of
    /// the account already there. `ui` only.
    pub const ACCOUNT_OAUTH_FINISH: &str = "account.oauth_finish";
    /// Give up a sign-in that was started. `ui` only.
    pub const ACCOUNT_OAUTH_CANCEL: &str = "account.oauth_cancel";
    /// Sync an account now and wait for the result. `ui` only for now.
    pub const ACCOUNT_SYNC: &str = "account.sync";
    /// Drop an account's mail on this device and fetch it again (Support ›
    /// Troubleshooting): [`AccountRef`] → [`AccountResyncResult`]. The
    /// account, its settings, drafts, outbox, pins, snoozes and reminders
    /// stay. `ui` only.
    pub const ACCOUNT_RESYNC: &str = "account.resync";
    /// The mailboxes of an account and its sync state. `ui` only for now.
    pub const MAILBOX_LIST: &str = "mailbox.list";
    /// A new folder on the server, at the top or inside another. `ui` only.
    pub const MAILBOX_CREATE: &str = "mailbox.create";
    /// Rename a folder (its folders inside follow); not Inbox, Sent, Drafts,
    /// Trash, Junk or Archive. Its mail stays. `ui` only.
    pub const MAILBOX_RENAME: &str = "mailbox.rename";
    /// Delete a folder, its folders inside and all their mail, on the server.
    /// Not a role folder. It cannot be undone: the app confirms. `ui` only.
    pub const MAILBOX_DELETE: &str = "mailbox.delete";
    /// Delete everything in Trash or Junk for good. It cannot be undone: the
    /// app confirms. `ui` only.
    pub const MAILBOX_EMPTY: &str = "mailbox.empty";
    /// The folders an account files mail into (Sent, Drafts, Trash, Archive,
    /// Junk), which folder each one is, and why the server would not make a
    /// missing one ([`AccountRef`] → [`MailboxRolesResult`]). `ui` only.
    pub const MAILBOX_ROLES: &str = "mailbox.roles";
    /// Choose the folder for one of them, or leave it to the server's marks
    /// and names again ([`MailboxSetRoleParams`] → [`MailboxRolesResult`]).
    /// `ui` only.
    pub const MAILBOX_SET_ROLE: &str = "mailbox.set_role";
    /// Ask the server now to make the missing folder for one of them, for
    /// example after it refused ([`MailboxRoleParams`] → [`MailboxRolesResult`]).
    /// `ui` only.
    pub const MAILBOX_MAKE_ROLE: &str = "mailbox.make_role";
    /// A page of a mailbox's messages, newest first. `ui` only for now.
    pub const MESSAGE_LIST: &str = "message.list";
    /// One message with its body, downloading it if needed. `ui` only for now.
    pub const MESSAGE_GET: &str = "message.get";
    /// The stored message a `regards://message-id/…` link names, by its
    /// Message-ID ([`MessageLocateParams`] → [`MessageLocateResult`]). `ui` only.
    pub const MESSAGE_LOCATE: &str = "message.locate";
    /// The invitation a message carries (iMIP), if it carries one
    /// ([`MessageRef`] → [`InvitationView`] or null). `ui` only.
    pub const INVITATION_GET: &str = "invitation.get";
    /// Answer an invitation: a reply to its organizer, through the outbox
    /// ([`InvitationRespondParams`] → [`InvitationView`]). `ui` only.
    pub const INVITATION_RESPOND: &str = "invitation.respond";
    /// The sanitised HTML version of a message (ADR-0006 §4). `ui` only for now.
    pub const MESSAGE_HTML: &str = "message.html";
    /// A message as it came, headers and all ("See the original message"):
    /// [`MessageSource`]. Agents: with Read access to its account.
    pub const MESSAGE_SOURCE: &str = "message.source";
    /// What the app can show of an attachment by itself (an image or text):
    /// [`AttachmentRef`] → [`AttachmentPreview`]. Agents: with Read access
    /// to its account.
    pub const ATTACHMENT_PREVIEW: &str = "attachment.preview";
    /// Save an attachment where the person chose, in the system's save
    /// dialog: [`AttachmentSaveParams`] → [`AttachmentFiles`]. `ui` only.
    pub const ATTACHMENT_SAVE: &str = "attachment.save";
    /// Save all of a message's attachments in a folder, never replacing a
    /// file: [`AttachmentSaveAllParams`] → [`AttachmentFiles`]. `ui` only.
    pub const ATTACHMENT_SAVE_ALL: &str = "attachment.save_all";
    /// Copy an attachment to a private folder for the app to open it with
    /// its program: [`AttachmentRef`] → [`AttachmentFiles`]. Refused for
    /// one that can only be saved. `ui` only.
    pub const ATTACHMENT_OPEN: &str = "attachment.open";
    /// Every unread message of a folder read, or of one Smart Inbox section
    /// of it, with one undo: [`MarkAllReadParams`] → [`SetFlagsResult`].
    /// Only what is on this device yet; `ui` only.
    pub const MESSAGE_MARK_ALL_READ: &str = "message.mark_all_read";
    /// The conversation a message belongs to, across folders. `ui` only for now.
    pub const THREAD_GET: &str = "thread.get";
    /// Each message with the others of its conversation in the same folder:
    /// what an action on a conversation's row (archive, trash, move, mark
    /// read) covers. `ui` only, as `thread.get`.
    pub const MESSAGE_CONVERSATION_IDS: &str = "message.conversation_ids";
    /// Each message's Gmail labels: the label folders holding a copy of it,
    /// and labels added here not synced back yet. Agents need `read`.
    pub const MESSAGE_LABELS: &str = "message.labels";
    /// Add and remove Gmail labels: a label added is a copy in its folder, one
    /// removed is that copy deleted. Applied at once, sent by the operation
    /// queue, and undoable. Agents need `triage`, and only on a Gmail account:
    /// elsewhere the copy in a folder may be the only one.
    pub const MESSAGE_SET_LABELS: &str = "message.set_labels";
    /// Mark messages read or unread, flagged or not. Applied at once, sent to the
    /// server by the operation queue (ADR-0010). `ui` only for now.
    pub const MESSAGE_SET_FLAGS: &str = "message.set_flags";
    /// Move messages to another folder of their account; undoable. `ui` only for now.
    pub const MESSAGE_MOVE: &str = "message.move";
    /// Copy messages to another folder of their account ([`MoveParams`] →
    /// [`CopyResult`]), queued as IMAP COPY: the copies show once that folder
    /// syncs. `ui` only.
    pub const MESSAGE_COPY: &str = "message.copy";
    /// Move messages to their account's Archive folder; undoable. `ui` only for now.
    pub const MESSAGE_ARCHIVE: &str = "message.archive";
    /// Move messages to their account's Trash folder; undoable. `ui` only for now.
    pub const MESSAGE_TRASH: &str = "message.trash";
    /// Delete messages for good, from Trash or Junk only. It cannot be undone,
    /// so clients confirm first. `ui` only for now.
    pub const MESSAGE_DELETE: &str = "message.delete";
    /// Reverse a recent action, by the undo id it returned. `ui` only for now.
    pub const UNDO_APPLY: &str = "undo.apply";
    /// Pin or unpin messages (kept on this device); undoable. `ui` only for now.
    pub const MESSAGE_PIN: &str = "message.pin";
    /// Mute conversations, or unmute them: new mail in a muted one tells of
    /// nothing (kept on this device); undoable ([`MuteParams`] → [`MarkResult`]).
    pub const MESSAGE_MUTE: &str = "message.mute";
    /// Make conversations a priority, or no longer: their mail, and what
    /// comes in them later, goes in Priority whoever sends it (kept on this
    /// device); undoable ([`PriorityParams`] → [`MarkResult`]).
    pub const MESSAGE_PRIORITY: &str = "message.priority";
    /// Set messages aside (out of the inbox) or bring them back; undoable.
    pub const MESSAGE_SET_ASIDE: &str = "message.set_aside";
    /// Leave the mailing list a message came from (RFC 2369 `List-Unsubscribe`):
    /// a one-click request where the sender takes one (RFC 8058); else an
    /// email to the address its link names, queued with an undo, from the
    /// address the message was sent to; else its web page, for the app to
    /// open. `ui` only: it acts outside the app.
    pub const MESSAGE_UNSUBSCRIBE: &str = "message.unsubscribe";
    /// Snooze messages until a time, or "someday"; or end a snooze. Undoable.
    pub const MESSAGE_SNOOZE: &str = "message.snooze";
    /// The Smart Inbox (plan §5.4): an account's inbox by section, with counts.
    pub const SMART_OVERVIEW: &str = "smart.overview";
    /// Why a message is in its section ("why is this here?"), and what is
    /// known about its sender.
    pub const MESSAGE_EXPLAIN: &str = "message.explain";
    /// The person's choice for a sender: a section (or the rules), and whether
    /// they are a priority. Their mail follows.
    pub const SENDER_SET: &str = "sender.set";
    /// Block a sender or `@domain` (their inbox mail goes to Junk, and what
    /// arrives later; undoable), or unblock.
    pub const SENDER_BLOCK: &str = "sender.block";
    /// Make a sender or `@domain` quiet (their new mail tells of nothing), or
    /// not ([`SenderQuietParams`]). `ui` only.
    pub const SENDER_QUIET: &str = "sender.quiet";
    /// Let a sender's or `@domain`'s remote images load from then on, or
    /// block them again (ADR-0015 §4). `ui` only: a reading-privacy choice.
    pub const SENDER_SET_IMAGES: &str = "sender.set_images";
    /// The senders an account loads remote images from. `ui` only.
    pub const SENDER_IMAGES: &str = "sender.images";
    /// The senders and `@domain`s an account blocked, to unblock from a
    /// list (unblocking is [`SENDER_BLOCK`] with `blocked: false`). `ui` only.
    pub const SENDER_BLOCKED: &str = "sender.blocked";
    /// How new senders' mail is shown: off, section or hold.
    pub const SMART_SCREENING: &str = "smart.screening";
    pub const SMART_SET_SCREENING: &str = "smart.set_screening";
    /// "Remind me if no reply by" a time, or no reminder (also: done with one
    /// that came due). Undoable.
    pub const MESSAGE_REMIND: &str = "message.remind";
    /// An account's pinned, set-aside, snoozed or reminder messages, newest first.
    pub const MESSAGE_VIEW: &str = "message.view";
    /// Start a new message (Phase 2). Drafts and the outbox are `ui` only for now.
    pub const DRAFT_CREATE: &str = "draft.create";
    /// Start a reply (or reply all) to a stored message, quoted and addressed.
    pub const DRAFT_REPLY: &str = "draft.reply";
    /// Start forwarding a stored message.
    pub const DRAFT_FORWARD: &str = "draft.forward";
    /// Start a new message saying what a stored one said ("Send again"): its
    /// people, subject, text and files, from the address it went from.
    pub const DRAFT_AGAIN: &str = "draft.again";
    pub const DRAFT_GET: &str = "draft.get";
    /// What to ask about before a draft goes: no recipients, no subject, an
    /// attachment it speaks of but lacks, something left to fill in.
    pub const DRAFT_CHECK: &str = "draft.check";
    /// Drafts not being sent, most recently changed first; of one account, or all.
    pub const DRAFT_LIST: &str = "draft.list";
    /// Save what the draft says (autosave). Refused while it is being sent.
    pub const DRAFT_UPDATE: &str = "draft.update";
    /// Change only the fields given (ADR-0023 §6): its words as Markdown, the
    /// signature and the quote below them kept as they are.
    pub const DRAFT_REVISE: &str = "draft.revise";
    pub const DRAFT_DELETE: &str = "draft.delete";
    /// Attach a file the user chose, by path; the daemon reads and keeps it. `ui`
    /// only: an agent must never make the daemon read and send local files.
    pub const DRAFT_ATTACH_FILE: &str = "draft.attach_file";
    /// Take a file off a draft. An agent may take off only a file an agent
    /// added (ADR-0023 §8).
    pub const DRAFT_DETACH: &str = "draft.detach";
    /// Add a file to a draft by its bytes ([`DraftAddFileParams`] →
    /// [`DraftAddFileResult`]), in parts of at most [`MAX_FILE_PART`]: the
    /// last part attaches it (ADR-0023 §8). The daemon opens no path: the
    /// caller read the file. A file an agent adds holds the send (§9).
    ///
    /// [`MAX_FILE_PART`]: super::MAX_FILE_PART
    pub const DRAFT_ADD_FILE: &str = "draft.add_file";
    /// Copy a stored message's file onto a draft, as a forward does
    /// ([`DraftCopyFileParams`] → [`DraftView`]). The message and the draft
    /// are of the same account.
    pub const DRAFT_COPY_FILE: &str = "draft.copy_file";
    /// A draft's formatted version as the message it would send shows it
    /// ([`DraftHtmlParams`] → [`MessageHtml`]): built as sending builds it,
    /// then rendered as [`MESSAGE_HTML`] renders received mail. For the card
    /// on which the person approves an agent's send (ADR-0023 §11). `ui` only.
    ///
    /// [`DraftHtmlParams`]: super::DraftHtmlParams
    /// [`MessageHtml`]: super::MessageHtml
    pub const DRAFT_HTML: &str = "draft.html";
    /// An account's identities: the names and addresses it sends as, each with
    /// its signature, the default first. `ui` only.
    pub const IDENTITY_LIST: &str = "identity.list";
    /// Add an identity (without `id`) or change one.
    pub const IDENTITY_SAVE: &str = "identity.save";
    /// Remove an identity; not the default.
    pub const IDENTITY_REMOVE: &str = "identity.remove";
    /// Make an identity its account's default (new messages go out from it).
    pub const IDENTITY_MAKE_DEFAULT: &str = "identity.make_default";
    /// Set an identity's default signature, or none (ADR-0021). `ui` only.
    pub const IDENTITY_SET_SIGNATURE: &str = "identity.set_signature";
    /// The account's declared routes: mail written to another account's
    /// identity arrives in this account's mailbox, and is answered and
    /// forwarded from that identity without asking. `ui` only.
    pub const ROUTE_LIST: &str = "route.list";
    /// Declare that mail written to another account's identity goes out
    /// from it. `ui` only.
    pub const ROUTE_ADD: &str = "route.add";
    /// Take a declaration back. `ui` only.
    pub const ROUTE_REMOVE: &str = "route.remove";
    /// Signatures (ADR-0021): a list for every account, each identity using
    /// one as its default. Agents: Read, and they see only the signatures
    /// the addresses of accounts open to them use, with those addresses.
    pub const SIGNATURE_LIST: &str = "signature.list";
    /// Add a signature (without `id`) or change one. `ui` only.
    pub const SIGNATURE_SAVE: &str = "signature.save";
    /// Delete a signature; the identities that used it have none from then
    /// on. `ui` only.
    pub const SIGNATURE_REMOVE: &str = "signature.remove";
    /// An agent suggests a signature, a change to one or its deletion, or
    /// which signature addresses start with; it always waits for the person
    /// (a `signature` hold), who may edit it. Agents: Triage.
    pub const SIGNATURE_SUGGEST: &str = "signature.suggest";
    /// Set an identity's voice and whether agents get it (ADR-0020). `ui` only:
    /// agents can only suggest one.
    pub const IDENTITY_SET_VOICE: &str = "identity.set_voice";
    /// An agent suggests a voice for one of the person's addresses; it
    /// always waits for the person (a `voice` hold). Agents: Triage.
    pub const VOICE_SUGGEST: &str = "voice.suggest";
    /// The notes about one person in one account (ADR-0020). Agents: Read.
    pub const NOTE_LIST: &str = "note.list";
    /// Keep a note about someone. Agents: Triage; a note with a link, an
    /// address or bank details waits for the person (a `note` hold).
    pub const NOTE_ADD: &str = "note.add";
    /// Change a note's text: it is the person's from then on. `ui` only.
    pub const NOTE_UPDATE: &str = "note.update";
    /// Remove a note. Agents: Triage, and only notes an agent wrote.
    pub const NOTE_REMOVE: &str = "note.remove";
    /// Whether notes are on, and how many there are: [`NoteSettings`](super::NoteSettings). `ui` only.
    pub const NOTE_SETTINGS: &str = "note.settings";
    /// Switch notes on or off; off keeps them, but nobody is shown or given them. `ui` only.
    pub const NOTE_SET_ENABLED: &str = "note.set_enabled";
    /// Remove every note, in every account. `ui` only.
    pub const NOTE_FORGET_ALL: &str = "note.forget_all";
    /// What helps write to someone: the person's voice, and what the account
    /// knows of the other person ([`MemoryResult`](super::MemoryResult)). Agents: Read.
    pub const MEMORY_GET: &str = "memory.get";
    /// What the server has not been told yet of the changes made here, and
    /// what it refused lately ([`ServerStatusResult`](super::ServerStatusResult)):
    /// a change is made on this device at once, then sent. Agents: Read.
    pub const SERVER_STATUS: &str = "server.status";
    /// Drafts in the server's Drafts folders written elsewhere (another
    /// device, webmail), to pick up. `ui` only.
    pub const DRAFT_ELSEWHERE: &str = "draft.elsewhere";
    /// Pick up a draft written elsewhere: it becomes a draft here, kept in step.
    pub const DRAFT_ADOPT: &str = "draft.adopt";
    /// Templates: text to start a message with, kept on this device. `ui` only.
    /// Saved searches (Smart Folders), in the sidebar's order. `ui` only.
    pub const SAVED_SEARCH_LIST: &str = "saved_search.list";
    /// Keep a search by name (no `id`), or change one. `ui` only.
    pub const SAVED_SEARCH_SAVE: &str = "saved_search.save";
    /// Put saved searches in this order. `ui` only.
    pub const SAVED_SEARCH_REORDER: &str = "saved_search.reorder";
    /// Forget a saved search; its mail stays. `ui` only.
    pub const SAVED_SEARCH_REMOVE: &str = "saved_search.remove";
    /// Folder rules, in priority order. `ui` only.
    pub const RULE_LIST: &str = "rule.list";
    /// Add a folder rule (no `id`), or change one. `ui` only.
    pub const RULE_SAVE: &str = "rule.save";
    /// Put an account's folder rules in this order. `ui` only.
    pub const RULE_REORDER: &str = "rule.reorder";
    /// Remove a folder rule; mail already moved stays where it is. `ui` only.
    pub const RULE_REMOVE: &str = "rule.remove";
    /// Run an account's enabled rules (or one rule) on mail currently in its inbox. `ui` only.
    pub const RULE_RUN: &str = "rule.run";
    pub const TEMPLATE_LIST: &str = "template.list";
    /// Add a template (without `id`) or change one.
    pub const TEMPLATE_SAVE: &str = "template.save";
    pub const TEMPLATE_REMOVE: &str = "template.remove";
    /// Put a template's files (and the images in its text) on a draft, but
    /// those it has ([`DraftUseTemplateParams`] → [`DraftView`]). Its text
    /// and recipients the app puts in itself. `ui` only.
    pub const DRAFT_USE_TEMPLATE: &str = "draft.use_template";
    /// Put an image in a draft's text (pasted, say): stored with a
    /// Content-ID, which the HTML refers to as `cid:`. `ui` only.
    pub const DRAFT_ATTACH_IMAGE: &str = "draft.attach_image";
    /// The images in a draft's text, to show while writing. `ui` only.
    pub const DRAFT_IMAGES: &str = "draft.images";
    /// Send a draft from another identity, of its account or of another one,
    /// where the draft moves (agents: Triage on both). The signature in a
    /// plain-text draft is swapped for the new one's.
    pub const DRAFT_SET_FROM: &str = "draft.set_from";
    /// Freeze the draft into the outbox; it goes once the undo window is over,
    /// or at the time asked for (send later).
    pub const DRAFT_SEND: &str = "draft.send";
    /// What is waiting to be sent, scheduled, held, failed or may not have gone.
    pub const OUTBOX_LIST: &str = "outbox.list";
    /// Take back a message not yet sent (undo send, a scheduled or held one, or
    /// edit after a failure).
    pub const OUTBOX_UNDO: &str = "outbox.undo";
    /// Send a scheduled or held message at another time, or now.
    pub const OUTBOX_RESCHEDULE: &str = "outbox.reschedule";
    /// Send a failed or uncertain message again: the user decided.
    pub const OUTBOX_SEND_AGAIN: &str = "outbox.send_again";
    /// Forget a failed or uncertain message (for example: it did go out), or
    /// let a sent one go without its copy in Sent (`copy_failed`). A failed
    /// one can be undone for a while (`undo` in the answer): it comes back as
    /// a draft.
    pub const OUTBOX_DISMISS: &str = "outbox.dismiss";
    /// Try once more to put a `copy_failed` message's copy in the Sent
    /// folder. It is not sent again; refused again, it comes back at once.
    pub const OUTBOX_COPY_AGAIN: &str = "outbox.copy_again";
    /// What to tell the person that has not been shown yet: a snooze ended, a
    /// reminder came due, a send held or failed (ADR-0011). `ui` only.
    pub const NOTICE_LIST: &str = "notice.list";
    /// The notices up to an id have been shown (or seen in the app).
    pub const NOTICE_SHOWN: &str = "notice.shown";
    /// Whom to write to, as one types a recipient: the people an account
    /// writes with, best first. Agents: of accounts open to them (Read).
    pub const PEOPLE_SUGGEST: &str = "people.suggest";
    /// Stop suggesting someone (a mistyped address, say) until there is new
    /// mail with them ([`PeopleForgetResult`](super::PeopleForgetResult)). `ui` only.
    pub const PEOPLE_FORGET: &str = "people.forget";
    /// Look for an account's contacts server (ADR-0022) with a login, saving
    /// nothing: [`ContactsDiscoverResult`](super::ContactsDiscoverResult).
    /// Takes [`ContactsLoginParams`](super::ContactsLoginParams). `ui` only,
    /// like the five below.
    pub const CONTACTS_DISCOVER: &str = "contacts.discover";
    /// Connect an account's contacts server, read-only
    /// ([`ContactsConnectParams`](super::ContactsConnectParams)): the login
    /// is kept and the books chosen are synced. Returns its
    /// [`ContactsSource`](super::ContactsSource).
    pub const CONTACTS_CONNECT: &str = "contacts.connect";
    /// Use these books of the server, and not the others
    /// ([`ContactsBooksParams`](super::ContactsBooksParams)): its [`ContactsSource`](super::ContactsSource).
    pub const CONTACTS_SET_BOOKS: &str = "contacts.set_books";
    /// Ask the server for its address books again ([`AccountRef`](super::AccountRef)):
    /// new ones are listed, not used; those gone leave. Its [`ContactsSource`](super::ContactsSource).
    pub const CONTACTS_REFRESH_BOOKS: &str = "contacts.refresh_books";
    /// Forget an account's contacts server, its contacts and its password
    /// ([`AccountRef`](super::AccountRef)). `{ "removed": bool }`.
    pub const CONTACTS_DISCONNECT: &str = "contacts.disconnect";
    /// Sync the contacts now ([`ContactsSyncParams`](super::ContactsSyncParams)).
    pub const CONTACTS_SYNC: &str = "contacts.sync";
    /// Every account's contacts server, and the books imported from files:
    /// [`ContactsStatusResult`](super::ContactsStatusResult).
    pub const CONTACTS_STATUS: &str = "contacts.status";
    /// Import a `.vcf` file as one of an account's address books
    /// ([`ContactsImportParams`](super::ContactsImportParams)): the daemon
    /// reads the file, and replaces a file of the same name imported before.
    /// [`ContactsImportResult`](super::ContactsImportResult). `ui` only, like
    /// the one below.
    pub const CONTACTS_IMPORT: &str = "contacts.import";
    /// Remove a book imported from a file, with its contacts
    /// ([`ContactsBookRef`](super::ContactsBookRef)). `{ "removed": bool }`.
    pub const CONTACTS_REMOVE_IMPORT: &str = "contacts.remove_import";
    /// The contacts with an address ([`ContactsLookupParams`](super::ContactsLookupParams)):
    /// [`ContactsResult`](super::ContactsResult). Agents: from the books of
    /// accounts open to them (Read).
    pub const CONTACTS_LOOKUP: &str = "contacts.lookup";
    /// Contacts by name, organization or address
    /// ([`ContactsSearchParams`](super::ContactsSearchParams)): [`ContactsResult`](super::ContactsResult).
    /// Agents: as [`CONTACTS_LOOKUP`].
    pub const CONTACTS_SEARCH: &str = "contacts.search";
    /// The photos of addresses, for avatars ([`ContactsPhotosParams`](super::ContactsPhotosParams)):
    /// [`ContactsPhotosResult`](super::ContactsPhotosResult). `ui` only.
    pub const CONTACTS_PHOTOS: &str = "contacts.photos";
    /// How messages are shown: [`ReadingSettings`]. `ui` only.
    pub const READING_SETTINGS: &str = "reading.settings";
    /// Change [`ReadingSettings`]. `ui` only.
    pub const READING_SET_SETTINGS: &str = "reading.set_settings";
    /// Whether connections to mail servers are logged (Settings › Support):
    /// [`ConnectionLogSettings`]. `ui` only, like the one below.
    pub const CONNECTION_LOG_GET: &str = "support.connection_log";
    /// Log connections, or stop; at once. The log holds commands and replies,
    /// never mail, passwords, tokens or addresses.
    pub const CONNECTION_LOG_SET: &str = "support.set_connection_log";
    /// Whether recent inbox mail is downloaded ahead (off by default). `ui` only.
    pub const PREFETCH_GET: &str = "prefetch.get";
    /// Download recent inbox mail ahead, or not; on starts at once. `ui` only.
    pub const PREFETCH_SET: &str = "prefetch.set";
    /// The assistant (ADR-0015 §5): which AI model, if any, with the person's
    /// own key: [`AssistantSettings`]. `ui` only, like the three below.
    pub const ASSISTANT_SETTINGS: &str = "assistant.settings";
    /// Choose the assistant's provider, model and key, or turn it off.
    pub const ASSISTANT_SET_SETTINGS: &str = "assistant.set_settings";
    /// What a task would send, and where, before it is sent.
    pub const ASSISTANT_PREVIEW: &str = "assistant.preview";
    /// Do a task: a conversation's summary, or a reply drafted (never sent).
    pub const ASSISTANT_RUN: &str = "assistant.run";
    /// The model servers answering on this computer (Ollama, LM Studio,
    /// llama.cpp, at their usual ports) and the models each lists:
    /// [`AssistantLocalServers`]. Only this computer is asked. `ui` only,
    /// like the one below.
    pub const ASSISTANT_LOCAL_SERVERS: &str = "assistant.local_servers";
    /// Ask the chosen model for one word, with no mail, to show the server,
    /// the model and the key work: [`AssistantCheck`].
    pub const ASSISTANT_CHECK: &str = "assistant.check";
    /// New mail not told of yet (plan §5.12): what came into an inbox since
    /// sync last looked, still unread, oldest first. `ui` only.
    pub const MAIL_ARRIVED: &str = "mail.arrived";
    /// New mail up to an id was looked at (told of, or let through by nothing). `ui` only.
    pub const MAIL_ARRIVED_SHOWN: &str = "mail.arrived_shown";
    /// What agents may do with an account: off, read, triage or send
    /// (ADR-0012). `ui` only: agents cannot change their own access.
    pub const ACCOUNT_SET_AGENT_ACCESS: &str = "account.set_agent_access";
    /// Whether an agent's sends wait for approval (the default) or go after
    /// an undo window the person can call them back in (ADR-0012 §3). `ui` only.
    pub const ACCOUNT_SET_AGENT_SEND: &str = "account.set_agent_send";
    /// What agents did, newest first: every request, allowed or refused
    /// (ADR-0012 §4). Kept 90 days. `ui` only.
    pub const AGENT_ACTIVITY: &str = "agent.activity";
    /// Every agent at once (Settings › Agents): [`AgentsSettings`]. `ui` only,
    /// like the two below.
    pub const AGENTS_SETTINGS: &str = "agents.settings";
    /// Turn every agent off, or on again ([`AgentsEnabledParams`]). Off, the
    /// CLI and MCP get nothing but `hello`; each account's own level stays
    /// as it is. Turning off also ends the agents' connections.
    pub const AGENTS_SET_ENABLED: &str = "agents.set_enabled";
    /// End every agent's connection now: [`AgentsDisconnected`].
    pub const AGENTS_DISCONNECT: &str = "agents.disconnect";
    /// What agents asked that waits for the person, newest first. `ui` only.
    pub const HOLD_LIST: &str = "hold.list";
    /// One hold. Agents: holds of the accounts open to them, to follow theirs.
    pub const HOLD_GET: &str = "hold.get";
    /// Approve a hold: it runs as the agent asked. `ui` only.
    pub const HOLD_APPROVE: &str = "hold.approve";
    /// Reject a hold. `ui` only.
    pub const HOLD_REJECT: &str = "hold.reject";
    /// An agent asks for access to accounts ([`AccessAskParams`]): the person
    /// is told, and answers in the app. Agents only, even with no account open.
    /// The answer ([`AccessAskResult`]) is the same whether or not the account
    /// it named exists.
    pub const ACCESS_ASK: &str = "access.ask";
    /// The requests for access still waiting, oldest first:
    /// [`AccessRequestListResult`]. `ui` only, like the two below.
    pub const ACCESS_REQUESTS: &str = "access.requests";
    /// Open accounts to agents as a request asked ([`AccessGrantParams`]):
    /// each at least at the level given, never lowered.
    pub const ACCESS_GRANT: &str = "access.grant";
    /// Decline a request for access ([`AccessRequestRef`]).
    pub const ACCESS_DECLINE: &str = "access.decline";
    /// Search the mail: Gmail-style words and filters (plan §5.10), newest
    /// first. Agents: the accounts open to them (read).
    pub const SEARCH: &str = "search.query";
    /// [`SEARCH`] on the servers too: for words in messages not opened here
    /// (their text is not indexed on this device). Slower: it asks each
    /// server. Takes [`SearchParams`](super::SearchParams). Agents: as [`SEARCH`].
    pub const SEARCH_SERVER: &str = "search.server";
    /// Dedicate this connection to change notifications (ADR-0007). `ui` only for now.
    pub const CHANGES_SUBSCRIBE: &str = "changes.subscribe";
}

/// Notification methods the daemon sends.
pub mod notifications {
    /// Something clients may be showing has changed; refetch it. Params: [`ChangesNotification`](super::ChangesNotification).
    pub const CHANGES: &str = "changes";
}

/// Error codes. Negative values in -32768..=-32000 are reserved by JSON-RPC;
/// Regards-specific codes use -32000..=-32099.
pub mod codes {
    pub const PARSE_ERROR: i32 = -32700;
    pub const INVALID_REQUEST: i32 = -32600;
    pub const METHOD_NOT_FOUND: i32 = -32601;
    pub const INVALID_PARAMS: i32 = -32602;
    pub const INTERNAL_ERROR: i32 = -32603;
    /// A request arrived before a successful `hello`.
    pub const HANDSHAKE_REQUIRED: i32 = -32001;
    /// No protocol version in common.
    pub const UNSUPPORTED_PROTOCOL: i32 = -32002;
    /// The connection's principal may not call this method.
    pub const FORBIDDEN: i32 = -32003;
    /// The referenced object does not exist.
    pub const NOT_FOUND: i32 = -32004;
    /// The request conflicts with existing data, for example a duplicate account.
    pub const CONFLICT: i32 = -32005;
    /// Connecting or signing in to the mail server failed. `data.reason` is an
    /// [`AccountCheckFailure`](super::AccountCheckFailure).
    pub const ACCOUNT_CHECK_FAILED: i32 = -32010;
    /// The operating system's credential store could not be used.
    pub const CREDENTIAL_STORE: i32 = -32011;
    /// A sync with the mail server failed; the message says why.
    pub const SYNC_FAILED: i32 = -32012;
    /// The message is too large to download for now.
    pub const TOO_LARGE: i32 = -32013;
    /// The request waits for the person's approval (ADR-0012 §3): `data`
    /// has `hold_id`, `expires_at` and `description`. Follow it with `hold.get`.
    pub const HELD: i32 = -32014;
    /// An agent asked too much too fast (ADR-0012 §5): `data.retry_after_ms`
    /// says when to try again. Or too many of its requests wait for the person.
    pub const RATE_LIMITED: i32 = -32015;
    /// A sign-in with a provider did not complete. `data.reason` is an
    /// [`OauthFailure`](super::OauthFailure).
    pub const OAUTH_FAILED: i32 = -32016;
    /// The assistant's provider could not be reached, refused the key, was
    /// busy or declined: the message says which.
    pub const ASSISTANT_FAILED: i32 = -32017;
    /// The contacts server could not be found or used. `data.reason` is a
    /// [`ContactsFailure`](super::ContactsFailure).
    pub const CONTACTS_FAILED: i32 = -32018;
}

/// A client request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub jsonrpc: String,
    pub id: u64,
    pub method: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub params: Value,
}

impl Request {
    pub fn new(id: u64, method: impl Into<String>, params: Value) -> Self {
        Self {
            jsonrpc: JSONRPC.to_owned(),
            id,
            method: method.into(),
            params,
        }
    }
}

/// A reply to a request. `id` is `None` only when the request could not be parsed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    pub jsonrpc: String,
    pub id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

impl Response {
    pub fn success(id: u64, result: Value) -> Self {
        Self {
            jsonrpc: JSONRPC.to_owned(),
            id: Some(id),
            result: Some(result),
            error: None,
        }
    }

    pub fn failure(id: Option<u64>, error: RpcError) -> Self {
        Self {
            jsonrpc: JSONRPC.to_owned(),
            id,
            result: None,
            error: Some(error),
        }
    }
}

/// A server-to-client message without a reply (used by the change feed).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Notification {
    pub jsonrpc: String,
    pub method: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub params: Value,
}

/// Anything the daemon sends to a client.
///
/// `Notification` is listed first: serde tries untagged variants in order, and
/// a notification would otherwise also match `Response` (whose `id` is optional).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ServerMessage {
    Notification(Notification),
    Response(Response),
}

/// A JSON-RPC error object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{message} (code {code})")]
pub struct RpcError {
    pub code: i32,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcError {
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }
}

/// What kind of program opened the connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientKind {
    Desktop,
    Cli,
    Mcp,
}

/// Who the daemon treats the connection as (ADR-0006). CLI and MCP
/// connections are always `Agent`, subject to per-account access levels.
/// `Ui` is reserved for the desktop bridge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Principal {
    Ui,
    Agent,
}

/// Parameters of [`methods::HELLO`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloParams {
    pub protocol_versions: Vec<u32>,
    pub build_id: String,
    pub client_kind: ClientKind,
    /// The desktop bridge's per-launch secret. A matching token gives the
    /// `ui` principal; a wrong one is rejected with [`codes::FORBIDDEN`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui_token: Option<UiToken>,
    /// For an agent: the app it runs in, as that app names itself to the MCP
    /// server (`clientInfo.name`), so the person sees which agents are connected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
}

/// Result of [`methods::HELLO`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloResult {
    pub protocol_version: u32,
    pub daemon_version: String,
    pub daemon_build_id: String,
    pub principal: Principal,
}

/// Result of [`methods::DAEMON_HEALTH`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthResult {
    pub status: String,
    pub version: String,
    pub build_id: String,
    pub pid: u32,
    pub uptime_secs: u64,
    /// Revision of the latest committed change to the mail database (ADR-0007).
    pub revision: i64,
}

/// Result of [`methods::DAEMON_WAITING`]: after quitting, these wait until
/// Regards runs again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonWaitingResult {
    /// Messages to go from this computer: scheduled, in their undo time or
    /// waiting out a retry.
    pub sends: u32,
    /// Snoozed messages with a time to come back.
    pub snoozed: u32,
    /// Reminders not yet come.
    pub reminders: u32,
}

/// How a connection is encrypted. There is no plaintext option.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionSecurity {
    /// TLS from the first byte (IMAP 993, SMTP 465).
    Tls,
    /// STARTTLS before authentication (SMTP 587).
    Starttls,
}

/// A mail server endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerSettings {
    pub host: String,
    pub port: u16,
    pub security: ConnectionSecurity,
}

/// Parameters of [`methods::ACCOUNT_ADD`]. `Debug` redacts the password.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountAddParams {
    pub display_name: String,
    pub email: String,
    /// When absent, the address is tried, then the part before its `@`
    /// (some hosts want only that).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    pub password: Secret,
    pub imap: ServerSettings,
    pub smtp: ServerSettings,
    /// Add the account without signing in to the SMTP server first, for
    /// example on a network that blocks the mail ports: the first send
    /// says what is wrong instead.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub skip_send_check: bool,
}

/// Parameters of [`methods::ACCOUNT_SET_AUTO_COPY`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoCopyParams {
    pub account_id: String,
    /// `None`: no copy.
    #[serde(default)]
    pub auto_copy: Option<AutoCopy>,
}

/// Parameters of [`methods::ACCOUNT_UPDATE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountUpdateParams {
    pub id: String,
    /// Empty: the address.
    pub display_name: String,
}

/// Parameters of [`methods::ACCOUNT_REORDER`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountOrderParams {
    /// Account ids, first to last; any left out keep their order after these.
    pub ids: Vec<String>,
}

/// Parameters of [`methods::ACCOUNT_SET_LOGIN`]. `Debug` redacts the password.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountLoginParams {
    pub id: String,
    /// `None` or empty: the address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// `None`: the password it has, for servers it already uses; any other
    /// needs it given again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<Secret>,
    pub imap: ServerSettings,
    pub smtp: ServerSettings,
}

/// An account as clients see it: no secrets, no credential-store keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSummary {
    pub id: String,
    pub display_name: String,
    pub email: String,
    pub username: String,
    pub imap: ServerSettings,
    pub smtp: ServerSettings,
    /// What the IMAP server advertised after sign-in.
    pub imap_capabilities: Vec<String>,
    /// Unix time in milliseconds.
    pub created_at: i64,
    /// What agents may do with it (ADR-0012); `off` until its owner allows them.
    #[serde(default)]
    pub agent_access: AgentAccess,
    /// An agent's send goes after this many seconds, during which the
    /// person can call it back; without it (the default), each waits for
    /// approval. At most 20 an hour go so; more wait for approval.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_send_window: Option<u32>,
    /// The copy every new draft gets (Cc or Bcc to an address), if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_copy: Option<AutoCopy>,
    /// How it signs in.
    #[serde(default)]
    pub sign_in: SignIn,
    /// Its OAuth sign-in expired or was withdrawn: sign in again
    /// (`account.oauth_start` with its address) before it syncs or sends.
    #[serde(default)]
    pub needs_sign_in: bool,
}

/// How an account signs in (ADR-0018).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignIn {
    /// A password or app password.
    #[default]
    Password,
    /// OAuth with Microsoft.
    Microsoft,
    /// OAuth with Google.
    Google,
}

/// Parameters of [`methods::ACCOUNT_DISCOVER`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoverParams {
    pub email: String,
}

/// Parameters of [`methods::ACCOUNT_CHECK_SERVER`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerCheckParams {
    pub server: CheckedServer,
    /// IMAP is always TLS.
    pub settings: ServerSettings,
}

/// Result of [`methods::ACCOUNT_CHECK_SERVER`]. Nothing signed in: a wrong
/// password still shows only when the account is added.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerCheckResult {
    /// `None`: it answered, with a certificate valid for it. Otherwise why
    /// not: connect, tls, timeout, not_imap or protocol.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<AccountCheckFailure>,
    /// A sending server that did not answer: other settings on the same
    /// host that did, best first (the same port with the other security,
    /// then 587 with STARTTLS, then 465 with TLS).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<ServerSettings>,
}

/// Where [`methods::ACCOUNT_DISCOVER`] found the servers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscoverSource {
    /// A provider Regards knows, by the address's domain.
    Known,
    /// The domain's mail is hosted by a known provider (its MX records), as
    /// with Microsoft 365 or Google Workspace.
    Mx,
    /// The domain's SRV records (RFC 6186), and the servers answered.
    Dns,
    /// The settings file the domain publishes (autoconfig), and the servers
    /// answered.
    File,
    /// Thunderbird's database of providers, shipped with Regards, by the
    /// domain or its MX host names; the servers answered.
    Database,
    /// The usual names on the domain (`imap.`, `mail.`, `smtp.`), which answered.
    Guess,
}

/// What [`methods::ACCOUNT_DISCOVER`] found: a proposal to fill in the form
/// with, checked when the account is added. Missing parts were not found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoverResult {
    /// `None`: nothing found; ask for the servers.
    pub source: Option<DiscoverSource>,
    /// What people know the provider as ("Infomaniak", "Google Workspace"),
    /// for the form to say, or the name the domain's settings file gives;
    /// absent for servers found by DNS or by their usual names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_name: Option<String>,
    pub imap: Option<ServerSettings>,
    pub smtp: Option<ServerSettings>,
    /// The provider's OAuth sign-in, if Regards knows one (offer it when
    /// `account.oauth_providers` has it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<Provider>,
    /// Only OAuth works: no password form.
    #[serde(default)]
    pub oauth_only: bool,
    /// What to tell the person about the password (an app password …).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_help: Option<String>,
    /// The provider lets no mail app in over IMAP (Proton Mail, Tuta, HEY):
    /// what to tell the person, instead of asking for servers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_imap: Option<String>,
    /// The servers found that only the domain's DNS records name and that are
    /// not on the domain: tell the person their names before the password.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elsewhere: Vec<String>,
}

/// The result of [`methods::ACCOUNT_OAUTH_PROVIDERS`]: those this build has
/// a registered app for. Others sign in with a password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OauthProvidersResult {
    pub providers: Vec<Provider>,
}

/// Parameters of [`methods::ACCOUNT_OAUTH_START`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OauthStartParams {
    pub provider: Provider,
    /// The address, when known, so the provider offers it first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

/// The result of [`methods::ACCOUNT_OAUTH_START`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OauthStartResult {
    /// For [`methods::ACCOUNT_OAUTH_FINISH`] and [`methods::ACCOUNT_OAUTH_CANCEL`].
    pub flow_id: String,
    /// The provider's sign-in page, to open in the system browser.
    pub url: String,
}

/// Parameters of [`methods::ACCOUNT_OAUTH_FINISH`] and [`methods::ACCOUNT_OAUTH_CANCEL`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OauthFlowRef {
    pub flow_id: String,
}

/// Why a sign-in failed: `data.reason` of [`codes::OAUTH_FAILED`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OauthFailure {
    /// This build has no app registered with the provider.
    NotAvailable,
    /// The person said no in the browser, or the sign-in was given up.
    Cancelled,
    /// Nobody came back from the browser in time.
    TimedOut,
    /// The provider refused (the message says how).
    Refused,
    /// The provider could not be reached.
    Offline,
    /// The provider did not say which address signed in.
    NoAddress,
}

/// Parameters of [`methods::HOLD_LIST`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoldListParams {
    /// Only those still waiting.
    #[serde(default)]
    pub pending: bool,
    /// 1 to 200; 50 when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HoldListResult {
    pub holds: Vec<HoldView>,
}

/// Parameters naming a hold: [`methods::HOLD_GET`], [`methods::HOLD_APPROVE`], [`methods::HOLD_REJECT`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoldRef {
    pub id: i64,
}

/// Parameters of [`methods::HOLD_APPROVE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoldApproveParams {
    pub id: i64,
    /// For a suggested voice: the text as the person edited it; what is
    /// saved is what they approved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// For a suggested signature: its name, text and addresses as the person
    /// edited them (its action and `id` stay the agent's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<SignatureSuggestParams>,
}

/// What an agent asked that waits (or waited) for the person.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HoldView {
    pub id: i64,
    /// Unix ms.
    pub created_at: i64,
    /// Undecided by then, it expires.
    pub expires_at: i64,
    /// The agent's connection, and what it came through (`cli`, `mcp`).
    pub session: String,
    pub client: String,
    pub account_id: String,
    /// The request, as the agent made it: run as is once approved.
    pub method: String,
    pub params: Value,
    /// For the person: "Send “Plans” to Bob", "Archive 120 messages".
    pub description: String,
    pub reason: HoldReason,
    /// For a send: the draft (`draft.get` shows it). Changed since, it is
    /// not sent on approval.
    pub draft_id: Option<i64>,
    pub status: HoldStatus,
    pub decided_at: Option<i64>,
    /// Once approved: what running it gave (as the method answers), or why
    /// it could not run.
    pub result: Option<Value>,
    pub error: Option<String>,
    /// For a send: the same message (recipients, subject, text) was already
    /// asked to be sent in this account within the last day.
    #[serde(default)]
    pub repeats: Option<HoldRepeat>,
    /// For a change to messages: which, as they were when the agent asked.
    /// Only the app is told.
    #[serde(default)]
    pub about: Option<HeldChange>,
}

/// The messages a held change is about, in [`HoldView::about`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldChange {
    pub messages: Vec<HeldMessage>,
    /// The folder they would go to, when the request names one.
    #[serde(default)]
    pub to_folder: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldMessage {
    pub id: i64,
    pub account_id: String,
    pub folder: String,
    pub subject: String,
    pub from: Option<Person>,
    /// Unix ms.
    pub received_at: i64,
    /// Its Message-ID: approved, the change runs only on that message.
    pub message_id: Option<String>,
}

/// The earlier request to send the same message, in [`HoldView::repeats`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoldRepeat {
    /// When it was asked (Unix ms).
    pub asked_at: i64,
    /// The hold it waited as, and what became of it; `None` when it went
    /// by itself after the account's undo window.
    pub hold_id: Option<i64>,
    pub status: Option<HoldStatus>,
}

/// Parameters of [`methods::ACCESS_ASK`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessAskParams {
    /// Read, Triage or Send.
    pub level: AgentAccess,
    /// The account it needs, by address, if it knows which.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// Why, in a sentence: shown to the person as the agent's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessRequestStatus {
    Pending,
    /// The person opened one account or more.
    Granted,
    Declined,
    /// Not decided in time.
    Expired,
}

/// Result of [`methods::ACCESS_ASK`]. The same whether or not the account
/// named exists: an account closed to agents stays invisible to them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessAskResult {
    /// The request; `None` when nothing was asked (the account named is
    /// already open at that level).
    pub request_id: Option<i64>,
    /// Pending: asked now, or still waiting from before. Declined: the person
    /// said no to the same request within the last day. Granted: the account
    /// named is open at that level already.
    pub status: AccessRequestStatus,
    /// Pending: undecided by then (Unix ms), it expires.
    pub expires_at: Option<i64>,
    /// Declined: not asked again before then (Unix ms).
    pub retry_after: Option<i64>,
    /// What to do next, for the agent.
    pub message: String,
}

/// A request for access, as the app shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessRequestView {
    pub id: i64,
    /// Unix ms.
    pub created_at: i64,
    /// Undecided by then, it expires.
    pub expires_at: i64,
    /// What it came through (`cli`, `mcp`), and the app the agent runs in,
    /// as it named itself, if it did.
    pub client: String,
    pub app: Option<String>,
    pub level: AgentAccess,
    /// The account it named, as written, if it named one.
    pub address: Option<String>,
    /// The account here that `address` names, if there is one.
    pub account_id: Option<String>,
    /// Why, in the agent's words.
    pub reason: Option<String>,
    pub status: AccessRequestStatus,
    pub decided_at: Option<i64>,
    /// The accounts the person opened, once granted.
    pub granted: Vec<String>,
}

/// Result of [`methods::ACCESS_REQUESTS`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessRequestListResult {
    pub requests: Vec<AccessRequestView>,
}

/// Parameters of [`methods::ACCESS_GRANT`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessGrantParams {
    pub id: i64,
    /// The accounts to open: one at least.
    pub account_ids: Vec<String>,
    /// Read, Triage or Send; an account already above it keeps its level.
    pub level: AgentAccess,
}

/// Parameters naming a request for access: [`methods::ACCESS_DECLINE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessRequestRef {
    pub id: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldReason {
    /// Sending: every send by an agent waits.
    Sending,
    /// More messages at once than an agent may change.
    Bulk,
    /// Deleting for good.
    Delete,
    /// A suggested voice: only the person changes a voice (ADR-0020).
    Voice,
    /// A note with a link, an address or bank details in it (ADR-0020).
    Note,
    /// A suggested signature, or a change to the signatures (ADR-0021).
    Signature,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldStatus {
    Pending,
    /// Approved, and it ran.
    Approved,
    Rejected,
    /// Not decided in time.
    Expired,
    /// Approved, but it could not run (see `error`).
    Failed,
}

/// Parameters of [`methods::AGENT_ACTIVITY`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentActivityParams {
    /// Only what was done with this account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    /// Page size, 1 to 500; 100 when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Older than this entry (`next` of the page before).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentActivityResult {
    pub entries: Vec<AgentActivity>,
    pub next: Option<i64>,
}

/// One request an agent made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentActivity {
    pub id: i64,
    /// Unix time in milliseconds.
    pub at: i64,
    /// The agent's connection: requests made together share it.
    pub session: String,
    /// What it came through: `cli`, `mcp` (or `desktop` without the app's token).
    pub client: String,
    pub method: String,
    /// Its parameters, secrets taken out; `{ "cut": … }` when long.
    pub args: Value,
    /// The account it acted on, when it named one, and what that account allowed then.
    pub account_id: Option<String>,
    pub access: Option<AgentAccess>,
    pub decision: AgentDecision,
    /// Set when it failed (`decision` is `denied` when it was not allowed).
    pub error_code: Option<i32>,
    pub error: Option<String>,
    pub duration_ms: i64,
    /// For a change it made: how what it changed stood before (messages,
    /// a draft or a sender), as JSON.
    #[serde(default)]
    pub before: Option<Value>,
    /// What reverses that change ([`methods::UNDO_APPLY`]), and whether it
    /// still can (what an agent did can be undone for a day, and once).
    #[serde(default)]
    pub undo_id: Option<i64>,
    #[serde(default)]
    pub undoable: bool,
    /// Until when it can be undone (ms since the epoch), while it can.
    #[serde(default)]
    pub undo_until: Option<i64>,
    /// What became of that undo; `None` when the change had none.
    #[serde(default)]
    pub undo_state: Option<UndoState>,
}

/// What became of the undo of an agent's change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UndoState {
    /// It can still be undone (`undoable`).
    Open,
    /// The person undid it.
    Used,
    /// It was not undone in time.
    Expired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentDecision {
    Allowed,
    Denied,
    /// Waiting for the person to approve it.
    Held,
    Approved,
    Rejected,
}

/// Parameters of [`methods::ACCOUNT_SET_AGENT_ACCESS`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentAccessParams {
    pub account_id: String,
    pub access: AgentAccess,
}

/// Parameters of [`methods::ACCOUNT_SET_AGENT_SEND`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSendParams {
    pub account_id: String,
    /// Seconds, 10 to 600, that an agent's send waits before it goes, during
    /// which the person can call it back. `None`: each waits for approval.
    #[serde(default)]
    pub window_seconds: Option<u32>,
}

/// Parameters of [`methods::ACCOUNT_REMOVE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountRemoveParams {
    pub id: String,
}

/// Parameters naming one account: [`methods::ACCOUNT_SYNC`], [`methods::MAILBOX_LIST`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountRef {
    pub account_id: String,
}

/// Parameters of [`methods::MAILBOX_CREATE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailboxCreateParams {
    pub account_id: String,
    /// Inside this folder; `None`: at the top.
    #[serde(default)]
    pub parent_id: Option<i64>,
    pub name: String,
}

/// Parameters of [`methods::MAILBOX_RENAME`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailboxRenameParams {
    pub mailbox_id: i64,
    /// Its own name, not the path of the folders it is in.
    pub name: String,
}

/// Parameters naming one folder: [`methods::MAILBOX_DELETE`], [`methods::MAILBOX_EMPTY`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailboxRef {
    pub mailbox_id: i64,
}

/// Where an account's sync stands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncState {
    pub running: bool,
    /// Unix time in milliseconds of the last complete sync since the daemon started.
    pub last_success_at: Option<i64>,
    /// Why the last sync failed, if it did.
    pub last_error: Option<String>,
    /// A push connection is waiting for new mail (IMAP IDLE), so changes arrive within seconds.
    #[serde(default)]
    pub push_active: bool,
    /// Why the push connection keeps failing (after a few tries in a row), until
    /// it waits for new mail again: new mail arrives only on a sync meanwhile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push_error: Option<String>,
}

/// Parameters of [`methods::MAILBOX_SET_ROLE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailboxSetRoleParams {
    pub account_id: String,
    /// Sent, Drafts, Trash, Archive or Junk.
    pub role: Role,
    /// The folder chosen for it; `None`: the one the server marks or names so.
    #[serde(default)]
    pub mailbox_id: Option<i64>,
}

/// Parameters of [`methods::MAILBOX_MAKE_ROLE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailboxRoleParams {
    pub account_id: String,
    /// Sent, Drafts, Trash, Archive or Junk.
    pub role: Role,
}

/// Result of [`methods::MAILBOX_ROLES`], [`methods::MAILBOX_SET_ROLE`] and
/// [`methods::MAILBOX_MAKE_ROLE`]: Sent, Drafts, Trash, Archive and Junk, in that order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailboxRolesResult {
    pub roles: Vec<MailboxRoleView>,
}

/// One of the folders an account files mail into.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailboxRoleView {
    pub role: Role,
    /// The folder Regards files that mail in (for Archive on Gmail, All
    /// Mail); `None`: the account has none.
    pub mailbox_id: Option<i64>,
    /// The person chose that folder; `false`: the server marks or names it
    /// so, or Regards made it.
    pub chosen: bool,
    /// The folder Regards files it in when the person chose none: the one
    /// the server marks or names so. `None`: there is none.
    #[serde(default)]
    pub automatic: Option<i64>,
    /// Why the server would not make the missing folder, in its words, when
    /// it refused since the daemon started.
    pub refusal: Option<String>,
}

/// A mailbox as clients see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailboxSummary {
    pub id: i64,
    pub name: String,
    pub delimiter: Option<char>,
    pub role: Option<Role>,
    pub selectable: bool,
    /// Unread messages; for the inbox, leaving out what is set aside or snoozed.
    #[serde(default)]
    pub unread: u32,
}

/// Result of [`methods::MAILBOX_LIST`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailboxListResult {
    /// Role folders first (inbox, drafts, sent, …), then by name.
    pub mailboxes: Vec<MailboxSummary>,
    pub sync: SyncState,
}

/// Result of [`methods::ACCOUNT_SYNC`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncResult {
    /// `true` when a sync was already running; nothing else was started.
    pub already_running: bool,
    pub mailboxes_added: usize,
    pub mailboxes_updated: usize,
    pub mailboxes_removed: usize,
    pub messages_added: usize,
    pub flag_changes: usize,
    pub messages_removed: usize,
    /// Server responses that could not be read and were skipped.
    pub unreadable: usize,
}

/// Result of [`methods::CHANGES_SUBSCRIBE`] and params of [`notifications::CHANGES`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangesNotification {
    /// Increases with every change of any kind, including sync status.
    pub version: u64,
    /// The mail database revision.
    pub revision: i64,
}

/// Where a page of messages ended; pass it as `before` for the next page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageCursor {
    /// The last message's place in the list: its `listed_at`.
    pub received_at: i64,
    pub id: i64,
}

/// Parameters of [`methods::MESSAGE_LIST`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageListParams {
    pub mailbox_id: i64,
    /// Page size, 1 to 500; 50 when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<MessageCursor>,
    /// In the inbox: only this Smart Inbox section.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<Section>,
    /// In the inbox: only mail read (`true`) or unread (`false`), as the
    /// card view shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<bool>,
    /// In the inbox, without `section` or `seen`: the account's Done mail too
    /// (its Archive, or All Mail without what is in the inbox), by date among
    /// the rest, as Spark's "Show Done" does. Those rows have the Archive's
    /// (or All Mail's) `mailbox_id`: the app shows them as done.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub with_done: bool,
}

/// Parameters of [`methods::SEARCH`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchParams {
    /// What was typed. Words match subject, people and text (the last one
    /// also as the start of a word); `"a phrase"`, `-word`; `from:` `to:`
    /// `subject:`; `has:attachment`; `is:unread` `is:read` `is:flagged`;
    /// `in:<folder or role>` (`in:anywhere` takes in Trash and Junk, left
    /// out otherwise); `before:` / `after:` `YYYY-MM-DD`; `is:pinned`;
    /// "today", "yesterday", "this week", "last week", "this month", "last
    /// month", "last 3 days" (weeks, months), and in French.
    pub query: String,
    /// Only this account; every account when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    /// Page size, 1 to 500; 50 when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<MessageCursor>,
    /// The local time's offset from UTC in minutes, for "today", "last week"
    /// and the like; UTC days when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utc_offset_minutes: Option<i32>,
}

/// What [`methods::SEARCH`] found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchResult {
    /// One copy of each message (its inbox copy, if it has one), newest first.
    pub messages: Vec<MessageSummary>,
    /// On the first page, when the words match few messages: the best
    /// matches, best first (they are among the pages too).
    #[serde(default)]
    pub top: Vec<MessageSummary>,
    /// Set when there may be older results.
    pub next: Option<MessageCursor>,
    /// Changes still to index: while it is above 0, recent mail may be missing.
    pub indexing: u64,
    /// When nothing was found: the search with its unknown words replaced
    /// by the nearest known ones, which does find something ("did you
    /// mean …?"). To offer, not to run unasked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
}

/// What [`methods::SEARCH_SERVER`] found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerSearchResult {
    /// Found by the servers and on this device: one copy of each (its inbox
    /// copy, if it has one), newest first.
    pub messages: Vec<MessageSummary>,
    /// Set when there may be older results.
    pub next: Option<MessageCursor>,
    /// Found by the servers but not on this device yet: older than what has
    /// been fetched so far, or just arrived.
    pub not_here: u32,
    /// Accounts whose server could not be searched now (offline, say).
    pub unreachable: Vec<String>,
}

/// A message in a list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageSummary {
    pub id: i64,
    /// The folder it is in, or on its way to.
    #[serde(default)]
    pub mailbox_id: i64,
    pub uid: u32,
    pub subject: String,
    pub from: Option<Person>,
    /// The first few recipients (To, then Cc): enough to show mail one sent
    /// as "to Lena, Bob".
    #[serde(default)]
    pub to: Vec<Person>,
    /// When the server received it, Unix time in milliseconds.
    pub received_at: i64,
    /// The Date header, Unix time in milliseconds.
    pub sent_at: Option<i64>,
    pub seen: bool,
    pub flagged: bool,
    pub answered: bool,
    pub size: Option<u32>,
    /// Pinned on this device (plan §5.5).
    #[serde(default)]
    pub pinned: bool,
    /// Its conversation is muted: new mail in it tells of nothing.
    #[serde(default)]
    pub muted: bool,
    /// Its conversation was made a priority ([`methods::MESSAGE_PRIORITY`]).
    #[serde(default)]
    pub priority: bool,
    /// Set aside: out of the inbox until brought back.
    #[serde(default)]
    pub aside: bool,
    /// Out of the inbox until then (Unix ms).
    #[serde(default)]
    pub snoozed_until: Option<i64>,
    /// "Remind me if no reply by" then (Unix ms).
    #[serde(default)]
    pub remind_at: Option<i64>,
    /// A reminder came due with no reply: it shows in the inbox, wherever the
    /// message is filed, until it is done ([`methods::MESSAGE_REMIND`] with no time).
    #[serde(default)]
    pub reminded: bool,
    /// Its Smart Inbox section (none until sorted).
    #[serde(default)]
    pub section: Option<Section>,
    /// How many messages its conversation has (1 when alone).
    #[serde(default = "one")]
    pub thread_size: u32,
    /// It has attached files (not inline images).
    #[serde(default)]
    pub has_attachments: bool,
    /// The start of its text, whitespace collapsed (about 140 characters).
    #[serde(default)]
    pub preview: Option<String>,
    /// Its place in the list: `received_at`, except in the inbox for what came
    /// back to it (a snooze that ended, a reminder), listed by when it did.
    #[serde(default)]
    pub listed_at: i64,
    /// Its sender is blocked, by address or domain, in its account: the
    /// list dims it (its mail goes to Junk).
    #[serde(default)]
    pub blocked: bool,
}

fn one() -> u32 {
    1
}

/// Parameters naming one message: [`methods::MESSAGE_GET`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageRef {
    pub id: i64,
}

/// Result of [`methods::MESSAGE_GET`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageDetail {
    pub message: MessageSummary,
    /// The folder it is in, or on its way to.
    pub mailbox_id: i64,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    /// The text version, or text derived from the HTML.
    pub text: String,
    /// Whether there is an HTML version to show instead.
    pub has_html: bool,
    /// Remote images in the HTML version, which are not loaded unless asked for.
    pub remote_images: usize,
    /// The person lets this sender's (or its domain's) remote images load:
    /// `message.html` shows them without `allow_remote`. Not for a message
    /// whose sender the mail server could not confirm.
    #[serde(default)]
    pub images_from_sender: bool,
    /// The mail server checked who the message is from (its
    /// `Authentication-Results`) and could not confirm it.
    #[serde(default)]
    pub sender_unconfirmed: bool,
    pub attachments: Vec<Attachment>,
    /// A link that opens it in Regards: by its Message-ID
    /// (`regards://message-id/…`), so it still works once the message has
    /// moved; by its number without one.
    #[serde(default)]
    pub link: String,
}

/// What an invitation in a message asks ([`methods::INVITATION_GET`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvitationView {
    /// "request" (to answer), "cancel" (it is off), or another iMIP method, lower case.
    pub method: String,
    pub summary: String,
    pub location: Option<String>,
    pub start: Option<CalendarTime>,
    pub end: Option<CalendarTime>,
    pub organizer: Option<Person>,
    /// How many are invited.
    pub attendees: usize,
    /// It repeats: an answer is for every occurrence.
    pub repeats: bool,
    /// The person's address it was sent to, which answers it.
    pub me: Option<String>,
    /// How the invitation says the person stands ("needs-action", "accepted"…), lower case.
    pub status: Option<String>,
    /// What the person answered in Regards to this version of it.
    pub answered: Option<InvitationAnswer>,
}

/// A time as an invitation writes it: the app shows it in local time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarTime {
    /// `20261030T100000`, or `20261030` for a whole day.
    pub value: String,
    /// Its time zone (an IANA name, or a Windows one), when not UTC.
    pub zone: Option<String>,
    pub utc: bool,
    pub all_day: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InvitationAnswer {
    Accepted,
    Tentative,
    Declined,
}

/// Parameters of [`methods::INVITATION_RESPOND`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvitationRespondParams {
    pub message_id: i64,
    pub answer: InvitationAnswer,
}

/// Parameters of [`methods::MESSAGE_LOCATE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageLocateParams {
    /// Without angle brackets, as in a `regards://message-id/…` link (decoded).
    pub message_id: String,
}

/// Result of [`methods::MESSAGE_LOCATE`]: the copy to open, if one is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageLocateResult {
    pub id: Option<i64>,
}

/// Parameters of [`methods::MESSAGE_SET_FLAGS`]. Omitted flags stay as they are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetFlagsParams {
    pub ids: Vec<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flagged: Option<bool>,
}

/// Result of [`methods::MESSAGE_SET_FLAGS`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetFlagsResult {
    /// Messages whose flags actually changed.
    pub changed: usize,
    /// Set when something changed. Undo sets back only the flags still as
    /// this left them.
    #[serde(default)]
    pub undo: Option<UndoInfo>,
}

/// One message of a conversation, and where it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadEntry {
    pub message: MessageSummary,
    pub mailbox_id: i64,
    pub mailbox_name: String,
    pub mailbox_role: Option<Role>,
}

/// Result of [`methods::THREAD_GET`]: oldest first, one entry per message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadView {
    pub messages: Vec<ThreadEntry>,
    /// Replies being written in the conversation, not sent yet, oldest
    /// first. For the Regards app only: agents are not shown them here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drafts: Vec<ThreadDraft>,
    /// Replies in the Outbox: scheduled, waiting, or not sent. For the
    /// Regards app only, as the drafts are.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsent: Vec<ThreadUnsent>,
}

/// A reply that has not gone out yet, shown in its conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadUnsent {
    pub entry: OutboxEntryView,
    /// Its first words, as [`ThreadDraft::preview`]; empty when its draft is gone.
    pub preview: String,
}

/// A reply being written, shown in its conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadDraft {
    pub id: i64,
    pub to: Vec<Person>,
    /// Its first words, without the quoted message under them.
    pub preview: String,
    /// Unix ms.
    pub updated_at: i64,
}

/// Parameters of [`methods::MESSAGE_ARCHIVE`] and [`methods::MESSAGE_TRASH`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageIds {
    pub ids: Vec<i64>,
}

/// One message's labels, in [`LabelsResult`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageLabels {
    pub id: i64,
    /// The label folders' ids.
    pub labels: Vec<i64>,
}

/// The result of [`methods::MESSAGE_LABELS`]: the messages asked for, in their order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelsResult {
    pub messages: Vec<MessageLabels>,
}

/// Parameters of [`methods::MESSAGE_SET_LABELS`]: the same change for each message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetLabelsParams {
    pub ids: Vec<i64>,
    /// Label folders to add.
    #[serde(default)]
    pub add: Vec<i64>,
    /// Label folders to remove.
    #[serde(default)]
    pub remove: Vec<i64>,
}

/// The result of [`methods::MESSAGE_SET_LABELS`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetLabelsResult {
    /// Each message's labels now.
    pub messages: Vec<MessageLabels>,
    /// Copies deleted with a label removed: gone from the label's folder,
    /// including any of `ids` that was that copy.
    pub gone: Vec<i64>,
    /// Set when a label was added or removed.
    #[serde(default)]
    pub undo: Option<UndoInfo>,
}

/// The result of [`methods::MESSAGE_CONVERSATION_IDS`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationIdsResult {
    /// The ones asked for first, in their order; the rest of each
    /// conversation newest first; each once.
    pub ids: Vec<i64>,
}

/// Parameters of [`methods::MESSAGE_MOVE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveParams {
    pub ids: Vec<i64>,
    /// The folder to move them to.
    pub mailbox_id: i64,
}

/// Result of [`methods::MESSAGE_COPY`]: how many copies are on their way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyResult {
    pub copied: usize,
}

/// How to reverse an action, for a few minutes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoInfo {
    pub id: i64,
    /// What was done, for example "Archived 2 messages".
    pub description: String,
}

/// Result of the move actions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveResult {
    pub moved: usize,
    /// Set when something moved.
    pub undo: Option<UndoInfo>,
}

/// Result of [`methods::MESSAGE_DELETE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteResult {
    pub deleted: usize,
}

/// Parameters of [`methods::UNDO_APPLY`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoParams {
    pub id: i64,
}

/// Result of [`methods::UNDO_APPLY`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoResult {
    /// What was put back: messages moved, marks, flags, labels, notes, drafts.
    pub undone: usize,
    /// What could not be put back: a message gone from the server, a label
    /// deleted since, or a flag or label changed again since (that is the
    /// person's, and stays).
    #[serde(default)]
    pub skipped: usize,
}

/// Parameters of [`methods::MESSAGE_PIN`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinParams {
    pub ids: Vec<i64>,
    pub pinned: bool,
}

/// Parameters of [`methods::MESSAGE_MUTE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MuteParams {
    pub ids: Vec<i64>,
    pub muted: bool,
}

/// Parameters of [`methods::MESSAGE_PRIORITY`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriorityParams {
    pub ids: Vec<i64>,
    pub priority: bool,
}

/// Parameters of [`methods::MESSAGE_SET_ASIDE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AsideParams {
    pub ids: Vec<i64>,
    /// `false` brings them back to the inbox.
    pub aside: bool,
}

/// Parameters of [`methods::MESSAGE_SNOOZE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnoozeParams {
    pub ids: Vec<i64>,
    /// When they come back (Unix ms). `None` with `someday` false ends the snooze.
    #[serde(default)]
    pub until: Option<i64>,
    /// No time: they come back only when asked (or when someone replies).
    #[serde(default)]
    pub someday: bool,
    /// They come back without a notification (still unread, in the inbox).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quiet: bool,
}

/// One section of the Smart Inbox: how many messages, how many unread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionCount {
    pub section: Section,
    pub total: u32,
    pub unread: u32,
}

/// Result of [`methods::SMART_OVERVIEW`]: the sections with mail, in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmartOverviewResult {
    pub sections: Vec<SectionCount>,
}

/// What is known about a sender, for one account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SenderView {
    pub address: String,
    /// The section the person chose for them, if any.
    pub policy: Option<Policy>,
    pub priority: bool,
    /// The account has written to them.
    pub written_to: bool,
    /// Blocked, by address or domain: their mail goes to Junk.
    #[serde(default)]
    pub blocked: bool,
    /// Quiet, by address or domain: their new mail tells of nothing.
    #[serde(default)]
    pub quiet: bool,
    /// When the first message the account holds from them arrived (Unix ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_at: Option<i64>,
    /// How many messages from them the account holds, in every folder.
    #[serde(default)]
    pub received: u32,
}

/// Parameters of [`methods::SENDER_SET_IMAGES`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SenderImagesParams {
    pub account_id: String,
    /// An address, or a whole domain as `@example.org`.
    pub address: String,
    pub allow: bool,
}

/// The result of [`methods::SENDER_IMAGES`]: addresses and `@domain`s, sorted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SenderImagesResult {
    pub senders: Vec<String>,
}

/// The result of [`methods::SENDER_BLOCKED`]: addresses and `@domain`s, sorted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SenderBlockedResult {
    pub senders: Vec<String>,
}

/// Parameters of [`methods::SENDER_BLOCK`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SenderBlockParams {
    pub account_id: String,
    /// An address, or a whole domain as `@example.org`.
    pub address: String,
    pub blocked: bool,
}

/// Parameters of [`methods::SENDER_QUIET`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SenderQuietParams {
    pub account_id: String,
    /// An address, or a whole domain as `@example.org`.
    pub address: String,
    pub quiet: bool,
}

/// Parameters and result of [`methods::SMART_SET_SCREENING`] and [`methods::SMART_SCREENING`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreeningParams {
    pub mode: Screening,
}

/// Result of [`methods::MESSAGE_EXPLAIN`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExplainResult {
    pub section: Section,
    /// The rule that placed it.
    pub reason: Reason,
    /// None for a message without a sender's address.
    pub sender: Option<SenderView>,
    /// The choices for everyone at the sender's domain (`@example.org`),
    /// which `sender` includes; none without a domain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<SenderView>,
}

/// Parameters of [`methods::SENDER_SET`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SenderSetParams {
    pub account_id: String,
    pub address: String,
    /// Where their mail goes; none to let the rules decide.
    #[serde(default)]
    pub policy: Option<Policy>,
    #[serde(default)]
    pub priority: bool,
}

/// Result of [`methods::SENDER_SET`]: how many messages changed section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SenderSetResult {
    pub changed: usize,
}

/// Parameters of [`methods::MESSAGE_REMIND`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemindParams {
    pub ids: Vec<i64>,
    /// When to remind if nobody has replied (Unix ms, in the future). `None`:
    /// no reminder, and done with one that came due.
    #[serde(default)]
    pub at: Option<i64>,
}

/// Result of marking messages (pin, set aside, snooze, remind).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkResult {
    /// Messages whose mark changed.
    pub changed: usize,
    /// Set when something changed.
    pub undo: Option<UndoInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum View {
    Pinned,
    Aside,
    Snoozed,
    /// Waiting for a reply, with a reminder set.
    Reminders,
    /// Invitations in the inbox not answered yet.
    Invitations,
    /// Answers to invitations in the inbox: accepted, declined or maybe.
    InvitationReplies,
}

/// Parameters of [`methods::MESSAGE_VIEW`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewParams {
    pub account_id: String,
    pub view: View,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<MessageCursor>,
}

/// A message being written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftView {
    pub id: i64,
    pub account_id: String,
    /// Who it goes out from: its identity's name and address.
    pub from: Person,
    /// That identity (`None` only for an account without one).
    #[serde(default)]
    pub identity_id: Option<i64>,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    pub bcc: Vec<Person>,
    pub subject: String,
    /// The text; with `html`, its plain-text version.
    pub body: String,
    /// The formatted version, when it was written with formatting. Withheld
    /// from agents, who get `markdown` and `kept` instead.
    #[serde(default)]
    pub html: Option<String>,
    /// For an agent (ADR-0023 §7): the words above the signature and the
    /// quote, as Markdown, what `draft.revise` changes. All of the text
    /// when the signature or the quote has been changed since it was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markdown: Option<String>,
    /// For an agent: what stays below its words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<DraftKept>,
    /// The stored message it answers, if any.
    pub replying_to: Option<i64>,
    /// Unix time in milliseconds.
    pub updated_at: i64,
    /// Files going with it, in the order attached.
    #[serde(default)]
    pub attachments: Vec<DraftAttachment>,
    /// It is in the outbox: take it back before changing it.
    pub sending: bool,
    /// Another account's identity the composer may switch to, while
    /// nobody has: the address the mail was written to, say. Offered only —
    /// never taken on its own — and withheld from agents.
    #[serde(default)]
    pub offer: Option<DraftOffer>,
}

/// What stays below an agent's words in a draft (ADR-0023 §7).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftKept {
    /// The signature's name, if one is below.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
    /// Who wrote the message quoted below (a reply).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quoting: Option<Person>,
    /// Who wrote the message forwarded below.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forwarding: Option<Person>,
}

/// Another account's identity offered to the composer of a draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftOffer {
    pub identity_id: i64,
    /// The account the identity would move the draft under.
    pub account_id: String,
    /// Who it goes out from: its name and address.
    pub from: Person,
}

/// A file attached to a draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftAttachment {
    pub id: i64,
    pub name: String,
    pub mime: String,
    pub size: u64,
    /// An image in the text: the draft's HTML refers to it as `cid:<content_id>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_id: Option<String>,
    /// Added by an agent, and from where: its draft's send waits for the
    /// person's approval (ADR-0023 §9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<FileOrigin>,
}

/// Where a file an agent added to a draft came from (ADR-0023 §10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FileOrigin {
    /// Its bytes, sent by the agent ([`methods::DRAFT_ADD_FILE`]).
    Upload {
        /// Where the agent says it read them (a path, say). Never opened,
        /// nor checked: shown to the person as what the agent said.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        said: Option<String>,
    },
    /// A file of a stored message, copied by an agent (a forward, say).
    Message { message_id: i64 },
}

/// The most bytes in one part of [`methods::DRAFT_ADD_FILE`]: in base64,
/// well under the 16 MiB frame.
pub const MAX_FILE_PART: usize = 8 * 1024 * 1024;

/// Parameters of [`methods::DRAFT_ADD_FILE`]: one part of a file. Parts
/// come in order, the first at `offset` 0; another file can be sent before
/// one is done. What is not finished when the connection closes is dropped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftAddFileParams {
    pub draft_id: i64,
    /// The file's name, as the recipients will see it.
    pub name: String,
    /// The whole file's size in bytes.
    pub size: u64,
    /// The whole file's SHA-256, hex: checked once all of it has come.
    pub sha256: String,
    /// Where the file came from, as the caller says (a path, say): shown
    /// to the person and kept in the agents' activity, never opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// Where this part starts in the file.
    #[serde(default)]
    pub offset: u64,
    /// This part's bytes, base64: at most [`MAX_FILE_PART`] of them.
    pub data: String,
    /// This part's SHA-256, hex.
    pub part_sha256: String,
}

/// What [`methods::DRAFT_ADD_FILE`] gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftAddFileResult {
    /// The file's bytes received so far.
    pub received: u64,
    /// The draft, once the last part has come and the file is on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<DraftView>,
}

/// Parameters of [`methods::DRAFT_COPY_FILE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftCopyFileParams {
    pub draft_id: i64,
    /// The stored message the file is in.
    pub message_id: i64,
    /// Which of its files, as [`AttachmentRef`] counts them.
    pub index: u32,
}

/// Parameters of [`methods::DRAFT_HTML`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftHtmlParams {
    pub id: i64,
    /// As in [`MessageHtmlParams`]: every web link becomes
    /// `<link_prefix><percent-encoded URL>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_prefix: Option<String>,
}

/// Parameters of [`methods::DRAFT_ATTACH_IMAGE`]: an image put in the text
/// (pasted, say), as its bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftAttachImageParams {
    pub draft_id: i64,
    pub name: String,
    /// image/png, image/jpeg, image/gif or image/webp.
    pub mime: String,
    /// The bytes, base64.
    pub data: String,
}

/// What [`methods::DRAFT_ATTACH_IMAGE`] gives: the image's Content-ID, and the draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftImageAttached {
    pub content_id: String,
    pub draft: DraftView,
}

/// What [`methods::DRAFT_IMAGES`] gives: the images in a draft's text, to show while writing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftImagesResult {
    pub images: Vec<DraftImage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftImage {
    pub content_id: String,
    pub mime: String,
    /// The bytes, base64.
    pub data: String,
}

/// Parameters of [`methods::DRAFT_ATTACH_FILE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftAttachFileParams {
    pub draft_id: i64,
    /// An absolute path to a file the user chose.
    pub path: String,
    /// An image to put in the text rather than beside it.
    #[serde(default)]
    pub inline: bool,
}

/// Parameters of [`methods::DRAFT_DETACH`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftDetachParams {
    pub draft_id: i64,
    pub attachment_id: i64,
}

/// Parameters of [`methods::DRAFT_LIST`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftListParams {
    /// Only this account's; all accounts' when absent.
    #[serde(default)]
    pub account_id: Option<String>,
}

/// Result of [`methods::DRAFT_LIST`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftListResult {
    pub drafts: Vec<DraftView>,
}

/// Parameters of [`methods::DRAFT_CREATE`]; everything may start empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftCreateParams {
    pub account_id: String,
    #[serde(default)]
    pub to: Vec<Person>,
    #[serde(default)]
    pub cc: Vec<Person>,
    #[serde(default)]
    pub bcc: Vec<Person>,
    #[serde(default)]
    pub subject: String,
    /// The text, plain. Not with `markdown`.
    #[serde(default)]
    pub body: String,
    /// Who it is from; the account's default identity when not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_id: Option<i64>,
    /// The text as Markdown (ADR-0023), instead of `body`: the daemon makes
    /// it formatted, the signature below it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markdown: Option<String>,
}

/// Parameters of [`methods::DRAFT_REPLY`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftReplyParams {
    /// The stored message to answer.
    pub message_id: i64,
    /// Reply to everyone, not just the sender.
    #[serde(default)]
    pub all: bool,
    /// The local time's offset from UTC in minutes, for "On <when>, … wrote:";
    /// UTC when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utc_offset_minutes: Option<i32>,
    /// What the reply says, as Markdown (ADR-0023): above the signature and
    /// the quote. None: the reply starts empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markdown: Option<String>,
}

/// Parameters of [`methods::DRAFT_FORWARD`]: `{ "id": … }` as a [`MessageRef`], and
/// optionally the local time's offset from UTC in minutes for its "Date:" line.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftForwardParams {
    pub id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utc_offset_minutes: Option<i32>,
    /// A note above the forwarded message, as Markdown (ADR-0023), above
    /// the signature. None: it starts empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markdown: Option<String>,
}

/// Names a draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftRef {
    pub id: i64,
}

/// Parameters of [`methods::DRAFT_UPDATE`]: the whole of what the draft says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftUpdateParams {
    pub id: i64,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    pub bcc: Vec<Person>,
    pub subject: String,
    /// The text. Ignored when `html` is given: the daemon derives it.
    pub body: String,
    /// The formatted version, from the Regards app only: an agent's is
    /// refused, since formatting could hide words from the person who
    /// approves the message. The daemon sanitises it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
}

/// Parameters of [`methods::DRAFT_REVISE`]: only what is given changes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftReviseParams {
    pub id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<Vec<Person>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cc: Option<Vec<Person>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bcc: Option<Vec<Person>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    /// New words, as Markdown, for those `markdown` in the draft gave: the
    /// signature and the quote below stay. Blocks said as they were keep
    /// their formatting exactly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markdown: Option<String>,
    /// Refused when the draft changed after this (its `updated_at`, as read).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub if_unchanged_since: Option<i64>,
}

/// One of the names and addresses an account sends as.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentityView {
    pub id: i64,
    pub account_id: String,
    pub name: String,
    pub email: String,
    /// The default signature (ADR-0021), if any.
    #[serde(default)]
    pub signature_id: Option<i64>,
    /// Its text, put below what is written and above a quote; empty for none.
    pub signature: String,
    /// How agents should write as this address (ADR-0020); kept while off.
    #[serde(default)]
    pub voice: String,
    /// Whether agents are given the voice.
    #[serde(default)]
    pub voice_on: bool,
    pub is_default: bool,
}

/// Result of [`methods::IDENTITY_LIST`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentityListResult {
    pub identities: Vec<IdentityView>,
}

/// A declared route, as [`methods::ROUTE_LIST`] shows it: mail written to
/// another account's identity arrives in the account's mailbox, and goes
/// out from that identity without asking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteView {
    pub id: i64,
    /// The account whose mailbox holds the mail.
    pub account_id: String,
    pub identity_id: i64,
    /// Who the mail goes out from: its name and address.
    pub from: Person,
}

/// Result of [`methods::ROUTE_LIST`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteListResult {
    pub routes: Vec<RouteView>,
}

/// Parameters of [`methods::ROUTE_ADD`]: the account whose mailbox holds
/// the mail, and the identity (of another account) it is written to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteAddParams {
    pub account_id: String,
    pub identity_id: i64,
}

/// Names a declared route: [`methods::ROUTE_REMOVE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteRef {
    pub id: i64,
}

/// Parameters of [`methods::IDENTITY_SAVE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentitySaveParams {
    /// The identity to change; none to add one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
    pub account_id: String,
    #[serde(default)]
    pub name: String,
    pub email: String,
    /// The default signature from the list (ADR-0021); `null` for none.
    /// When absent, `signature` is used instead.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub signature_id: Option<Option<i64>>,
    /// The signature as text, as before the list: the one with that text
    /// becomes the default (made, named after the address, if there is
    /// none); empty for none. Ignored when `signature_id` is given.
    #[serde(default)]
    pub signature: String,
}

/// A field that may be absent (`None`), or present and `null` (`Some(None)`).
fn present<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// Parameters of [`methods::IDENTITY_SET_SIGNATURE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentitySetSignatureParams {
    pub id: i64,
    /// None for no signature.
    pub signature_id: Option<i64>,
}

/// A signature (ADR-0021).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureView {
    pub id: i64,
    /// For the person only: "Formal", "Short".
    pub name: String,
    /// Plain text; with `html`, its plain-text version.
    pub body: String,
    /// The formatted version, sanitised, its pictures embedded (`data:`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    pub updated_at: i64,
}

/// Result of [`methods::SIGNATURE_LIST`]: by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureListResult {
    pub signatures: Vec<SignatureView>,
    /// For an agent: each address of the accounts open to it, with the
    /// signature it starts with. The app reads identities instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<SignatureAddress>,
}

/// One of the person's addresses and the signature it starts with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureAddress {
    pub account_id: String,
    pub address: String,
    /// None: it adds no signature.
    pub signature_id: Option<i64>,
}

/// What a suggested signature does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignatureAction {
    /// Write a new signature (no `id`) or change one.
    Save,
    /// Delete signature `id`.
    Remove,
    /// Only which signature the addresses start with: `id`, or none.
    Default,
}

/// Parameters of [`methods::SIGNATURE_SUGGEST`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureSuggestParams {
    pub action: SignatureAction,
    /// The signature changed, deleted or used; none for a new one, or (with
    /// `default`) for no signature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
    /// With `save`: its name and text, as [`SignatureSaveParams`] takes them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    /// The person's own addresses that start new mail, replies and forwards
    /// with it from then on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub default_for: Vec<String>,
    /// The account of those addresses, when one is in more than one; for a
    /// new signature given to no address, the account it is suggested in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
}

/// Parameters of [`methods::SIGNATURE_SAVE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureSaveParams {
    /// The signature to change; none to add one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
    pub name: String,
    pub body: String,
    /// With formatting: its HTML, from which `body` is made (sanitised,
    /// pictures embedded as `data:`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
}

/// Names a signature: [`methods::SIGNATURE_REMOVE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureRef {
    pub id: i64,
}

/// Names an identity: [`methods::IDENTITY_REMOVE`], [`methods::IDENTITY_MAKE_DEFAULT`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentityRef {
    pub id: i64,
}

/// Parameters of [`methods::IDENTITY_SET_VOICE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentitySetVoiceParams {
    pub id: i64,
    /// At most 2,000 characters; kept while `on` is false.
    #[serde(default)]
    pub voice: String,
    pub on: bool,
}

/// Parameters of [`methods::VOICE_SUGGEST`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceSuggestParams {
    /// The address the voice is for: one of the person's own.
    pub address: String,
    /// Its account, when the address is in more than one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    pub text: String,
}

/// Who wrote a note.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteAuthor {
    Person,
    Agent,
}

/// A note about someone an account writes with (ADR-0020).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteView {
    pub id: i64,
    pub account_id: String,
    /// The person it is about, lower case.
    pub address: String,
    pub text: String,
    pub by: NoteAuthor,
    /// The message it was drawn from, when one was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_subject: Option<String>,
    /// Who sent that message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_address: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Parameters of [`methods::NOTE_LIST`]: one person, in one account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteListParams {
    pub account_id: String,
    pub address: String,
}

/// Result of [`methods::NOTE_LIST`]: oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteListResult {
    pub notes: Vec<NoteView>,
}

/// Parameters of [`methods::NOTE_ADD`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteAddParams {
    pub account_id: String,
    /// The person it is about.
    pub address: String,
    /// One fact, at most 500 characters.
    pub text: String,
    /// The message it was drawn from (an id from `message.list`), of the same account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_message: Option<i64>,
}

/// Result of [`methods::NOTE_ADD`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteAddResult {
    pub note: NoteView,
    /// For an agent's note: how to take it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<UndoInfo>,
}

/// Parameters of [`methods::NOTE_UPDATE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteUpdateParams {
    pub id: i64,
    pub text: String,
}

/// Names a note: [`methods::NOTE_REMOVE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteRef {
    pub id: i64,
}

/// Result of [`methods::NOTE_REMOVE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteRemoved {
    pub removed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<UndoInfo>,
}

/// Notes in all (Settings › Agents): [`methods::NOTE_SETTINGS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteSettings {
    /// Whether notes are kept, shown and given to agents; on by default.
    pub on: bool,
    pub notes: u32,
    /// How many people they are about.
    pub people: u32,
}

/// Parameters of [`methods::NOTE_SET_ENABLED`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteSetEnabledParams {
    pub on: bool,
}

/// Result of [`methods::NOTE_FORGET_ALL`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotesForgotten {
    pub forgotten: u32,
}

/// Parameters of [`methods::SERVER_STATUS`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerStatusParams {
    /// The account to ask about; otherwise every account (for an agent,
    /// every account open to it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
}

/// A change to messages, as the server is told of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServerChange {
    /// To another folder: archive, trash, move.
    Move,
    /// A Gmail label added.
    Label,
    /// Deleted for good, or a Gmail label removed.
    Delete,
    /// Read, unread, flagged or not.
    Flags,
}

/// A change made here that the server has not been told yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingChange {
    pub account_id: String,
    pub change: ServerChange,
    /// The messages it changes.
    pub message_ids: Vec<i64>,
    /// How many times it was tried.
    pub attempts: u32,
    /// Why the last try failed (the connection, most often); it is tried again.
    pub error: Option<String>,
    /// When it is tried next (ms since the epoch).
    pub retry_at: i64,
}

/// A change the server refused: it was dropped, and the messages show here
/// as they are on the server again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefusedChange {
    pub account_id: String,
    pub change: ServerChange,
    /// The messages it would have changed.
    pub message_ids: Vec<i64>,
    /// What the server said.
    pub reason: String,
    /// When (ms since the epoch).
    pub refused_at: i64,
}

/// The result of [`methods::SERVER_STATUS`]. Both empty: the server has
/// every change made here.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerStatusResult {
    /// Oldest first.
    pub waiting: Vec<WaitingChange>,
    /// Newest first; those since the service last started, the last 200 at most.
    pub refused: Vec<RefusedChange>,
}

/// Parameters of [`methods::MEMORY_GET`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryParams {
    /// The person.
    pub address: String,
    /// The account to look in; otherwise the first open to the asker where
    /// the person is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
}

/// What Regards knows that helps write to someone (ADR-0020): the person's
/// own guidance, and facts about the other person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryResult {
    pub account_id: String,
    /// How to write as the account's default address; none while off or empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    pub person: PersonMemory,
}

/// One person, as an agent is told of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonMemory {
    pub address: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Messages the account wrote to them.
    pub sent: u32,
    /// Messages they wrote to the account.
    pub received: u32,
    /// When either last wrote (Unix ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_at: Option<i64>,
    /// The latest 20, oldest first; none while notes are switched off.
    pub notes: Vec<NoteView>,
}

/// What an agent is given with a message, a conversation or a draft, as
/// its `context` (ADR-0020 §4): the person's voice for the address in play,
/// and the other people in it (at most 10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentContext {
    /// The person's own guidance for writing; none while off or empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    pub people: Vec<PersonMemory>,
}

/// A saved search (Spark's Smart Folder): opening it runs `query` again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSearchView {
    pub id: i64,
    pub name: String,
    /// What was typed, as [`SearchParams::query`].
    pub query: String,
    /// Only this account; `None`: every account.
    #[serde(default)]
    pub account_id: Option<String>,
    /// `#rrggbb`, or none.
    #[serde(default)]
    pub color: Option<String>,
}

/// Result of [`methods::SAVED_SEARCH_LIST`]: in the sidebar's order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSearchListResult {
    pub searches: Vec<SavedSearchView>,
}

/// Parameters of [`methods::SAVED_SEARCH_SAVE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSearchSaveParams {
    /// `None`: a new one, last in the order.
    #[serde(default)]
    pub id: Option<i64>,
    pub name: String,
    pub query: String,
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
}

/// Parameters of [`methods::SAVED_SEARCH_REMOVE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSearchRef {
    pub id: i64,
}

/// Parameters of [`methods::SAVED_SEARCH_REORDER`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSearchOrderParams {
    /// First to last; any left out keep their order after these.
    pub ids: Vec<i64>,
}

/// Parameters of [`methods::RULE_LIST`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleListParams {
    /// `None`: rules of every account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
}

/// A folder rule, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleView {
    pub id: i64,
    pub account_id: String,
    pub name: String,
    pub enabled: bool,
    pub match_mode: RuleMatchMode,
    pub conditions: Vec<RuleCondition>,
    /// `None` once its folder is gone (deleted, or renamed in webmail): the
    /// rule sorts nothing until another is chosen.
    pub target_mailbox_id: Option<i64>,
    pub mark_read: bool,
    pub position: i64,
    pub updated_at: i64,
}

/// Result of [`methods::RULE_LIST`]: in priority order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleListResult {
    pub rules: Vec<RuleView>,
}

/// Parameters of [`methods::RULE_SAVE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleSaveParams {
    /// `None`: a new rule, last in its account's order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
    pub account_id: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub match_mode: RuleMatchMode,
    pub conditions: Vec<RuleCondition>,
    pub target_mailbox_id: i64,
    #[serde(default)]
    pub mark_read: bool,
}

fn default_true() -> bool {
    true
}

/// Names a folder rule: [`methods::RULE_REMOVE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleRef {
    pub id: i64,
}

/// Parameters of [`methods::RULE_REORDER`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleReorderParams {
    pub account_id: String,
    /// First to last; any left out keep their order after these.
    pub ids: Vec<i64>,
}

/// Parameters of [`methods::RULE_RUN`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleRunParams {
    pub account_id: String,
    /// Run only this rule; `None` runs every enabled rule of the account in order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule_id: Option<i64>,
}

/// Result of [`methods::RULE_RUN`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleRunResult {
    /// Messages matched by a rule.
    pub matched: usize,
    /// Messages queued to move out of the inbox.
    pub moved: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<UndoInfo>,
}

/// A template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateView {
    pub id: i64,
    pub name: String,
    pub subject: String,
    /// The text; with `html`, its plain-text version.
    pub body: String,
    /// The formatted version, sanitised.
    #[serde(default)]
    pub html: Option<String>,
    #[serde(default)]
    pub to: Vec<Person>,
    #[serde(default)]
    pub cc: Vec<Person>,
    #[serde(default)]
    pub bcc: Vec<Person>,
    /// The files it keeps, as they were added.
    #[serde(default)]
    pub files: Vec<TemplateFile>,
    pub updated_at: i64,
}

/// Result of [`methods::TEMPLATE_LIST`]: by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateListResult {
    pub templates: Vec<TemplateView>,
}

/// Parameters of [`methods::TEMPLATE_SAVE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct TemplateSaveParams {
    /// The template to change; none to add one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
    pub name: String,
    #[serde(default)]
    pub subject: String,
    /// The text. Ignored when `html` is given: the daemon derives it.
    #[serde(default)]
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    #[serde(default)]
    pub to: Vec<Person>,
    #[serde(default)]
    pub cc: Vec<Person>,
    #[serde(default)]
    pub bcc: Vec<Person>,
    /// Keep this draft's files with it (saving a message as a template).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files_of_draft: Option<i64>,
    /// Files it keeps no longer (their ids).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove_files: Vec<i64>,
}

/// A file a template keeps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateFile {
    pub id: i64,
    pub name: String,
    pub mime: String,
    pub size: u64,
    /// An image in its text, not a file beside it.
    pub inline: bool,
}

/// Parameters of [`methods::DRAFT_USE_TEMPLATE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftUseTemplateParams {
    pub draft_id: i64,
    pub template_id: i64,
}

/// Names a template: [`methods::TEMPLATE_REMOVE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateRef {
    pub id: i64,
}

/// Parameters of [`methods::DRAFT_SET_FROM`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftSetFromParams {
    pub id: i64,
    pub identity_id: i64,
}

/// Parameters of [`methods::DRAFT_SEND`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftSendParams {
    pub id: i64,
    /// Seconds during which the send can be undone: 0 to 60, default 10 (ADR-0010 §4).
    #[serde(default)]
    pub undo_seconds: Option<u32>,
    /// Send later: when to send it, Unix time in milliseconds, in the future.
    /// It goes from this device, so the computer must be on then; if it was
    /// off or asleep and the time is more than an hour past, the message is
    /// held for the person instead (ADR-0011 §2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_at: Option<i64>,
    /// Remind me if nobody has replied by then (Unix ms), as [`methods::MESSAGE_REMIND`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remind_at: Option<i64>,
}

/// Parameters of [`methods::MESSAGE_UNSUBSCRIBE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsubscribeParams {
    pub id: i64,
    /// For an unsubscribe email: seconds it can be undone, as [`DraftSendParams`].
    #[serde(default)]
    pub undo_seconds: Option<u32>,
}

/// The result of [`methods::MESSAGE_UNSUBSCRIBE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UnsubscribeResult {
    /// The sender took the one-click request: nothing more to do.
    Done,
    /// An email asking to leave is in the Outbox, undoable as any send.
    Sent { queued: DraftSendResult },
    /// Open this page (always `https://`) in the browser to finish there.
    Web { url: String },
}

/// Result of [`methods::DRAFT_SEND`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftSendResult {
    pub outbox_id: i64,
    /// Until when [`methods::OUTBOX_UNDO`] stops it, Unix time in milliseconds.
    /// A scheduled message can be taken back until it goes.
    pub undo_until: i64,
    #[serde(default)]
    pub send_at: Option<i64>,
    /// Who sends it (plan §5.7); in 1.0 always this device.
    #[serde(default)]
    pub executor: Executor,
    /// It goes from this computer: with `send_at`, the computer must be on,
    /// with Regards running, at that time. Say so ("your computer must be on
    /// at 09:00", ADR-0019).
    #[serde(default)]
    pub needs_this_computer: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutboxState {
    /// Waiting: for its undo window, its time (send later), or to retry.
    Queued,
    /// Scheduled, but found well past its time (the computer was off or
    /// asleep): it waits for the person to send it, move it or take it back.
    Held,
    /// A remote executor holds it and sends it at its time, with this
    /// computer on or off (from 1.1).
    HandedOff,
    Sending,
    /// Sent, but the server kept refusing its copy for the Sent folder
    /// (`last_error` says why). The message is kept until the person tries
    /// again (`outbox.copy_again`) or lets it go (`outbox.dismiss`).
    CopyFailed,
    /// Not sent; something must change first.
    Failed,
    /// It may or may not have gone out; the user decides.
    Uncertain,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboxEntryView {
    pub id: i64,
    pub account_id: String,
    pub draft_id: Option<i64>,
    pub subject: String,
    pub recipients: Vec<Person>,
    pub state: OutboxState,
    pub undo_until: i64,
    /// Send later: when it is meant to go.
    #[serde(default)]
    pub send_at: Option<i64>,
    pub next_attempt_at: i64,
    pub attempts: u32,
    pub last_error: Option<String>,
    /// Who sends it; see [`DraftSendResult::executor`].
    #[serde(default)]
    pub executor: Executor,
    /// See [`DraftSendResult::needs_this_computer`].
    #[serde(default)]
    pub needs_this_computer: bool,
    /// Queued, and its account must be signed in again
    /// ([`AccountSummary::needs_sign_in`]): it goes as soon as that is done.
    #[serde(default)]
    pub waiting_for_sign_in: bool,
    /// An agent asked for it (ADR-0012): it goes after the account's undo
    /// window for agents, or the person approved it.
    #[serde(default)]
    pub by_agent: bool,
}

/// Result of [`methods::OUTBOX_LIST`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboxListResult {
    pub entries: Vec<OutboxEntryView>,
}

/// Names an outbox entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboxRef {
    pub id: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeKind {
    /// A snoozed message is back in the inbox.
    SnoozeEnded,
    /// Nobody replied by the reminder's time: the message is back in the inbox.
    ReminderDue,
    /// A scheduled message was found well past its time; it waits in the Outbox.
    SendHeld,
    /// A message could not be sent.
    SendFailed,
    /// A message may or may not have been sent.
    SendUncertain,
    /// A message went, but its copy could not be put in the Sent folder: it
    /// waits in the Outbox (`outbox_id`).
    CopyFailed,
    /// An agent asks something that waits for the person: the subject is
    /// what it asks ("Send “Plans” to Bob"), or the draft's subject.
    AgentAsks,
    /// An agent's message is on its way (`outbox_id`): it can be called
    /// back (`outbox.undo`) until its undo window is over.
    AgentSending,
    /// An agent asks for access to accounts ([`methods::ACCESS_ASK`]): `people`
    /// holds the app it runs in, as a name, if it named one; `subject`, the
    /// account it named, if any. About no account: `account_id` is `None`.
    AgentWantsAccess,
}

/// One notice: what happened, who (the sender, or the recipients) and the
/// subject. Never the message's text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoticeView {
    pub id: i64,
    /// `None` for [`NoticeKind::AgentWantsAccess`], about no account.
    pub account_id: Option<String>,
    pub kind: NoticeKind,
    /// The stored message it is about, if any.
    pub message_id: Option<i64>,
    /// The outbox entry it is about, if any.
    pub outbox_id: Option<i64>,
    pub people: Vec<Person>,
    pub subject: String,
    /// Unix ms.
    pub created_at: i64,
}

/// Result of [`methods::NOTICE_LIST`]: oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoticeListResult {
    pub notices: Vec<NoticeView>,
}

/// The result of [`methods::DRAFT_CHECK`]: nothing when it can go as it is.
/// `no_recipients` stops it; the others are for the person to confirm.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftCheckResult {
    pub checks: Vec<SendCheck>,
}

/// Parameters of [`methods::PEOPLE_SUGGEST`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeopleSuggestParams {
    /// What was typed: the start of an address or of a word of a name.
    /// Empty: those written with most.
    pub query: String,
    /// Only this account's people; every account's when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    /// 1 to 50; 8 when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// Parameters of [`methods::PEOPLE_FORGET`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeopleForgetParams {
    pub address: String,
    /// Forgotten by this account only; by every account when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
}

/// The result of [`methods::PEOPLE_FORGET`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeopleForgetResult {
    /// How many accounts knew them (0: nobody to forget).
    pub forgotten: u32,
}

/// The result of [`methods::PEOPLE_SUGGEST`]: best first (written to most,
/// lately; no-reply and blocked addresses left out).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeopleSuggestResult {
    pub people: Vec<SuggestedPerson>,
}

/// Someone suggested: a name and an address, like a [`Person`], and where
/// they come from. From the person's contacts (ADR-0022): `contact` is
/// true, with the book's name and their organization when the card has
/// them. Else from the mail the account had with them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SuggestedPerson {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    #[serde(default)]
    pub contact: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub book: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
}

/// Parameters of [`methods::CONTACTS_DISCOVER`]: an account, and the login
/// to try. `Debug` redacts the password.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContactsLoginParams {
    pub account_id: String,
    /// The server's address as the person typed it (`dav.example.org`, or a
    /// full URL); looked for from the account's address when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Omitted: the account's user name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// A password for the contacts server alone (an app password, say).
    /// Omitted: the one kept for it, else the account's mail password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<Secret>,
    /// Use the account's mail password, even if another was kept.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mail_password: bool,
}

/// A book found on a contacts server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundBook {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `false` for books the server makes itself (Nextcloud's "Recently
    /// contacted", its users): not offered at first.
    pub suggested: bool,
}

/// The result of [`methods::CONTACTS_DISCOVER`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactsDiscoverResult {
    /// Where the server answered.
    pub url: String,
    pub books: Vec<FoundBook>,
    /// The address's domain names this server, but it is elsewhere, and it
    /// was not asked anything yet: `books` is empty. Once the person agrees
    /// that their password goes there, ask again with `url`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirm: bool,
}

/// Parameters of [`methods::CONTACTS_CONNECT`]: the login, as for
/// [`methods::CONTACTS_DISCOVER`], and the books to use. `Debug` redacts the password.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContactsConnectParams {
    pub account_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<Secret>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mail_password: bool,
    /// The books to use, by address. Omitted: the suggested ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub books: Option<Vec<String>>,
}

/// Parameters of [`methods::CONTACTS_SET_BOOKS`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactsBooksParams {
    pub account_id: String,
    /// The books to use, by address; the others are not.
    pub books: Vec<String>,
}

/// Parameters of [`methods::CONTACTS_SYNC`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactsSyncParams {
    /// Omitted: every account's server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
}

/// An address book of a connected server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactsBook {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Synced and shown.
    pub used: bool,
    /// Its people (not groups) stored here.
    pub count: u32,
}

/// An account's contacts server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactsSource {
    pub account_id: String,
    pub url: String,
    pub username: String,
    /// Its own password is kept; else the account's mail password is used.
    pub own_password: bool,
    pub books: Vec<ContactsBook>,
    /// Unix ms of the last sync, whether it worked or not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sync_at: Option<i64>,
    /// What went wrong then, in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    /// The server refused the login: no more tries until it is entered again.
    pub needs_password: bool,
    /// Being synced now.
    pub syncing: bool,
}

/// The result of [`methods::CONTACTS_STATUS`]: in the order of the accounts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactsStatusResult {
    pub sources: Vec<ContactsSource>,
    /// Books imported from `.vcf` files, whether or not the account has a server.
    #[serde(default)]
    pub imported: Vec<ContactsImported>,
}

/// An address book imported from a `.vcf` file: used, never synced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactsImported {
    pub account_id: String,
    /// `file:` and the file's name: what [`methods::CONTACTS_REMOVE_IMPORT`] takes.
    pub url: String,
    /// The file's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Its people (not groups).
    pub count: u32,
    /// When, in Unix milliseconds.
    pub imported_at: i64,
}

/// Parameters of [`methods::CONTACTS_IMPORT`]: the file's full path, as the
/// person chose it in the system's dialog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactsImportParams {
    pub account_id: String,
    pub path: String,
}

/// The result of [`methods::CONTACTS_IMPORT`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactsImportResult {
    pub book: ContactsImported,
    /// Cards left out: unreadable, too large, or with neither a name nor an address.
    pub skipped: u32,
}

/// Parameters of [`methods::CONTACTS_REMOVE_IMPORT`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactsBookRef {
    pub account_id: String,
    pub url: String,
}

/// Parameters of [`methods::CONTACTS_LOOKUP`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactsLookupParams {
    pub address: String,
}

/// Parameters of [`methods::CONTACTS_SEARCH`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactsSearchParams {
    /// Words each starting a word of the name, nickname, organization or an
    /// address; accents and case aside. Empty: every contact, by name.
    pub query: String,
    /// Only the books of this account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    /// 1 to 200; 20 when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// A value and the label the card gave it (`work`, `home`, `cell` …).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelledValue {
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// A contact, read-only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactView {
    /// The account whose server it came from.
    pub account_id: String,
    /// The name of its address book.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub book: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nickname: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
    /// Their job title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Lower case, the preferred first.
    pub emails: Vec<LabelledValue>,
    pub phones: Vec<LabelledValue>,
    /// Postal addresses, each as one line.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<LabelledValue>,
    pub categories: Vec<String>,
    /// Ask [`methods::CONTACTS_PHOTOS`] for it.
    pub has_photo: bool,
}

/// The result of [`methods::CONTACTS_LOOKUP`] and [`methods::CONTACTS_SEARCH`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactsResult {
    pub contacts: Vec<ContactView>,
}

/// Parameters of [`methods::CONTACTS_PHOTOS`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactsPhotosParams {
    /// At most 100.
    pub addresses: Vec<String>,
}

/// A contact's photo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactPhoto {
    /// Lower case.
    pub address: String,
    /// `image/jpeg`, `image/png`, `image/gif` or `image/webp`.
    pub media_type: String,
    /// Base64.
    pub data: String,
}

/// The result of [`methods::CONTACTS_PHOTOS`]: the addresses that have one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactsPhotosResult {
    pub photos: Vec<ContactPhoto>,
    /// Those of the addresses asked that are a contact's, lower case, with
    /// or without a photo: the app tells someone known from someone not.
    #[serde(default)]
    pub known: Vec<String>,
}

/// Why a contacts server could not be used: `data.reason` of
/// [`codes::CONTACTS_FAILED`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContactsFailure {
    /// No server was found for the account: its address is needed.
    NotFound,
    /// The provider has no CardDAV server Regards can use (Microsoft, Proton …).
    NotOffered,
    /// Something other than a CardDAV server answered.
    NotCardDav,
    /// The server has no address books.
    NoBooks,
    /// Wrong user name or password, or none kept.
    AuthFailed,
    /// The server could not be reached.
    Connect,
    /// The server's certificate was not accepted.
    Tls,
    Timeout,
    /// The server answered with an error.
    Server,
}

/// Parameters of [`methods::CONNECTION_LOG_SET`], and the result of both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionLogSettings {
    /// Off by default.
    pub on: bool,
}

/// The result of [`methods::ACCOUNT_RESYNC`]: the mail is coming back, as
/// after adding the account (newest first, older in the background).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountResyncResult {
    /// Messages dropped from this device.
    pub dropped: u32,
}

/// The result of [`methods::AGENTS_SETTINGS`] and [`methods::AGENTS_SET_ENABLED`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentsSettings {
    /// On by default; each account is still closed to agents until opened.
    pub enabled: bool,
    /// Agents connected now (the CLI, MCP servers).
    pub connected: u32,
    /// The agent apps connected now, as they name themselves (`claude-code`, say), each once.
    #[serde(default)]
    pub apps: Vec<String>,
}

/// Parameters of [`methods::AGENTS_SET_ENABLED`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentsEnabledParams {
    pub enabled: bool,
}

/// The result of [`methods::AGENTS_DISCONNECT`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentsDisconnected {
    pub disconnected: u32,
}

/// Parameters of [`methods::DAEMON_ERASE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonEraseParams {
    /// Exactly [`DaemonEraseParams::CONFIRMATION`], so nothing erases by mistake.
    pub confirm: String,
}

impl DaemonEraseParams {
    pub const CONFIRMATION: &str = "erase everything";

    pub fn confirmed() -> Self {
        Self {
            confirm: Self::CONFIRMATION.to_owned(),
        }
    }
}

/// The result of [`methods::DAEMON_ERASE`]. The daemon stops right after.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonErased {
    /// Credentials removed from the system's credential store.
    pub credentials: u32,
}

/// How messages are shown, kept by the daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadingSettings {
    /// Links in messages lose their tracking parameters (`utm_…`, `fbclid`
    /// …) before they can be opened (ADR-0015 §4). On by default.
    pub clean_links: bool,
}

/// The result of [`methods::ASSISTANT_SETTINGS`] and
/// [`methods::ASSISTANT_SET_SETTINGS`]. The key never comes back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistantSettings {
    /// `None`: off (the default). Nothing is ever sent then.
    pub kind: Option<AssistantKind>,
    /// Where requests go: `https://api.anthropic.com`, or an OpenAI-compatible
    /// server's base (`https://…/v1`, `http://localhost:11434/v1`).
    pub base_url: Option<String>,
    pub model: Option<String>,
    /// A key is kept in the system's credential store.
    pub has_key: bool,
}

/// Parameters of [`methods::ASSISTANT_SET_SETTINGS`].
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AssistantSetSettingsParams {
    /// `None` turns the assistant off and forgets the key.
    pub kind: Option<AssistantKind>,
    /// The provider's own when omitted (Anthropic); needed otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// The provider's suggested model when omitted (Anthropic); needed otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// A new key. Omitted: the one kept stays. A server on this computer may need none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<Secret>,
}

/// Parameters of [`methods::ASSISTANT_PREVIEW`] and [`methods::ASSISTANT_RUN`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistantParams {
    /// A message of the conversation; a reply answers this one.
    pub message_id: i64,
    pub task: AssistantTask,
    /// A reply to everyone, not just the sender.
    #[serde(default)]
    pub all: bool,
}

/// The result of [`methods::ASSISTANT_PREVIEW`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistantPreview {
    /// Messages of the conversation that would be sent: the latest.
    pub messages: u32,
    /// Characters of their text, together.
    pub characters: u32,
    /// Messages left out because they look like they carry a sign-in or
    /// verification code.
    pub left_out: u32,
    /// The host that would get them (`api.anthropic.com`, `localhost` …).
    pub destination: String,
    pub model: String,
}

/// The result of [`methods::ASSISTANT_RUN`]: text written by a model, to
/// read and check, never followed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistantResult {
    /// The summary, or the reply's text.
    pub text: String,
    /// For a reply: the draft it was written into, above the signature and
    /// the quoted message, to review and send (or not).
    pub draft: Option<DraftView>,
}

/// A model server found on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalModelServer {
    /// The app whose usual port it answers on.
    pub app: LocalModelApp,
    /// Its base, as [`AssistantSetSettingsParams::base_url`] takes it:
    /// `http://localhost:11434/v1`.
    pub base_url: String,
    /// The models it lists, in its order; none when it has none yet.
    pub models: Vec<String>,
}

/// The result of [`methods::ASSISTANT_LOCAL_SERVERS`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistantLocalServers {
    pub servers: Vec<LocalModelServer>,
}

/// Why a check of the assistant failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssistantProblem {
    /// Nothing answered at the address: the server is not running, or is elsewhere.
    Unreachable,
    /// The key was refused, or one is needed.
    Key,
    /// The server answered, without this model or at another address.
    NotFound,
    /// The server is busy or over its limits.
    Busy,
    /// Anything else: `detail` says what.
    Other,
}

/// The result of [`methods::ASSISTANT_CHECK`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistantCheck {
    /// The host that was asked.
    pub destination: String,
    pub model: String,
    /// `None`: the model answered.
    pub problem: Option<AssistantProblem>,
    /// What went wrong, in words (English), to show beside the problem.
    pub detail: Option<String>,
}

/// Parameters of [`methods::PREFETCH_SET`], and the result of both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrefetchParams {
    /// The inboxes' messages of the last 30 days (up to 25 MB each) are
    /// downloaded ahead: they open at once, offline too, and their whole
    /// text is searchable.
    pub on: bool,
}

/// One new message to tell of: who, the subject and its Smart Inbox
/// section, so the app can tell of only what the person chose (People and
/// Priority, say). Never its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArrivalView {
    /// For [`methods::MAIL_ARRIVED_SHOWN`].
    pub id: i64,
    pub message_id: i64,
    pub account_id: String,
    pub from: Option<Person>,
    pub subject: String,
    /// `None` until sorted.
    pub section: Option<Section>,
    /// Unix ms.
    pub received_at: i64,
}

/// The result of [`methods::MAIL_ARRIVED`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArrivedResult {
    pub arrivals: Vec<ArrivalView>,
}

/// Parameters of [`methods::NOTICE_SHOWN`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoticeShownParams {
    pub up_to: i64,
}

/// Parameters of [`methods::OUTBOX_RESCHEDULE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboxRescheduleParams {
    pub id: i64,
    /// The new time, Unix ms in the future; none to send it now.
    #[serde(default)]
    pub send_at: Option<i64>,
}

/// Result of [`methods::OUTBOX_UNDO`]: the draft it came from, to reopen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboxUndoResult {
    pub draft_id: Option<i64>,
}

/// Parameters of [`methods::MESSAGE_HTML`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageHtmlParams {
    pub id: i64,
    /// Load remote images. They can tell the sender the message was opened.
    #[serde(default)]
    pub allow_remote: bool,
    /// When given, every web link becomes `<link_prefix><percent-encoded URL>`,
    /// so the frame's host can open it outside the app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_prefix: Option<String>,
}

/// Result of [`methods::MESSAGE_HTML`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageHtml {
    /// A complete, sanitised document. Show it only in a sandboxed frame with a strict CSP.
    pub html: String,
    pub blocked_remote: usize,
}

/// Result of [`methods::MESSAGE_SOURCE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageSource {
    /// The RFC 5322 text, as plain text: show it as text, never as HTML.
    /// Bytes that are not UTF-8 show as U+FFFD.
    pub text: String,
    /// Only the first [`MessageSource::MAX`] bytes are in `text`.
    pub truncated: bool,
    /// The whole message's size, in bytes.
    pub size: u64,
}

impl MessageSource {
    /// Bytes of a message's source given at most.
    pub const MAX: usize = 1024 * 1024;
}

/// One attachment: its place in [`MessageDetail::attachments`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentRef {
    pub message_id: i64,
    pub index: u32,
}

/// Result of [`methods::ATTACHMENT_PREVIEW`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AttachmentPreview {
    /// Show with an `<img>` only (an SVG then runs no script and loads nothing).
    Image {
        /// From the image's own bytes, not from what the sender declared.
        mime: String,
        /// Base64.
        data: String,
    },
    /// Show as text, never as HTML.
    Text { text: String, truncated: bool },
}

impl AttachmentPreview {
    /// Largest image shown, in bytes.
    pub const MAX_IMAGE: usize = 10 * 1024 * 1024;
    /// Bytes of text shown at most.
    pub const MAX_TEXT: usize = 1024 * 1024;
}

/// Parameters of [`methods::ATTACHMENT_SAVE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentSaveParams {
    pub message_id: i64,
    pub index: u32,
    /// Where to save it, chosen by the person: a file there is replaced.
    pub path: String,
}

/// Parameters of [`methods::ATTACHMENT_SAVE_ALL`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentSaveAllParams {
    pub message_id: i64,
    /// An existing folder, chosen by the person.
    pub folder: String,
}

/// The files written, by full path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentFiles {
    pub paths: Vec<String>,
}

/// Parameters of [`methods::MESSAGE_MARK_ALL_READ`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkAllReadParams {
    pub mailbox_id: i64,
    /// Only this Smart Inbox section's; the whole folder's when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<Section>,
}

/// Result of [`methods::MESSAGE_LIST`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageListResult {
    pub messages: Vec<MessageSummary>,
    /// Set when there may be older messages.
    pub next: Option<MessageCursor>,
}

/// `data` of [`codes::ACCOUNT_CHECK_FAILED`]: what failed, so the account
/// form can say what to change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountCheckDetails {
    pub reason: AccountCheckFailure,
    pub server: CheckedServer,
    /// The user names the server refused, in the order tried (empty for
    /// OAuth sign-in).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tried: Vec<String>,
}

/// Which of an account's servers turned the check down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckedServer {
    /// Receiving.
    Imap,
    /// Sending.
    Smtp,
}

/// Why an account check failed: [`AccountCheckDetails::reason`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountCheckFailure {
    /// The server could not be reached.
    Connect,
    /// The server's certificate was not accepted.
    Tls,
    /// The server offers no encryption Regards can use (older kinds only,
    /// such as TLS 1.2 with DHE key exchange).
    NoCommonEncryption,
    Timeout,
    /// Something other than an IMAP server answered (receiving only).
    NotImap,
    /// Wrong user name or password.
    AuthFailed,
    /// The server does not allow password sign-in.
    LoginDisabled,
    Protocol,
}

/// Pick the highest version both sides support.
pub fn negotiate(client_versions: &[u32]) -> Option<u32> {
    client_versions
        .iter()
        .copied()
        .filter(|v| PROTOCOL_VERSIONS.contains(v))
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn negotiation_picks_highest_common_version() {
        assert_eq!(negotiate(&[1]), Some(1));
        assert_eq!(negotiate(&[1, 99]), Some(1));
        assert_eq!(negotiate(&[99]), None);
        assert_eq!(negotiate(&[]), None);
    }

    #[test]
    fn request_omits_null_params() {
        let text = serde_json::to_string(&Request::new(7, methods::DAEMON_HEALTH, Value::Null)).unwrap();
        assert_eq!(text, r#"{"jsonrpc":"2.0","id":7,"method":"daemon.health"}"#);
    }

    #[test]
    fn server_messages_are_distinguished_by_id() {
        let response: ServerMessage =
            serde_json::from_value(json!({"jsonrpc": "2.0", "id": 1, "result": {"ok": true}})).unwrap();
        assert!(matches!(response, ServerMessage::Response(r) if r.id == Some(1)));

        let notification: ServerMessage =
            serde_json::from_value(json!({"jsonrpc": "2.0", "method": "changes", "params": {"revision": 3}})).unwrap();
        assert!(matches!(notification, ServerMessage::Notification(n) if n.method == "changes"));
    }

    #[test]
    fn client_kind_uses_snake_case() {
        assert_eq!(serde_json::to_value(ClientKind::Desktop).unwrap(), json!("desktop"));
        assert_eq!(serde_json::to_value(Principal::Agent).unwrap(), json!("agent"));
    }
}

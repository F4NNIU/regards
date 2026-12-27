//! Messages: one row per message per mailbox (IMAP mailbox and UID).

use crate::StoreError;
use regards_core::headers::{Headers, Person};
use regards_core::smart::Section;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageFlags {
    pub seen: bool,
    pub answered: bool,
    pub flagged: bool,
    pub draft: bool,
    pub deleted: bool,
    pub keywords: Vec<String>,
}

/// A message fetched from the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewMessage {
    pub uid: u32,
    pub modseq: Option<u64>,
    pub flags: MessageFlags,
    /// INTERNALDATE, Unix time in milliseconds.
    pub received_at: Option<i64>,
    pub size: Option<u32>,
    pub headers: Headers,
}

/// New flags for a stored message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlagChange {
    pub uid: u32,
    pub modseq: Option<u64>,
    pub flags: MessageFlags,
}

/// A stored message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub id: i64,
    pub mailbox_id: i64,
    pub uid: u32,
    pub modseq: Option<u64>,
    pub flags: MessageFlags,
    pub received_at: i64,
    pub size: Option<u32>,
    pub sent_at: Option<i64>,
    pub subject: String,
    pub from: Option<Person>,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    pub message_id: Option<String>,
    /// Hash of the downloaded source in `blobs/`, once it has been fetched.
    pub blob_hash: Option<String>,
    /// The folder this message is being moved to, until the server has done it.
    pub moving_to: Option<i64>,
    /// Its conversation (ADR-0009 §5); `None` until threaded.
    pub thread_id: Option<i64>,
    /// Its Smart Inbox section; `None` until sorted.
    pub section: Option<Section>,
    /// It has attached files; `None` until its structure is known.
    pub has_attachments: Option<bool>,
    /// The start of its text, whitespace collapsed; `None` until fetched.
    pub preview: Option<String>,
    /// Its place in the list it was read from: `received_at`, except in the
    /// inbox for what came back to it (a snooze that ended, a reminder).
    pub listed_at: i64,
}

/// Where a page of a message list ends: list strictly older messages next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    pub received_at: i64,
    pub id: i64,
}

/// Insert messages, or replace them if a row for the same UID exists.
pub fn upsert(tx: &Transaction<'_>, mailbox_id: i64, messages: &[NewMessage]) -> Result<usize, StoreError> {
    let account_id: String = tx.query_row("SELECT account_id FROM mailboxes WHERE id = ?1", [mailbox_id], |r| {
        r.get(0)
    })?;
    let mut statement = tx.prepare_cached(
        "INSERT INTO messages (mailbox_id, uid, modseq, seen, answered, flagged, draft, deleted, keywords, \
         received_at, size, sent_at, subject, from_name, from_address, to_json, cc_json, message_id_header, \
         in_reply_to, references_ids, traits) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21) \
         ON CONFLICT (mailbox_id, uid) DO UPDATE SET modseq = excluded.modseq, seen = excluded.seen, \
         answered = excluded.answered, flagged = excluded.flagged, draft = excluded.draft, \
         deleted = excluded.deleted, keywords = excluded.keywords, received_at = excluded.received_at, \
         size = excluded.size, sent_at = excluded.sent_at, subject = excluded.subject, \
         from_name = excluded.from_name, from_address = excluded.from_address, to_json = excluded.to_json, \
         cc_json = excluded.cc_json, message_id_header = excluded.message_id_header, \
         in_reply_to = excluded.in_reply_to, references_ids = excluded.references_ids, traits = excluded.traits \
         RETURNING id",
    )?;
    let own = crate::smart::own_addresses(tx, &account_id)?;
    // Messages moved here without a new UID wait here for this sync (`complete_move`).
    let awaited: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM messages WHERE moving_to = ?1 AND awaits_target = 1)",
        [mailbox_id],
        |r| r.get(0),
    )?;
    let mut arrived = tx
        .prepare_cached("DELETE FROM messages WHERE moving_to = ?1 AND awaits_target = 1 AND message_id_header = ?2")?;
    for message in messages {
        let headers = &message.headers;
        let received_at = message.received_at.or(headers.date).unwrap_or(0);
        let row: i64 = statement.query_row(
            params![
                mailbox_id,
                message.uid,
                message.modseq.map(|m| m as i64),
                message.flags.seen,
                message.flags.answered,
                message.flags.flagged,
                message.flags.draft,
                message.flags.deleted,
                json(&message.flags.keywords),
                received_at,
                message.size,
                headers.date,
                headers.subject,
                headers.from.as_ref().and_then(|p| p.name.clone()),
                headers.from.as_ref().and_then(|p| p.address.clone()),
                json(&headers.to),
                json(&headers.cc),
                headers.message_id,
                json(&headers.in_reply_to),
                json(&headers.references),
                headers.traits,
            ],
            |r| r.get(0),
        )?;
        let mut references = headers.in_reply_to.clone();
        references.extend(headers.references.iter().cloned());
        crate::threads::assign(tx, &account_id, row, headers.message_id.as_deref(), &references)?;
        if let Some(message_id) = headers.message_id.as_deref() {
            crate::labels::synced(tx, mailbox_id, message_id)?;
            if awaited {
                arrived.execute(params![mailbox_id, message_id])?;
            }
        }
        // Mail from the account itself: everyone it went to is someone it writes to.
        let from = headers.from.as_ref().and_then(|p| p.address.as_deref());
        if from.is_some_and(|address| own.iter().any(|mine| mine.eq_ignore_ascii_case(address))) {
            let recipients: Vec<String> = headers
                .to
                .iter()
                .chain(&headers.cc)
                .filter_map(|p| p.address.clone())
                .collect();
            crate::smart::note_written_to(tx, &account_id, &recipients, received_at)?;
        }
        crate::smart::reclassify(tx, &account_id, &own, row)?;
    }
    Ok(messages.len())
}

/// Apply flag changes; returns how many stored messages actually changed.
pub fn apply_flags(tx: &Transaction<'_>, mailbox_id: i64, changes: &[FlagChange]) -> Result<usize, StoreError> {
    let mut statement = tx.prepare_cached(
        "UPDATE messages SET seen = ?3, answered = ?4, flagged = ?5, draft = ?6, deleted = ?7, keywords = ?8, \
         modseq = COALESCE(?9, modseq) \
         WHERE mailbox_id = ?1 AND uid = ?2 AND (seen, answered, flagged, draft, deleted, keywords) \
         IS NOT (?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    let mut changed = 0;
    for change in changes {
        changed += statement.execute(params![
            mailbox_id,
            change.uid,
            change.flags.seen,
            change.flags.answered,
            change.flags.flagged,
            change.flags.draft,
            change.flags.deleted,
            json(&change.flags.keywords),
            change.modseq.map(|m| m as i64),
        ])?;
    }
    Ok(changed)
}

/// The unread messages filed in a folder (not those on their way out of
/// it), of one Smart Inbox section if asked: for "Mark all as read".
pub fn unread_in(conn: &Connection, mailbox_id: i64, section: Option<Section>) -> Result<Vec<i64>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT id FROM messages WHERE mailbox_id = ?1 AND seen = 0 AND deleted = 0 AND moving_to IS NULL \
         AND (?2 IS NULL OR section = ?2) ORDER BY uid",
    )?;
    let ids = statement
        .query_map(params![mailbox_id, section.map(Section::as_str)], |row| row.get(0))?
        .collect::<Result<Vec<i64>, _>>()?;
    Ok(ids)
}

/// Unread messages per folder of an account, by folder id, where it shows
/// (a message being moved counts in its target). The inbox leaves out what
/// is set aside or snoozed, as it does in its list ([`inbox_sql`]).
pub fn unread_counts(
    conn: &Connection,
    account_id: &str,
    inbox_id: Option<i64>,
) -> Result<std::collections::HashMap<i64, u32>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT COALESCE(m.moving_to, m.mailbox_id) AS shown, COUNT(*) FROM messages m \
         WHERE m.seen = 0 AND m.deleted = 0 AND m.mailbox_id IN (SELECT id FROM mailboxes WHERE account_id = ?1) \
         AND NOT (COALESCE(m.moving_to, m.mailbox_id) IS ?2 AND EXISTS (SELECT 1 FROM marks k \
             WHERE k.account_id = ?1 AND k.message_id = m.message_id_header \
             AND (k.aside_at IS NOT NULL OR k.snoozed_until IS NOT NULL))) \
         GROUP BY shown",
    )?;
    let rows = statement.query_map(params![account_id, inbox_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Drafts on the server that were not written here (on another device, in
/// webmail): messages in Drafts folders that are no draft's copy, newest
/// first; of one account, or of all.
pub fn drafts_elsewhere(conn: &Connection, account_id: Option<&str>) -> Result<Vec<Message>, StoreError> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM messages WHERE deleted = 0 AND moving_to IS NULL AND mailbox_id IN ( \
             SELECT id FROM mailboxes WHERE role = 'drafts' AND (?1 IS NULL OR account_id = ?1)) \
         AND NOT EXISTS (SELECT 1 FROM drafts d WHERE d.server_mailbox_id = messages.mailbox_id \
             AND d.server_uid = messages.uid) \
         AND NOT EXISTS (SELECT 1 FROM drafts d JOIN mailboxes b ON b.id = messages.mailbox_id \
             WHERE d.account_id = b.account_id AND d.server_message_id = messages.message_id_header) \
         ORDER BY received_at DESC, id DESC LIMIT 200"
    ))?;
    let rows = statement.query_map([account_id], from_row)?;
    rows.map(|row| row?).collect()
}

/// A file a message carries, as its structure describes it (migration 38).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileShape {
    /// Decoded and cleaned; `None` when unnamed.
    pub name: Option<String>,
    /// `type/subtype`, lowercase.
    pub mime: String,
    /// A calendar part's method (`request`, `reply`, `cancel`…), lowercase.
    pub method: Option<String>,
}

/// What a list row shows beyond the headers: whether the message carries
/// files, and the start of its text. The files themselves are kept for
/// search (`filename:`, `has:pdf`).
pub fn set_details(
    tx: &Transaction<'_>,
    mailbox_id: i64,
    uid: u32,
    has_attachments: bool,
    preview: Option<&str>,
    files: &[FileShape],
) -> Result<(), StoreError> {
    let id: Option<i64> = tx
        .prepare_cached(
            "UPDATE messages SET has_attachments = ?3, preview = ?4, files_read = 1, preview_stale = NULL \
             WHERE mailbox_id = ?1 AND uid = ?2 RETURNING id",
        )?
        .query_row(params![mailbox_id, uid, has_attachments, preview], |r| r.get(0))
        .optional()?;
    let Some(id) = id else { return Ok(()) };
    tx.prepare_cached("DELETE FROM message_files WHERE message_id = ?1")?
        .execute([id])?;
    let mut insert =
        tx.prepare_cached("INSERT INTO message_files (message_id, name, mime, method) VALUES (?1, ?2, ?3, ?4)")?;
    for file in files {
        insert.execute(params![id, file.name, file.mime, file.method])?;
    }
    Ok(())
}

/// Messages of a folder whose details were not fetched yet, newest first;
/// those carrying files read before files were listed (migration 38); and
/// those whose preview showed Markdown marks (migration 59).
pub fn details_unknown(conn: &Connection, mailbox_id: i64, limit: u32) -> Result<Vec<u32>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT uid FROM messages WHERE mailbox_id = ?1 \
         AND (has_attachments IS NULL OR (has_attachments = 1 AND files_read IS NULL) OR preview_stale = 1) \
         ORDER BY uid DESC LIMIT ?2",
    )?;
    let rows = statement.query_map(params![mailbox_id, limit], |row| row.get(0))?;
    Ok(rows.collect::<Result<Vec<u32>, _>>()?)
}

/// How many messages each conversation has (one per Message-ID, not deleted).
pub fn thread_sizes(conn: &Connection, threads: &[i64]) -> Result<std::collections::HashMap<i64, u32>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT COUNT(DISTINCT COALESCE(message_id_header, '#' || id)) FROM messages \
         WHERE thread_id = ?1 AND deleted = 0",
    )?;
    let mut sizes = std::collections::HashMap::new();
    for thread in threads {
        sizes.insert(*thread, statement.query_row([thread], |row| row.get(0))?);
    }
    Ok(sizes)
}

/// UIDs stored for a mailbox, ascending.
pub fn uids(conn: &Connection, mailbox_id: i64) -> Result<Vec<u32>, StoreError> {
    let mut statement = conn.prepare_cached("SELECT uid FROM messages WHERE mailbox_id = ?1 ORDER BY uid")?;
    let uids = statement
        .query_map([mailbox_id], |row| row.get(0))?
        .collect::<Result<Vec<u32>, _>>()?;
    Ok(uids)
}

/// Of `uids`, those `mailbox_id` has no row for yet, ascending: what an
/// [`upsert`] of them would add rather than update.
pub fn not_stored(conn: &Connection, mailbox_id: i64, uids: &[u32]) -> Result<Vec<u32>, StoreError> {
    if uids.is_empty() {
        return Ok(Vec::new());
    }
    let mut statement = conn.prepare_cached(
        "SELECT DISTINCT j.value FROM json_each(?2) j WHERE NOT EXISTS \
         (SELECT 1 FROM messages m WHERE m.mailbox_id = ?1 AND m.uid = j.value) ORDER BY j.value",
    )?;
    let uids = serde_json::to_string(uids).expect("numbers always serialize");
    let absent = statement
        .query_map(params![mailbox_id, uids], |row| row.get(0))?
        .collect::<Result<Vec<u32>, _>>()?;
    Ok(absent)
}

/// UIDs of what a mailbox shows: not deleted, not on its way out. Ascending.
pub fn shown_uids(conn: &Connection, mailbox_id: i64) -> Result<Vec<u32>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT uid FROM messages WHERE mailbox_id = ?1 AND deleted = 0 AND moving_to IS NULL ORDER BY uid",
    )?;
    let uids = statement
        .query_map([mailbox_id], |row| row.get(0))?
        .collect::<Result<Vec<u32>, _>>()?;
    Ok(uids)
}

/// Remove the given UIDs; returns how many were removed. A message the
/// server moved away, waiting for its target's sync ([`complete_move`]),
/// stays: its UID is gone from this folder because it is elsewhere now.
pub fn delete_uids(tx: &Transaction<'_>, mailbox_id: i64, uids: &[u32]) -> Result<usize, StoreError> {
    let mut statement =
        tx.prepare_cached("DELETE FROM messages WHERE mailbox_id = ?1 AND uid = ?2 AND awaits_target = 0")?;
    let mut removed = 0;
    for uid in uids {
        removed += statement.execute(params![mailbox_id, uid])?;
    }
    Ok(removed)
}

/// Mark `uids` of `mailbox_id` as being moved to `target` (or no longer, with `None`).
pub fn set_moving_to(
    tx: &Transaction<'_>,
    mailbox_id: i64,
    uids: &[u32],
    target: Option<i64>,
) -> Result<(), StoreError> {
    let mut statement = tx.prepare_cached("UPDATE messages SET moving_to = ?3 WHERE mailbox_id = ?1 AND uid = ?2")?;
    for uid in uids {
        statement.execute(params![mailbox_id, uid, target])?;
    }
    Ok(())
}

/// The server moved `uids` from `source` to `target`. With the new UIDs
/// (COPYUID) the rows move in place and keep their ids, so undo still finds
/// them. Without, the server has not said where they are now: each stays
/// shown in `target`, waiting, until the target's sync brings it ([`upsert`],
/// by its Message-ID). A slow or missed sync then leaves it shown where it
/// was put, not lost (#353). One the target already has, or without a
/// Message-ID to find it by, is removed, and the next sync of `target`
/// brings it.
pub fn complete_move(
    tx: &Transaction<'_>,
    source: i64,
    target: i64,
    uids: &[u32],
    new_uids: Option<&[(u32, u32)]>,
) -> Result<(), StoreError> {
    if let Some(pairs) = new_uids {
        let mut statement = tx.prepare_cached(
            "UPDATE OR IGNORE messages SET mailbox_id = ?2, uid = ?4, moving_to = NULL \n             WHERE mailbox_id = ?1 AND uid = ?3 AND moving_to = ?2",
        )?;
        for (old, new) in pairs {
            statement.execute(params![source, target, old, new])?;
        }
    }
    // Whatever did not move in place (no COPYUID, or a sync already fetched it there).
    let mut gone = tx.prepare_cached(
        "DELETE FROM messages WHERE mailbox_id = ?1 AND uid = ?2 AND moving_to = ?3 \
         AND (message_id_header IS NULL OR EXISTS (SELECT 1 FROM messages t \
         WHERE t.mailbox_id = ?3 AND t.message_id_header = messages.message_id_header AND t.moving_to IS NULL))",
    )?;
    let mut waiting = tx.prepare_cached(
        "UPDATE messages SET awaits_target = 1 WHERE mailbox_id = ?1 AND uid = ?2 AND moving_to = ?3",
    )?;
    for uid in uids {
        gone.execute(params![source, uid, target])?;
        waiting.execute(params![source, uid, target])?;
    }
    Ok(())
}

/// Whether message `id` was moved by the server without a new UID and waits
/// for its target's sync ([`complete_move`]): there is nothing left of it in
/// its folder to act on.
pub fn awaits_target(conn: &Connection, id: i64) -> Result<bool, StoreError> {
    let waits = conn
        .query_row("SELECT awaits_target FROM messages WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(waits == Some(1))
}

/// The Message-IDs of the messages moved to `mailbox_id` without a new UID
/// that still wait for its sync ([`complete_move`]): what that sync looks
/// for, since the server may never count them as new there (#353).
pub fn awaited_in(conn: &Connection, mailbox_id: i64) -> Result<Vec<String>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT DISTINCT message_id_header FROM messages \
         WHERE moving_to = ?1 AND awaits_target = 1 AND message_id_header IS NOT NULL",
    )?;
    let ids = statement
        .query_map([mailbox_id], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    Ok(ids)
}

/// Remove every message of a mailbox, for example after a UIDVALIDITY change.
pub fn clear(tx: &Transaction<'_>, mailbox_id: i64) -> Result<usize, StoreError> {
    Ok(tx.execute("DELETE FROM messages WHERE mailbox_id = ?1", [mailbox_id])?)
}

/// The columns [`from_row`] reads, in its order.
const COLUMNS: &str = "id, mailbox_id, uid, modseq, seen, answered, flagged, draft, deleted, keywords, \
    received_at, size, sent_at, subject, from_name, from_address, to_json, cc_json, message_id_header, blob_hash, moving_to, thread_id, \
    section, has_attachments, preview";
/// How many [`COLUMNS`] there are: what a query selects after them starts here.
pub(crate) const COLUMN_COUNT: usize = 25;

/// [`COLUMNS`] of the table aliased `alias`.
pub(crate) fn columns(alias: &str) -> String {
    COLUMNS
        .split(',')
        .map(|column| format!("{alias}.{}", column.trim()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Record where the downloaded source of message `id` is stored.
/// Inbox messages received since `since` (Unix ms), not downloaded yet and
/// at most `max_size` bytes, newest first: (id, account) to download ahead.
pub fn to_prefetch(conn: &Connection, since: i64, max_size: i64, limit: u32) -> Result<Vec<(i64, String)>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT m.id, b.account_id FROM messages m JOIN mailboxes b ON b.id = m.mailbox_id \
         WHERE b.role = 'inbox' AND m.blob_hash IS NULL AND m.deleted = 0 AND m.moving_to IS NULL \
         AND m.received_at >= ?1 AND COALESCE(m.size, 0) <= ?2 \
         ORDER BY m.received_at DESC, m.id DESC LIMIT ?3",
    )?;
    let rows = statement.query_map(params![since, max_size, limit], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn set_blob(tx: &Transaction<'_>, id: i64, hash: &str) -> Result<(), StoreError> {
    tx.execute("UPDATE messages SET blob_hash = ?2 WHERE id = ?1", params![id, hash])?;
    Ok(())
}

/// Listed only when it is the newest message of its conversation in the
/// folder (?1): a conversation is one row, as in Spark. One on its way into
/// the folder counts as there. With `seen`, only newer messages of that kind
/// count, so an unread page shows a conversation's newest unread message.
/// Each look walks `messages_by_thread`.
fn newest_in_folder(seen: Option<bool>) -> String {
    let seen = match seen {
        Some(true) => " AND n.seen = 1",
        Some(false) => " AND n.seen = 0",
        None => "",
    };
    format!(
        "(messages.thread_id IS NULL OR NOT EXISTS (SELECT 1 FROM messages n \
         WHERE n.thread_id = messages.thread_id AND n.deleted = 0{seen} \
         AND COALESCE(n.moving_to, n.mailbox_id) = ?1 \
         AND (n.received_at, n.id) > (messages.received_at, messages.id)))"
    )
}

/// How a conversation's row in a folder looks, from all its messages there:
/// read only when all are, with files when any has some.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ConversationState {
    pub seen: bool,
    pub has_attachments: bool,
}

/// [`ConversationState`] of each of `threads` in folder `mailbox_id` (one
/// on its way into it counts as there; deleted ones do not), by thread.
pub fn conversation_states(
    conn: &Connection,
    mailbox_id: i64,
    threads: &[i64],
) -> Result<std::collections::HashMap<i64, ConversationState>, StoreError> {
    let threads = serde_json::to_string(threads).expect("numbers always serialize");
    let mut statement = conn.prepare_cached(
        "SELECT thread_id, MIN(seen), MAX(COALESCE(has_attachments, 0)) FROM messages \
         WHERE thread_id IN (SELECT value FROM json_each(?2)) AND deleted = 0 \
         AND COALESCE(moving_to, mailbox_id) = ?1 GROUP BY thread_id",
    )?;
    let rows = statement.query_map(params![mailbox_id, threads], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            ConversationState {
                seen: row.get(1)?,
                has_attachments: row.get(2)?,
            },
        ))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The page query of [`list`]. A message being moved shows in its target
/// folder at once; one marked deleted (being deleted for good, or by another
/// client) is not shown; a conversation shows as its newest message
/// ([`newest_in_folder`]). The two halves, the folder's own messages and
/// those on their way into it, are separate so that each walks its own
/// index: with an OR, a 100k-message folder took 55 ms per page instead of
/// well under 1.
fn list_sql() -> String {
    list_sql_where("")
}

/// [`list_sql`], each half with `extra` conditions on `messages`, and a
/// conversation as its newest message ([`newest_in_folder`]).
fn list_sql_where(extra: &str) -> String {
    let newest = newest_in_folder(None);
    format!(
        "SELECT * FROM (SELECT {COLUMNS} FROM messages \
             WHERE mailbox_id = ?1 AND moving_to IS NULL AND deleted = 0 AND (received_at, id) < (?2, ?3) {extra} \
             AND {newest} ORDER BY received_at DESC, id DESC LIMIT ?4) \
         UNION ALL \
         SELECT * FROM (SELECT {COLUMNS} FROM messages \
             WHERE moving_to = ?1 AND deleted = 0 AND (received_at, id) < (?2, ?3) {extra} \
             AND {newest} ORDER BY received_at DESC, id DESC LIMIT ?4) \
         ORDER BY received_at DESC, id DESC LIMIT ?4"
    )
}

/// A page of what was filed as Done in `done` (an account's Archive, or its
/// All Mail), for the inbox's "Show Done", newest first and older than
/// `before`. With `inbox`, copies that are in the inbox too are left out:
/// All Mail holds those as well. As [`list`] otherwise.
pub fn done_page(
    conn: &Connection,
    done: i64,
    inbox: Option<i64>,
    limit: u32,
    before: Option<Cursor>,
) -> Result<Vec<Message>, StoreError> {
    let (received_at, id) = before.map_or((i64::MAX, i64::MAX), |c| (c.received_at, c.id));
    let rows = match inbox {
        None => conn
            .prepare_cached(&list_sql())?
            .query_map(params![done, received_at, id, limit], from_row)?
            .map(|row| row?)
            .collect::<Result<Vec<_>, _>>()?,
        Some(inbox) => conn
            .prepare_cached(&list_sql_where(
                "AND (messages.message_id_header IS NULL OR NOT EXISTS (SELECT 1 FROM messages i \
                 WHERE i.message_id_header = messages.message_id_header AND i.deleted = 0 \
                 AND COALESCE(i.moving_to, i.mailbox_id) = ?5))",
            ))?
            .query_map(params![done, received_at, id, limit, inbox], from_row)?
            .map(|row| row?)
            .collect::<Result<Vec<_>, _>>()?,
    };
    Ok(rows)
}

/// The inbox's page query: [`list_sql`] without what account ?5 has set
/// aside or snoozed, and with what came back to the inbox (a snooze that
/// ended, a reminder come due) listed by when it came back, so it is on top.
/// A reminder shows its message from wherever it is filed (Sent, usually).
/// Rows end with `listed_at`, the time they are listed by.
///
/// A snoozed message is out until the scheduler wakes it, not until its
/// time: waking marks it unread in the same write (ADR-0011 §3), so it never
/// shows here still read, as it did between its time and the scheduler's turn.
/// Reminders already come due that way (`reminded_at`).
///
/// The third half walks the marks of what came back, newest first; a copy in
/// the inbox is preferred over one elsewhere, and copies on their way out are
/// left out.
///
/// With `section`, only that Smart Inbox section (?6): the first half then
/// walks `messages_by_section`.
fn inbox_sql(sections: &Sections<'_>) -> String {
    // Listed by its own time: not parked, and not come back since it arrived.
    const PLAIN: &str = "NOT EXISTS (SELECT 1 FROM marks k WHERE k.account_id = ?5 \
        AND k.message_id = messages.message_id_header AND (k.aside_at IS NOT NULL OR k.snoozed_until IS NOT NULL \
        OR k.reminded_at IS NOT NULL OR k.surfaced_at > messages.received_at))";
    // Sections from ?6 on: those shown, then the one left out.
    let mut only = String::new();
    if !sections.only.is_empty() {
        let places: Vec<String> = (0..sections.only.len()).map(|i| format!("?{}", 6 + i)).collect();
        only = format!("AND messages.section IN ({})", places.join(", "));
    }
    if sections.except.is_some() {
        only.push_str(&format!(" AND messages.section IS NOT ?{}", 6 + sections.only.len()));
    }
    // A literal, so that unread pages can use the `messages_unseen` index.
    match sections.seen {
        Some(true) => only.push_str(" AND messages.seen = 1"),
        Some(false) => only.push_str(" AND messages.seen = 0"),
        None => {}
    }
    // One row per conversation: also when its newest is parked, so a snoozed
    // or set-aside conversation leaves the inbox whole.
    let newest = newest_in_folder(sections.seen);
    format!(
        "SELECT * FROM (SELECT {COLUMNS}, received_at AS listed_at FROM messages \
             WHERE mailbox_id = ?1 AND moving_to IS NULL AND deleted = 0 AND (received_at, id) < (?2, ?3) {only} \
             AND {PLAIN} AND {newest} ORDER BY received_at DESC, id DESC LIMIT ?4) \
         UNION ALL \
         SELECT * FROM (SELECT {COLUMNS}, received_at AS listed_at FROM messages \
             WHERE moving_to = ?1 AND deleted = 0 AND (received_at, id) < (?2, ?3) {only} \
             AND {PLAIN} AND {newest} ORDER BY received_at DESC, id DESC LIMIT ?4) \
         UNION ALL \
         SELECT * FROM (SELECT {COLUMNS}, k.surfaced_at AS listed_at FROM marks k \
             JOIN messages ON messages.id = ( \
                 SELECT m.id FROM messages m JOIN mailboxes b ON b.id = m.mailbox_id \
                 WHERE b.account_id = k.account_id AND m.message_id_header = k.message_id AND m.deleted = 0 \
                 AND (m.moving_to IS NULL OR m.moving_to = ?1) \
                 AND (COALESCE(m.moving_to, m.mailbox_id) = ?1 OR k.reminded_at IS NOT NULL) \
                 ORDER BY COALESCE(m.moving_to, m.mailbox_id) = ?1 DESC, m.id LIMIT 1) \
             WHERE k.account_id = ?5 AND k.surfaced_at IS NOT NULL AND k.aside_at IS NULL \
             AND k.snoozed_until IS NULL \
             AND (k.reminded_at IS NOT NULL OR k.surfaced_at > messages.received_at) \
             AND (k.surfaced_at, messages.id) < (?2, ?3) {only} \
             ORDER BY k.surfaced_at DESC, messages.id DESC LIMIT ?4) \
         ORDER BY listed_at DESC, id DESC LIMIT ?4"
    )
}

/// A page of a mailbox's messages, newest first, older than `before` if given.
pub fn list(
    conn: &Connection,
    mailbox_id: i64,
    limit: u32,
    before: Option<Cursor>,
) -> Result<Vec<Message>, StoreError> {
    list_without_parked(conn, mailbox_id, limit, before, None)
}

/// [`list`], as the inbox of the account `parked` is shown: without what is
/// set aside or snoozed, and with what came back on top ([`inbox_sql`]).
/// Each message's `listed_at` is its place in the list, and the cursor's
/// `received_at` is the last one's `listed_at`.
pub fn list_without_parked(
    conn: &Connection,
    mailbox_id: i64,
    limit: u32,
    before: Option<Cursor>,
    parked: Option<&str>,
) -> Result<Vec<Message>, StoreError> {
    let Some(account) = parked else {
        let (received_at, id) = before.map_or((i64::MAX, i64::MAX), |c| (c.received_at, c.id));
        let messages = conn
            .prepare_cached(&list_sql())?
            .query_map(params![mailbox_id, received_at, id, limit], from_row)?
            .map(|row| row?)
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(messages);
    };
    inbox_page(conn, mailbox_id, limit, before, account, &Sections::default())
}

/// A page of an inbox, as [`list_without_parked`] shows it, of one Smart
/// Inbox section or all.
pub fn inbox_page(
    conn: &Connection,
    mailbox_id: i64,
    limit: u32,
    before: Option<Cursor>,
    account: &str,
    sections: &Sections<'_>,
) -> Result<Vec<Message>, StoreError> {
    use rusqlite::types::Value;
    let (received_at, id) = before.map_or((i64::MAX, i64::MAX), |c| (c.received_at, c.id));
    let listed = |row: &Row<'_>| {
        let listed_at: i64 = row.get(LISTED_AT)?;
        Ok(from_row(row)?.map(|message| Message { listed_at, ..message }))
    };
    let mut values: Vec<Value> = vec![
        mailbox_id.into(),
        received_at.into(),
        id.into(),
        i64::from(limit).into(),
        account.to_owned().into(),
    ];
    values.extend(sections.only.iter().map(|s| Value::from(s.as_str().to_owned())));
    values.extend(sections.except.map(|s| Value::from(s.as_str().to_owned())));
    let mut statement = conn.prepare_cached(&inbox_sql(sections))?;
    let rows = statement.query_map(rusqlite::params_from_iter(values), listed)?;
    rows.map(|row| row?).collect()
}

/// Which Smart Inbox sections an inbox page shows: those in `only` (all
/// when empty), less `except`; and with `seen`, only mail read or unread.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sections<'a> {
    pub only: &'a [Section],
    pub except: Option<Section>,
    pub seen: Option<bool>,
}

/// Where `listed_at` follows [`COLUMNS`] in [`inbox_sql`].
const LISTED_AT: usize = COLUMN_COUNT;

/// The account's messages carrying `mark` (snoozed: until the scheduler
/// wakes them, as the inbox shows them), one per Message-ID, newest first:
/// the Pinned, Set aside, Snoozed and Reminders views.
pub fn marked(
    conn: &Connection,
    account_id: &str,
    mark: crate::marks::Mark,
    limit: u32,
    before: Option<Cursor>,
) -> Result<Vec<Message>, StoreError> {
    let condition = match mark {
        crate::marks::Mark::Pinned => "k.pinned_at IS NOT NULL",
        crate::marks::Mark::Aside => "k.aside_at IS NOT NULL",
        crate::marks::Mark::Snoozed => "k.snoozed_until IS NOT NULL",
        crate::marks::Mark::Remind => "k.remind_at IS NOT NULL",
        crate::marks::Mark::Reminded => "k.reminded_at IS NOT NULL",
        crate::marks::Mark::Surfaced => "k.surfaced_at IS NOT NULL",
        crate::marks::Mark::Muted => "k.muted_at IS NOT NULL",
        crate::marks::Mark::SnoozeQuiet => "k.snooze_quiet IS NOT NULL",
        crate::marks::Mark::Priority => "k.priority_at IS NOT NULL",
    };
    let (received_at, id) = before.map_or((i64::MAX, i64::MAX), |c| (c.received_at, c.id));
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM messages WHERE id IN ( \
             SELECT MIN(m.id) FROM messages m JOIN mailboxes b ON b.id = m.mailbox_id \
             JOIN marks k ON k.account_id = b.account_id AND k.message_id = m.message_id_header \
             WHERE b.account_id = ?1 AND m.deleted = 0 AND {condition} GROUP BY m.message_id_header) \
         AND (received_at, id) < (?2, ?3) ORDER BY received_at DESC, id DESC LIMIT ?4"
    ))?;
    let messages = statement
        .query_map(params![account_id, received_at, id, limit], from_row)?
        .map(|row| row?)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(messages)
}

/// An account's invitations still to answer: messages in its inbox (or on
/// their way there) carrying a calendar part or an `.ics` file, as
/// `has:invitation` finds them, not answered yet, and not themselves an
/// answer to one ([`invitation_replies`]). Newest first.
pub fn invitations(
    conn: &Connection,
    account_id: &str,
    limit: u32,
    before: Option<Cursor>,
) -> Result<Vec<Message>, StoreError> {
    let (received_at, id) = before.map_or((i64::MAX, i64::MAX), |c| (c.received_at, c.id));
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM messages m WHERE COALESCE(m.moving_to, m.mailbox_id) = \
             (SELECT id FROM mailboxes WHERE account_id = ?1 AND role = 'inbox') \
         AND m.deleted = 0 AND m.answered = 0 \
         AND EXISTS (SELECT 1 FROM message_files f WHERE f.message_id = m.id \
             AND (f.mime IN ('text/calendar', 'application/ics') OR lower(f.name) LIKE '%.ics') \
             AND f.method IS NOT 'reply') \
         AND (m.received_at, m.id) < (?2, ?3) ORDER BY m.received_at DESC, m.id DESC LIMIT ?4"
    ))?;
    let messages = statement
        .query_map(params![account_id, received_at, id, limit], from_row)?
        .map(|row| row?)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(messages)
}

/// An account's answers to invitations in its inbox (or on their way
/// there): calendar replies, accepted, declined or maybe. Newest first.
pub fn invitation_replies(
    conn: &Connection,
    account_id: &str,
    limit: u32,
    before: Option<Cursor>,
) -> Result<Vec<Message>, StoreError> {
    let (received_at, id) = before.map_or((i64::MAX, i64::MAX), |c| (c.received_at, c.id));
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM messages m WHERE COALESCE(m.moving_to, m.mailbox_id) = \
             (SELECT id FROM mailboxes WHERE account_id = ?1 AND role = 'inbox') \
         AND m.deleted = 0 \
         AND EXISTS (SELECT 1 FROM message_files f WHERE f.message_id = m.id AND f.method = 'reply') \
         AND (m.received_at, m.id) < (?2, ?3) ORDER BY m.received_at DESC, m.id DESC LIMIT ?4"
    ))?;
    let messages = statement
        .query_map(params![account_id, received_at, id, limit], from_row)?
        .map(|row| row?)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(messages)
}

/// Each of `ids` with the other messages of its conversation in the same
/// folder (one on its way into a folder counts as there), not deleted: what
/// an action on a conversation's row covers. In the order given, newest first
/// within each conversation, each once; a message not threaded yet is alone.
pub fn conversation_ids(conn: &Connection, ids: &[i64]) -> Result<Vec<i64>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT m.id FROM messages s JOIN messages m ON m.thread_id = s.thread_id \
         AND COALESCE(m.moving_to, m.mailbox_id) = COALESCE(s.moving_to, s.mailbox_id) AND m.deleted = 0 \
         WHERE s.id = ?1 ORDER BY m.received_at DESC, m.id DESC",
    )?;
    let mut seen = std::collections::HashSet::new();
    let mut all = Vec::with_capacity(ids.len());
    for &id in ids {
        if seen.insert(id) {
            all.push(id);
        }
        for found in statement.query_map([id], |row| row.get::<_, i64>(0))? {
            let found = found?;
            if seen.insert(found) {
                all.push(found);
            }
        }
    }
    Ok(all)
}

/// The messages of a conversation, oldest first, one per Message-ID (copies of
/// one message in several folders are listed once). Deleted ones are left out.
pub fn in_thread(conn: &Connection, thread_id: i64) -> Result<Vec<Message>, StoreError> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM messages WHERE thread_id = ?1 AND deleted = 0 \
         ORDER BY COALESCE(sent_at, received_at), id"
    ))?;
    let rows = statement
        .query_map([thread_id], from_row)?
        .map(|row| row?)
        .collect::<Result<Vec<_>, _>>()?;
    let mut seen = std::collections::HashSet::new();
    Ok(rows
        .into_iter()
        .filter(|m| m.message_id.as_ref().is_none_or(|id| seen.insert(id.clone())))
        .collect())
}

/// Every stored copy of a message in an account (Inbox, All Mail, …), by Message-ID.
pub fn copies(conn: &Connection, account_id: &str, message_id: &str) -> Result<Vec<Message>, StoreError> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM messages WHERE message_id_header = ?2 AND deleted = 0 \
         AND mailbox_id IN (SELECT id FROM mailboxes WHERE account_id = ?1)"
    ))?;
    let rows = statement
        .query_map(params![account_id, message_id], from_row)?
        .map(|row| row?)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// The copy of a message to open for its Message-ID, in any account: the
/// inbox's, then one in a folder other than Trash and Junk, then theirs;
/// the newest first. `None` when no copy is stored.
pub fn locate(conn: &Connection, message_id: &str) -> Result<Option<i64>, StoreError> {
    Ok(conn
        .query_row(
            "SELECT m.id FROM messages m JOIN mailboxes b ON b.id = COALESCE(m.moving_to, m.mailbox_id) \
             WHERE m.message_id_header = ?1 AND m.deleted = 0 \
             ORDER BY COALESCE(b.role = 'inbox', 0) DESC, COALESCE(b.role IN ('trash', 'junk'), 0), \
             m.received_at DESC, m.id DESC LIMIT 1",
            [message_id],
            |row| row.get(0),
        )
        .optional()?)
}

/// The stored messages of a folder with these UIDs (those not stored left out).
pub fn by_uids(conn: &Connection, mailbox_id: i64, uids: &[u32]) -> Result<Vec<Message>, StoreError> {
    let uids = serde_json::to_string(uids).expect("numbers always serialize");
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM messages WHERE mailbox_id = ?1 AND uid IN (SELECT value FROM json_each(?2))"
    ))?;
    let rows = statement.query_map(params![mailbox_id, uids], from_row)?;
    rows.map(|row| row?).collect()
}

/// The Message-ID of the message at `uid` in `mailbox_id`, if it has one.
pub fn message_id_of(conn: &Connection, mailbox_id: i64, uid: u32) -> Result<Option<String>, StoreError> {
    Ok(conn
        .query_row(
            "SELECT message_id_header FROM messages WHERE mailbox_id = ?1 AND uid = ?2",
            params![mailbox_id, uid],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

pub fn get(conn: &Connection, id: i64) -> Result<Option<Message>, StoreError> {
    conn.query_row(&format!("SELECT {COLUMNS} FROM messages WHERE id = ?1"), [id], from_row)
        .optional()?
        .transpose()
}

pub(crate) fn from_row(row: &Row<'_>) -> rusqlite::Result<Result<Message, StoreError>> {
    let keywords: String = row.get(9)?;
    let to: String = row.get(16)?;
    let cc: String = row.get(17)?;
    let from_name: Option<String> = row.get(14)?;
    let from_address: Option<String> = row.get(15)?;
    let modseq: Option<i64> = row.get(3)?;
    let message = (|| {
        Ok(Message {
            id: row.get(0)?,
            mailbox_id: row.get(1)?,
            uid: row.get(2)?,
            modseq: modseq.map(|m| m as u64),
            flags: MessageFlags {
                seen: row.get(4)?,
                answered: row.get(5)?,
                flagged: row.get(6)?,
                draft: row.get(7)?,
                deleted: row.get(8)?,
                keywords: parse_json(&keywords, "keywords")?,
            },
            received_at: row.get(10)?,
            size: row.get(11)?,
            sent_at: row.get(12)?,
            subject: row.get(13)?,
            from: (from_name.is_some() || from_address.is_some()).then_some(Person {
                name: from_name,
                address: from_address,
            }),
            to: parse_json(&to, "recipients")?,
            cc: parse_json(&cc, "recipients")?,
            message_id: row.get(18)?,
            blob_hash: row.get(19)?,
            moving_to: row.get(20)?,
            thread_id: row.get(21)?,
            section: row.get::<_, Option<String>>(22)?.as_deref().and_then(Section::parse),
            has_attachments: row.get(23)?,
            preview: row.get(24)?,
            listed_at: row.get(10)?,
        })
    })();
    Ok(message)
}

fn json<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).expect("plain data always serializes")
}

fn parse_json<T: serde::de::DeserializeOwned>(text: &str, what: &str) -> Result<T, StoreError> {
    serde_json::from_str(text).map_err(|error| StoreError::Corrupt(format!("message {what}: {error}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;
    use crate::accounts::{self, AuthKind, NewAccount, Security, Server};
    use crate::mailboxes::{self, RemoteMailbox};
    use regards_core::mailbox::Role;
    use regards_core::paths::DataDirs;

    #[tokio::test]
    async fn pages_walk_indexes_instead_of_scanning_the_mailbox() {
        let (_temp, store, _inbox) = store_with_inbox().await;
        let (plain, inbox): (Vec<String>, Vec<String>) = store
            .read(|conn| {
                let plan = |sql: String, inbox: bool| -> Result<Vec<String>, StoreError> {
                    let mut statement = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
                    let step = |row: &Row<'_>| row.get::<_, String>(3);
                    let details = if inbox {
                        statement.query_map(params![1, i64::MAX, i64::MAX, 50, "account"], step)?
                    } else {
                        statement.query_map(params![1, i64::MAX, i64::MAX, 50], step)?
                    };
                    Ok(details.collect::<Result<_, _>>()?)
                };
                // One section's page walks the section index, not the whole inbox.
                let mut statement = conn.prepare(&format!(
                    "EXPLAIN QUERY PLAN {}",
                    inbox_sql(&Sections {
                        only: &[Section::People],
                        except: None,
                        seen: None,
                    })
                ))?;
                let section: Vec<String> = statement
                    .query_map(params![1, i64::MAX, i64::MAX, 50, "account", "people"], |row| {
                        row.get::<_, String>(3)
                    })?
                    .collect::<Result<_, _>>()?;
                assert!(
                    section
                        .iter()
                        .any(|step| step.contains("USING INDEX messages_by_section")),
                    "{section:#?}"
                );
                Ok((plan(list_sql(), false)?, plan(inbox_sql(&Sections::default()), true)?))
            })
            .await
            .unwrap();
        // With an OR, SQLite reads both indexes ("MULTI-INDEX OR") and sorts the
        // whole folder for every page: 55 ms at 100k messages (tests/scale.rs).
        for plan in [&plain, &inbox] {
            assert!(
                plan.iter().any(|step| step.contains("USING INDEX messages_by_date"))
                    && plan.iter().any(|step| step.contains("USING INDEX messages_moving_to"))
                    && !plan
                        .iter()
                        .any(|step| step.starts_with("SCAN messages") || step.contains("MULTI-INDEX OR")),
                "{plan:#?}"
            );
        }
        // What came back is found from its marks, newest first; the only scans
        // are of each half's own page.
        assert!(
            inbox.iter().any(|step| step.contains("USING INDEX marks_surfaced"))
                && inbox
                    .iter()
                    .all(|step| !step.starts_with("SCAN") || step.starts_with("SCAN (subquery")),
            "{inbox:#?}"
        );
    }

    #[tokio::test]
    async fn a_message_id_finds_the_copy_to_open() {
        let (_temp, store, inbox) = store_with_inbox().await;
        let (in_trash, preferred, unknown) = store
            .write(move |tx| {
                let account: String =
                    tx.query_row("SELECT account_id FROM mailboxes WHERE id = ?1", [inbox], |row| {
                        row.get(0)
                    })?;
                let folder = |name: &str, role| RemoteMailbox {
                    remote_name: name.as_bytes().to_vec(),
                    name: name.into(),
                    delimiter: Some('/'),
                    role: Some(role),
                    selectable: true,
                    attributes: vec![],
                };
                mailboxes::reconcile(
                    tx,
                    &account,
                    &[folder("INBOX", Role::Inbox), folder("Trash", Role::Trash)],
                )?;
                let trash = mailboxes::list(tx, &account)?
                    .into_iter()
                    .find(|m| m.role == Some(Role::Trash))
                    .expect("listed")
                    .id;
                let mut copy = message(1, 1_000, "Plan");
                copy.headers.message_id = Some("plan@x".into());
                upsert(tx, trash, std::slice::from_ref(&copy))?;
                let in_trash = locate(tx, "plan@x")?;
                upsert(tx, inbox, &[copy])?;
                Ok((in_trash, locate(tx, "plan@x")?, locate(tx, "other@x")?))
            })
            .await
            .unwrap()
            .value;
        assert!(in_trash.is_some(), "only in Trash: that copy");
        assert!(preferred.is_some() && preferred != in_trash, "the inbox's copy first");
        assert_eq!(unknown, None);
    }

    #[tokio::test]
    async fn invitations_to_answer_are_the_inboxs_unanswered_calendar_mail() {
        let (_temp, store, inbox) = store_with_inbox().await;
        let (found, answered_left) = store
            .write(move |tx| {
                let account: String =
                    tx.query_row("SELECT account_id FROM mailboxes WHERE id = ?1", [inbox], |row| {
                        row.get(0)
                    })?;
                let mut answered = message(3, 3_000, "Answered already");
                answered.flags.answered = true;
                upsert(
                    tx,
                    inbox,
                    &[
                        message(1, 1_000, "Plot planning"),
                        message(2, 2_000, "Minutes"),
                        answered,
                        message(4, 4_000, "Harvest supper"),
                        message(5, 5_000, "Accepted: Plot planning"),
                    ],
                )?;
                let calendar = |name: Option<&str>, mime: &str| FileShape {
                    name: name.map(Into::into),
                    mime: mime.into(),
                    method: None,
                };
                set_details(tx, inbox, 1, false, None, &[calendar(None, "text/calendar")])?;
                set_details(
                    tx,
                    inbox,
                    2,
                    true,
                    None,
                    &[calendar(Some("minutes.pdf"), "application/pdf")],
                )?;
                set_details(tx, inbox, 3, false, None, &[calendar(None, "text/calendar")])?;
                set_details(
                    tx,
                    inbox,
                    4,
                    true,
                    None,
                    &[calendar(Some("Supper.ICS"), "application/octet-stream")],
                )?;
                // An answer to an invitation: not one to answer.
                let reply = FileShape {
                    method: Some("reply".into()),
                    ..calendar(None, "text/calendar")
                };
                set_details(tx, inbox, 5, false, None, &[reply])?;
                let replies: Vec<String> = invitation_replies(tx, &account, 10, None)?
                    .into_iter()
                    .map(|m| m.subject)
                    .collect();
                assert_eq!(replies, ["Accepted: Plot planning"]);
                let all = invitations(tx, &account, 10, None)?;
                let first = &all[0];
                let rest = invitations(
                    tx,
                    &account,
                    10,
                    Some(Cursor {
                        received_at: first.received_at,
                        id: first.id,
                    }),
                )?;
                let subjects = |list: &[Message]| list.iter().map(|m| m.subject.clone()).collect::<Vec<_>>();
                Ok((subjects(&all), subjects(&rest)))
            })
            .await
            .unwrap()
            .value;
        assert_eq!(found, ["Harvest supper", "Plot planning"]);
        assert_eq!(answered_left, ["Plot planning"]);
    }

    #[tokio::test]
    async fn forgetting_an_accounts_mail_keeps_the_account_and_its_marks() {
        use crate::marks::{self, Mark};
        let (_temp, store, mailbox) = store_with_inbox().await;
        let batch: Vec<NewMessage> = (1..=2)
            .map(|uid| {
                let mut new = message(uid, i64::from(uid) * 1000, &format!("m{uid}"));
                new.headers.message_id = Some(format!("m{uid}@x"));
                new
            })
            .collect();
        let account = store
            .write(move |tx| {
                upsert(tx, mailbox, &batch)?;
                tx.execute(
                    "UPDATE mailboxes SET uid_validity = 7, uid_next = 3 WHERE id = ?1",
                    [mailbox],
                )?;
                let account: String =
                    tx.query_row("SELECT account_id FROM mailboxes WHERE id = ?1", [mailbox], |r| {
                        r.get(0)
                    })?;
                marks::set(tx, &account, "m1@x", Mark::Pinned, Some(10))?;
                Ok(account)
            })
            .await
            .unwrap()
            .value;
        let a = account.clone();
        let dropped = store
            .write(move |tx| accounts::forget_mail(tx, &a))
            .await
            .unwrap()
            .value;
        assert_eq!(dropped, 2);
        let a = account.clone();
        let (left, folder, pinned, still) = store
            .read(move |c| {
                Ok((
                    c.query_row("SELECT count(*) FROM messages", [], |r| r.get::<_, i64>(0))?,
                    mailboxes::get(c, mailbox)?.unwrap(),
                    marks::get(c, &a, "m1@x")?.pinned_at,
                    accounts::get(c, &a)?.is_some(),
                ))
            })
            .await
            .unwrap();
        assert_eq!(left, 0);
        assert_eq!(
            (folder.uid_validity, folder.uid_next),
            (None, None),
            "the next sync starts afresh"
        );
        assert_eq!(pinned, Some(10), "a pin stays for when the message is back");
        assert!(still, "the account stays");
    }

    async fn store_with_inbox() -> (tempfile::TempDir, Store, i64) {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(&DataDirs::at(temp.path())).await.unwrap();
        let id = accounts::new_id();
        let server = Server {
            host: "h".into(),
            port: 993,
            security: Security::Tls,
        };
        let account = NewAccount {
            id: id.clone(),
            display_name: "Ada".into(),
            email: "ada@example.test".into(),
            auth_kind: AuthKind::Password,
            username: "ada".into(),
            secret_key: "k".into(),
            imap: server.clone(),
            smtp: server,
            imap_capabilities: vec![],
        };
        let mailbox_id = store
            .write(move |tx| {
                accounts::insert(tx, account)?;
                mailboxes::reconcile(
                    tx,
                    &id,
                    &[RemoteMailbox {
                        remote_name: b"INBOX".to_vec(),
                        name: "INBOX".into(),
                        delimiter: Some('/'),
                        role: Some(Role::Inbox),
                        selectable: true,
                        attributes: vec![],
                    }],
                )?;
                Ok(mailboxes::list(tx, &id)?[0].id)
            })
            .await
            .unwrap()
            .value;
        (temp, store, mailbox_id)
    }

    fn message(uid: u32, received_at: i64, subject: &str) -> NewMessage {
        NewMessage {
            uid,
            modseq: Some(u64::from(uid)),
            flags: MessageFlags::default(),
            received_at: Some(received_at),
            size: Some(100),
            headers: Headers {
                subject: subject.into(),
                from: Some(Person {
                    name: Some("Ada".into()),
                    address: Some("ada@example.test".into()),
                }),
                ..Headers::default()
            },
        }
    }

    #[tokio::test]
    async fn not_stored_names_what_an_upsert_would_add() {
        let (_temp, store, inbox) = store_with_inbox().await;
        let absent = store
            .write(move |tx| {
                upsert(tx, inbox, &[message(2, 2000, "two"), message(4, 4000, "four")])?;
                not_stored(tx, inbox, &[5, 4, 3, 2, 3])
            })
            .await
            .unwrap()
            .value;
        assert_eq!(absent, [3, 5]);
        let none = store.read(move |conn| not_stored(conn, inbox, &[])).await.unwrap();
        assert!(none.is_empty());
    }

    #[tokio::test]
    async fn a_conversation_is_one_row_its_newest_message() {
        use crate::marks::{self, Mark};
        let (_temp, store, inbox) = store_with_inbox().await;
        let batch: Vec<NewMessage> = (1..=3)
            .map(|uid| {
                let mut new = message(uid, i64::from(uid) * 1000, &format!("m{uid}"));
                new.headers.message_id = Some(format!("m{uid}@x"));
                // 2 answers 1 (and is read); 3 is a conversation of its own.
                if uid == 2 {
                    new.headers.in_reply_to = vec!["m1@x".into()];
                    new.headers.references = vec!["m1@x".into()];
                    new.flags.seen = true;
                }
                new
            })
            .collect();
        let account = store
            .write(move |tx| {
                upsert(tx, inbox, &batch)?;
                Ok(
                    tx.query_row("SELECT account_id FROM mailboxes WHERE id = ?1", [inbox], |r| {
                        r.get::<_, String>(0)
                    })?,
                )
            })
            .await
            .unwrap()
            .value;
        let subjects = |rows: Vec<Message>| rows.into_iter().map(|m| m.subject).collect::<Vec<_>>();

        let listed = store.read(move |c| list(c, inbox, 10, None)).await.unwrap();
        assert_eq!(subjects(listed), ["m3", "m2"], "m1 is in m2's row");
        let a = account.clone();
        let page = store
            .read(move |c| inbox_page(c, inbox, 10, None, &a, &Sections::default()))
            .await
            .unwrap();
        assert_eq!(subjects(page), ["m3", "m2"]);
        // Unread only: the conversation's newest unread message.
        let a = account.clone();
        let unread = Sections {
            seen: Some(false),
            ..Sections::default()
        };
        let page = store
            .read(move |c| inbox_page(c, inbox, 10, None, &a, &unread))
            .await
            .unwrap();
        assert_eq!(subjects(page), ["m3", "m1"]);

        // Its newest snoozed: the whole conversation leaves the inbox.
        let a = account.clone();
        store
            .write(move |tx| marks::set(tx, &a, "m2@x", Mark::Snoozed, Some(i64::MAX)))
            .await
            .unwrap();
        let a = account.clone();
        let page = store
            .read(move |c| inbox_page(c, inbox, 10, None, &a, &Sections::default()))
            .await
            .unwrap();
        assert_eq!(subjects(page), ["m3"]);
    }

    #[tokio::test]
    async fn a_conversations_row_covers_its_messages_in_that_folder() {
        let (_temp, store, mailbox) = store_with_inbox().await;
        let batch: Vec<NewMessage> = (1..=4)
            .map(|uid| {
                let mut new = message(uid, i64::from(uid) * 1000, &format!("m{uid}"));
                new.headers.message_id = Some(format!("m{uid}@x"));
                // 2 answers 1, 3 answers 2; 4 is a conversation of its own.
                if (2..=3).contains(&uid) {
                    new.headers.in_reply_to = vec![format!("m{}@x", uid - 1)];
                    new.headers.references = (1..uid).map(|n| format!("m{n}@x")).collect();
                }
                new
            })
            .collect();
        store.write(move |tx| upsert(tx, mailbox, &batch)).await.unwrap();
        let id = |uid: u32| {
            store.read(move |c| {
                Ok(c.query_row(
                    "SELECT id FROM messages WHERE mailbox_id = ?1 AND uid = ?2",
                    params![mailbox, uid],
                    |r| r.get::<_, i64>(0),
                )?)
            })
        };
        let (m1, m2, m3, m4) = (
            id(1).await.unwrap(),
            id(2).await.unwrap(),
            id(3).await.unwrap(),
            id(4).await.unwrap(),
        );

        let all = store.read(move |c| conversation_ids(c, &[m3])).await.unwrap();
        assert_eq!(all, [m3, m2, m1], "the row's message first, then the rest newest first");
        let both = store.read(move |c| conversation_ids(c, &[m4, m1, m3])).await.unwrap();
        assert_eq!(both, [m4, m1, m3, m2], "each once");

        // One deleted (by another client, or for good) is left out.
        store
            .write(move |tx| Ok(tx.execute("UPDATE messages SET deleted = 1 WHERE id = ?1", [m2])?))
            .await
            .unwrap();
        let left = store.read(move |c| conversation_ids(c, &[m1])).await.unwrap();
        assert_eq!(left, [m1, m3]);
    }

    /// #546: one message of eight goes to the Trash; the others stay listed
    /// in the inbox. Alone there, it takes the row with it, and the
    /// conversation still shows all eight, wherever they are.
    #[tokio::test]
    async fn trashing_one_message_leaves_the_rest_of_its_conversation() {
        let (_temp, store, inbox) = store_with_inbox().await;
        store
            .write(move |tx| {
                let folder = |name: &str, role: &str| {
                    tx.execute(
                        "INSERT INTO mailboxes (account_id, remote_name, name, delimiter, role, selectable, attributes) \
                         SELECT account_id, CAST(?2 AS BLOB), ?2, '/', ?3, 1, '[]' FROM mailboxes WHERE id = ?1",
                        params![inbox, name, role],
                    )?;
                    Ok::<_, StoreError>(tx.last_insert_rowid())
                };
                let (trash, sent) = (folder("Trash", "trash")?, folder("Sent", "sent")?);
                let batch: Vec<NewMessage> = (1..=8)
                    .map(|uid| {
                        let mut new = message(uid, i64::from(uid) * 1000, &format!("m{uid}"));
                        new.headers.message_id = Some(format!("m{uid}@x"));
                        new.headers.references = (1..uid).map(|n| format!("m{n}@x")).collect();
                        new
                    })
                    .collect();
                upsert(tx, inbox, &batch)?;
                let row = |tx: &Transaction<'_>, folder: i64| Ok::<_, StoreError>(list(tx, folder, 10, None)?.pop());

                set_moving_to(tx, inbox, &[8], Some(trash))?;
                assert_eq!(row(tx, inbox)?.unwrap().subject, "m7", "seven are left");
                let trashed = row(tx, trash)?.unwrap();
                assert_eq!(conversation_ids(tx, &[trashed.id])?, [trashed.id], "only it is in the Trash");

                set_moving_to(tx, inbox, &[1, 2, 3, 4, 5, 6, 7], Some(sent))?;
                assert!(row(tx, inbox)?.is_none());
                assert_eq!(in_thread(tx, trashed.thread_id.unwrap())?.len(), 8);
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn done_mail_in_all_mail_leaves_out_what_is_in_the_inbox_too() {
        let (_temp, store, inbox) = store_with_inbox().await;
        let all = store
            .write(move |tx| {
                let account: String =
                    tx.query_row("SELECT account_id FROM mailboxes WHERE id = ?1", [inbox], |r| r.get(0))?;
                tx.execute(
                    "INSERT INTO mailboxes (account_id, remote_name, name, delimiter, role, selectable, attributes) \
                     VALUES (?1, CAST('[Gmail]/All Mail' AS BLOB), '[Gmail]/All Mail', '/', 'all', 1, '[]')",
                    [&account],
                )?;
                let all = tx.last_insert_rowid();
                let with_id = |uid: u32, id: &str| {
                    let mut new = message(uid, i64::from(uid) * 1000, id);
                    new.headers.message_id = Some(format!("{id}@x"));
                    new
                };
                // "still" is in the inbox too; "done" only in All Mail.
                upsert(tx, inbox, &[with_id(1, "still")])?;
                upsert(tx, all, &[with_id(1, "still"), with_id(2, "done")])?;
                Ok(all)
            })
            .await
            .unwrap()
            .value;
        let subjects = |rows: Vec<Message>| rows.into_iter().map(|m| m.subject).collect::<Vec<_>>();
        let done = store
            .read(move |c| done_page(c, all, Some(inbox), 10, None))
            .await
            .unwrap();
        assert_eq!(subjects(done), ["done"]);
        // An Archive folder holds only what was filed: nothing to leave out.
        let archive = store.read(move |c| done_page(c, all, None, 10, None)).await.unwrap();
        assert_eq!(subjects(archive), ["done", "still"]);
    }

    #[tokio::test]
    async fn mark_all_read_finds_the_unread_of_a_folder_or_of_one_section() {
        let (_temp, store, mailbox) = store_with_inbox().await;
        let batch: Vec<NewMessage> = (1..=4)
            .map(|uid| {
                let mut new = message(uid, i64::from(uid) * 1000, &format!("m{uid}"));
                new.flags.seen = uid == 2;
                new.flags.deleted = uid == 4;
                new
            })
            .collect();
        store.write(move |tx| upsert(tx, mailbox, &batch)).await.unwrap();
        let ids = store.read(move |c| unread_in(c, mailbox, None)).await.unwrap();
        assert_eq!(ids.len(), 2, "not the read one, nor the deleted one");
        let first = ids[0];
        store
            .write(move |tx| {
                tx.execute("UPDATE messages SET section = 'notifications'", [])?;
                tx.execute("UPDATE messages SET section = 'people' WHERE id = ?1", [first])?;
                Ok(())
            })
            .await
            .unwrap();
        let people = store
            .read(move |c| unread_in(c, mailbox, Some(Section::People)))
            .await
            .unwrap();
        assert_eq!(people, [first]);
    }

    #[tokio::test]
    async fn inbox_pages_can_hold_only_read_or_only_unread_mail() {
        let (_temp, store, mailbox) = store_with_inbox().await;
        let batch: Vec<NewMessage> = (1..=5)
            .map(|uid| {
                let mut new = message(uid, i64::from(uid) * 1000, &format!("m{uid}"));
                new.flags.seen = uid % 2 == 0;
                new
            })
            .collect();
        store.write(move |tx| upsert(tx, mailbox, &batch)).await.unwrap();
        store
            .write(|tx| Ok(tx.execute("UPDATE messages SET section = 'people'", [])?))
            .await
            .unwrap();
        let page = |seen: Option<bool>, only: &'static [Section]| {
            store.read(move |c| {
                let sections = Sections {
                    only,
                    except: None,
                    seen,
                };
                let rows = inbox_page(c, mailbox, 50, None, "account", &sections)?;
                Ok(rows.into_iter().map(|m| m.subject).collect::<Vec<_>>())
            })
        };
        assert_eq!(page(Some(false), &[]).await.unwrap(), ["m5", "m3", "m1"]);
        assert_eq!(page(Some(true), &[]).await.unwrap(), ["m4", "m2"]);
        assert_eq!(page(Some(false), &[Section::People]).await.unwrap(), ["m5", "m3", "m1"]);
        assert!(page(Some(false), &[Section::Newsletters]).await.unwrap().is_empty());
        assert_eq!(page(None, &[]).await.unwrap().len(), 5);
    }

    #[tokio::test]
    async fn the_inbox_leaves_out_what_is_set_aside_or_snoozed_and_views_show_it() {
        use crate::marks::{self, Mark};
        let (_temp, store, mailbox) = store_with_inbox().await;
        let account: String = store
            .read(move |c| {
                Ok(
                    c.query_row("SELECT account_id FROM mailboxes WHERE id = ?1", [mailbox], |r| {
                        r.get(0)
                    })?,
                )
            })
            .await
            .unwrap();
        let batch: Vec<NewMessage> = (1..=4)
            .map(|uid| {
                let mut new = message(uid, i64::from(uid) * 1000, &format!("m{uid}"));
                new.headers.message_id = Some(format!("m{uid}@x"));
                new
            })
            .collect();
        store.write(move |tx| upsert(tx, mailbox, &batch)).await.unwrap();
        let a = account.clone();
        store
            .write(move |tx| {
                marks::set(tx, &a, "m1@x", Mark::Pinned, Some(10))?;
                marks::set(tx, &a, "m2@x", Mark::Aside, Some(10))?;
                marks::set(tx, &a, "m3@x", Mark::Snoozed, Some(5_000))?;
                marks::set(tx, &a, "m4@x", Mark::Snoozed, Some(500))
            })
            .await
            .unwrap();
        let subjects = |list: Vec<Message>| list.into_iter().map(|m| m.subject).collect::<Vec<_>>();
        // The inbox as it is listed, and its unread count.
        let inbox = move |c: &Connection, a: &str| {
            let listed = list_without_parked(c, mailbox, 10, None, Some(a))?;
            let unread = unread_counts(c, a, Some(mailbox))?.get(&mailbox).copied();
            Ok((listed.into_iter().map(|m| m.subject).collect::<Vec<_>>(), unread))
        };
        // m2 is set aside; m3 is snoozed until later. m4's time has passed, but
        // the scheduler has not woken it: it stays out until it does, since
        // waking is what marks it unread (it used to show here still read,
        // between its time and the scheduler's turn). Pinned m1 stays.
        let a = account.clone();
        let (listed, unread) = store.read(move |c| inbox(c, &a)).await.unwrap();
        assert_eq!(listed, ["m1"]);
        assert_eq!(unread, Some(1));
        assert_eq!(
            subjects(store.read(move |c| list(c, mailbox, 10, None)).await.unwrap()),
            ["m4", "m3", "m2", "m1"],
            "other folders show everything"
        );
        for (mark, expected) in [
            (Mark::Pinned, &["m1"][..]),
            (Mark::Aside, &["m2"]),
            (Mark::Snoozed, &["m4", "m3"]),
        ] {
            let a = account.clone();
            let view = store.read(move |c| marked(c, &a, mark, 10, None)).await.unwrap();
            assert_eq!(subjects(view), expected, "{mark:?}");
        }

        // Woken as the scheduler does it: the snooze ends and it comes back, on top.
        let a = account.clone();
        store
            .write(move |tx| {
                marks::set(tx, &a, "m4@x", Mark::Snoozed, None)?;
                marks::set(tx, &a, "m4@x", Mark::Surfaced, Some(6_000))
            })
            .await
            .unwrap();
        let a = account.clone();
        let (listed, unread) = store.read(move |c| inbox(c, &a)).await.unwrap();
        assert_eq!(listed, ["m4", "m1"]);
        assert_eq!(unread, Some(2));
        let a = account.clone();
        let snoozed = store
            .read(move |c| marked(c, &a, Mark::Snoozed, 10, None))
            .await
            .unwrap();
        assert_eq!(subjects(snoozed), ["m3"]);
    }

    #[tokio::test]
    async fn snoozes_come_due_and_a_reply_from_someone_else_ends_them() {
        use crate::marks;
        let (_temp, store, mailbox) = store_with_inbox().await;
        let account: String = store
            .read(move |c| {
                Ok(
                    c.query_row("SELECT account_id FROM mailboxes WHERE id = ?1", [mailbox], |r| {
                        r.get(0)
                    })?,
                )
            })
            .await
            .unwrap();
        let with = |uid: u32, at: i64, id: &str, parent: Option<&str>, from: &str| {
            let mut new = message(uid, at, id);
            new.headers.message_id = Some(id.into());
            new.headers.in_reply_to = parent.map(str::to_owned).into_iter().collect();
            new.headers.from = Some(Person {
                name: None,
                address: Some(from.into()),
            });
            new
        };
        let first = vec![
            with(1, 1_000, "plan@x", None, "bob@example.test"),
            with(2, 1_000, "alone@x", None, "bob@example.test"),
        ];
        store.write(move |tx| upsert(tx, mailbox, &first)).await.unwrap();
        let a = account.clone();
        store
            .write(move |tx| {
                marks::set(tx, &a, "plan@x", marks::Mark::Snoozed, Some(50_000))?;
                marks::set(tx, &a, "alone@x", marks::Mark::Snoozed, Some(9_000))
            })
            .await
            .unwrap();
        assert_eq!(store.read(marks::next_wake).await.unwrap(), Some(9_000));
        assert!(store.read(|c| marks::due_snoozes(c, 8_999)).await.unwrap().is_empty());
        assert_eq!(
            store.read(|c| marks::due_snoozes(c, 9_000)).await.unwrap(),
            [(account.clone(), "alone@x".to_owned())]
        );

        // A reply joins the conversation that holds a snoozed message.
        let reply = vec![with(4, 4_000, "reply@x", Some("plan@x"), "bob@example.test")];
        store.write(move |tx| upsert(tx, mailbox, &reply)).await.unwrap();
        let a = account.clone();
        assert_eq!(
            store
                .read(move |c| marks::snoozed_in_thread_of(c, &a, "reply@x"))
                .await
                .unwrap(),
            ["plan@x"]
        );
        let a = account.clone();
        assert!(
            store
                .read(move |c| marks::snoozed_in_thread_of(c, &a, "plan@x"))
                .await
                .unwrap()
                .is_empty(),
            "a message does not end its own snooze"
        );
        // "Someday" never comes due by itself.
        let a = account.clone();
        store
            .write(move |tx| marks::set(tx, &a, "alone@x", marks::Mark::Snoozed, Some(marks::SOMEDAY)))
            .await
            .unwrap();
        assert_eq!(store.read(marks::next_wake).await.unwrap(), Some(50_000));
    }

    #[tokio::test]
    async fn what_comes_back_is_on_top_of_the_inbox_and_a_reminder_shows_from_sent() {
        use crate::marks::{self, Mark};
        let (_temp, store, inbox) = store_with_inbox().await;
        let (account, sent) = store
            .write(move |tx| {
                let account: String =
                    tx.query_row("SELECT account_id FROM mailboxes WHERE id = ?1", [inbox], |r| r.get(0))?;
                let folder = |name: &str, role| RemoteMailbox {
                    remote_name: name.as_bytes().to_vec(),
                    name: name.into(),
                    delimiter: Some('/'),
                    role: Some(role),
                    selectable: true,
                    attributes: vec![],
                };
                mailboxes::reconcile(
                    tx,
                    &account,
                    &[folder("INBOX", Role::Inbox), folder("Sent", Role::Sent)],
                )?;
                let sent = mailboxes::list(tx, &account)?
                    .into_iter()
                    .find(|m| m.role == Some(Role::Sent))
                    .unwrap()
                    .id;
                Ok((account, sent))
            })
            .await
            .unwrap()
            .value;
        let with = |uid: u32, at: i64, id: &str, parent: Option<&str>, from: &str| {
            let mut new = message(uid, at, id);
            new.headers.message_id = Some(id.into());
            new.headers.in_reply_to = parent.map(str::to_owned).into_iter().collect();
            new.headers.from = Some(Person {
                name: None,
                address: Some(from.into()),
            });
            new
        };
        let received: Vec<NewMessage> = (1..=4)
            .map(|uid| {
                with(
                    uid,
                    i64::from(uid) * 1000,
                    &format!("m{uid}@x"),
                    None,
                    "bob@example.test",
                )
            })
            .collect();
        store.write(move |tx| upsert(tx, inbox, &received)).await.unwrap();
        // Ada wrote at 2.5 s and asked to be reminded; nobody answered.
        let mine = vec![with(1, 2_500, "mine@x", None, "ada@example.test")];
        store.write(move |tx| upsert(tx, sent, &mine)).await.unwrap();
        let a = account.clone();
        store
            .write(move |tx| {
                // m1's snooze ended at 10 s; the reminder came due at 9 s.
                marks::set(tx, &a, "m1@x", Mark::Surfaced, Some(10_000))?;
                marks::set(tx, &a, "mine@x", Mark::Reminded, Some(9_000))?;
                marks::set(tx, &a, "mine@x", Mark::Surfaced, Some(9_000))?;
                // Came back before it arrived (clocks): listed by its own time, once.
                marks::set(tx, &a, "m3@x", Mark::Surfaced, Some(100))
            })
            .await
            .unwrap();

        let page = |before: Option<Cursor>, limit: u32| {
            let a = account.clone();
            let store = store.clone();
            async move {
                store
                    .read(move |c| list_without_parked(c, inbox, limit, before, Some(&a)))
                    .await
                    .unwrap()
            }
        };
        let shown = |list: &[Message]| {
            list.iter()
                .map(|m| (m.subject.clone(), m.listed_at))
                .collect::<Vec<_>>()
        };
        let all = page(None, 10).await;
        assert_eq!(
            shown(&all),
            [
                ("m1@x".to_owned(), 10_000),
                ("mine@x".to_owned(), 9_000),
                ("m4@x".to_owned(), 4_000),
                ("m3@x".to_owned(), 3_000),
                ("m2@x".to_owned(), 2_000),
            ]
        );
        assert_eq!(all[1].mailbox_id, sent, "the reminder shows its copy in Sent");
        // Pages follow the same order: the cursor is the last one's place.
        let first = page(None, 2).await;
        let cursor = |m: &Message| Cursor {
            received_at: m.listed_at,
            id: m.id,
        };
        let second = page(Some(cursor(&first[1])), 2).await;
        let third = page(Some(cursor(&second[1])), 2).await;
        let walked: Vec<_> = [first, second, third].iter().flat_map(|p| shown(p)).collect();
        assert_eq!(walked, shown(&all));
        // Other folders keep their own order.
        let sent_list = store.read(move |c| list(c, sent, 10, None)).await.unwrap();
        assert_eq!(sent_list[0].listed_at, 2_500);

        // Snoozed again: out of the inbox, whatever came back before.
        let a = account.clone();
        store
            .write(move |tx| marks::set(tx, &a, "m1@x", Mark::Snoozed, Some(50_000)))
            .await
            .unwrap();
        assert_eq!(page(None, 10).await[0].subject, "mine@x");

        // A reply from someone else, after Ada's message: replied, and the
        // reminder is found from the reply's conversation.
        let a = account.clone();
        let own = store
            .read(move |c| marks::replied_after(c, &a, "mine@x", "Ada@Example.test"))
            .await
            .unwrap();
        assert_eq!(own, Some(false), "nobody has answered yet");
        let follow_up = vec![with(5, 3_000, "again@x", Some("mine@x"), "ada@example.test")];
        store.write(move |tx| upsert(tx, sent, &follow_up)).await.unwrap();
        let a = account.clone();
        assert_eq!(
            store
                .read(move |c| marks::replied_after(c, &a, "mine@x", "ada@example.test"))
                .await
                .unwrap(),
            Some(false),
            "Ada's own follow-up is not a reply"
        );
        let reply = vec![with(6, 5_000, "reply@x", Some("mine@x"), "bob@example.test")];
        store.write(move |tx| upsert(tx, inbox, &reply)).await.unwrap();
        let a = account.clone();
        assert_eq!(
            store
                .read(move |c| marks::replied_after(c, &a, "mine@x", "ada@example.test"))
                .await
                .unwrap(),
            Some(true)
        );
        let a = account.clone();
        assert_eq!(
            store
                .read(move |c| marks::reminders_in_thread_of(c, &a, "reply@x"))
                .await
                .unwrap(),
            ["mine@x"]
        );
        let a = account.clone();
        assert_eq!(
            store
                .read(move |c| marks::replied_after(c, &a, "unknown@x", "ada@example.test"))
                .await
                .unwrap(),
            None,
            "no copy, no answer"
        );

        // A waiting reminder comes due like a snooze, and shows in its view.
        let a = account.clone();
        store
            .write(move |tx| marks::set(tx, &a, "m2@x", Mark::Remind, Some(30_000)))
            .await
            .unwrap();
        assert_eq!(store.read(marks::next_wake).await.unwrap(), Some(30_000));
        assert_eq!(
            store.read(|c| marks::due_reminders(c, 30_000)).await.unwrap(),
            [(account.clone(), "m2@x".to_owned())]
        );
        let a = account.clone();
        let view = store
            .read(move |c| marked(c, &a, Mark::Remind, 10, None))
            .await
            .unwrap();
        assert_eq!(view.len(), 1);
        assert_eq!(view[0].subject, "m2@x");
    }

    #[tokio::test]
    async fn pages_continue_through_messages_that_arrived_in_the_same_second() {
        let (_temp, store, mailbox) = store_with_inbox().await;
        let batch: Vec<NewMessage> = (1..=5).map(|uid| message(uid, 7000, &format!("m{uid}"))).collect();
        store.write(move |tx| upsert(tx, mailbox, &batch)).await.unwrap();
        let mut seen = Vec::new();
        let mut before = None;
        loop {
            let page = store.read(move |conn| list(conn, mailbox, 2, before)).await.unwrap();
            let Some(last) = page.last() else { break };
            before = Some(Cursor {
                received_at: last.received_at,
                id: last.id,
            });
            seen.extend(page.into_iter().map(|m| m.uid));
        }
        assert_eq!(seen, [5, 4, 3, 2, 1], "every message once, none skipped");
    }

    #[tokio::test]
    async fn upsert_list_page_flags_and_delete() {
        let (_temp, store, mailbox) = store_with_inbox().await;
        let batch: Vec<NewMessage> = (1..=5)
            .map(|uid| message(uid, i64::from(uid) * 1000, &format!("m{uid}")))
            .collect();
        store.write(move |tx| upsert(tx, mailbox, &batch)).await.unwrap();

        // Newest first, two per page.
        let page = store.read(move |conn| list(conn, mailbox, 2, None)).await.unwrap();
        assert_eq!(
            page.iter().map(|m| m.subject.as_str()).collect::<Vec<_>>(),
            ["m5", "m4"]
        );
        let cursor = Cursor {
            received_at: page[1].received_at,
            id: page[1].id,
        };
        let next = store
            .read(move |conn| list(conn, mailbox, 2, Some(cursor)))
            .await
            .unwrap();
        assert_eq!(
            next.iter().map(|m| m.subject.as_str()).collect::<Vec<_>>(),
            ["m3", "m2"]
        );
        assert_eq!(next[0].from.as_ref().unwrap().name.as_deref(), Some("Ada"));

        let seen = MessageFlags {
            seen: true,
            ..MessageFlags::default()
        };
        let changes = vec![
            FlagChange {
                uid: 1,
                modseq: Some(9),
                flags: seen.clone(),
            },
            FlagChange {
                uid: 2,
                modseq: None,
                flags: MessageFlags::default(), // unchanged
            },
        ];
        let changed = store
            .write(move |tx| apply_flags(tx, mailbox, &changes))
            .await
            .unwrap()
            .value;
        assert_eq!(changed, 1, "only real changes count");

        let removed = store
            .write(move |tx| delete_uids(tx, mailbox, &[2, 4, 99]))
            .await
            .unwrap()
            .value;
        assert_eq!(removed, 2);
        assert_eq!(store.read(move |conn| uids(conn, mailbox)).await.unwrap(), [1, 3, 5]);

        let oldest = store.read(move |conn| list(conn, mailbox, 10, None)).await.unwrap();
        let first = oldest.iter().find(|m| m.uid == 1).unwrap();
        assert!(first.flags.seen);
        assert_eq!(first.modseq, Some(9));

        // Upserting an existing UID replaces it rather than duplicating it.
        let again = vec![message(1, 1000, "m1 again")];
        store.write(move |tx| upsert(tx, mailbox, &again)).await.unwrap();
        assert_eq!(store.read(move |conn| uids(conn, mailbox)).await.unwrap(), [1, 3, 5]);

        let cleared = store.write(move |tx| clear(tx, mailbox)).await.unwrap().value;
        assert_eq!(cleared, 3);
    }
}

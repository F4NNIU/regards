//! Drafts: messages being written (Phase 2). A draft with an outbox entry is
//! being sent and cannot change until that entry is taken back.

use crate::StoreError;
use regards_core::compose::AutoCopy;
use regards_core::headers::Person;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

/// What happened to this draft's automatic copies. `added` is the one a move
/// takes back; `declined` keeps the ones the person took off by hand, so no
/// later account change puts them back. A different account's copy is still
/// added: declining one account's copy does not decide for another's.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AutoCopyState {
    /// The copy `create`/`move_to` actually added, taken back on the next move.
    pub added: Option<AutoCopy>,
    /// Copies the person removed by hand; kept by kind and address, for good.
    pub declined: Vec<AutoCopy>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub id: i64,
    pub account_id: String,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    pub bcc: Vec<Person>,
    pub subject: String,
    /// The text; with `html`, its plain-text version.
    pub body: String,
    /// The formatted version, sanitised, if it was written with formatting.
    pub html: Option<String>,
    /// The Message-ID it answers.
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    /// The stored message it answers, to mark answered once sent.
    pub replying_to: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    /// An outbox entry exists: the draft is frozen.
    pub sending: bool,
    /// Who it is from; the account's default identity when `None`.
    pub identity_id: Option<i64>,
    /// The identity of another account the composer offered to switch to
    /// ("offer, don't switch"): the address the mail was written to, say.
    /// None once somebody has chosen it, or the draft never had one.
    pub offer_identity_id: Option<i64>,
    /// What happened to the automatic copies on this draft.
    pub auto_copy: AutoCopyState,
    /// What it was made of, when it was made (ADR-0023 §5), as JSON; the
    /// daemon reads it.
    pub parts: Option<String>,
}

/// What a draft says; everything but its id and times.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Content {
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    pub bcc: Vec<Person>,
    pub subject: String,
    pub body: String,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub replying_to: Option<i64>,
    pub identity_id: Option<i64>,
    /// The identity of another account the composer offers to switch to,
    /// while nobody has ([`Draft::offer_identity_id`]).
    pub offer_identity_id: Option<i64>,
    /// Its formatted version, `body` being the plain one; none for plain text.
    pub html: Option<String>,
    /// What it is made of ([`Draft::parts`]).
    pub parts: Option<String>,
}

/// A new draft. It gets the account's automatic Cc or Bcc, if it has one
/// and the address is not addressed already.
pub fn create(tx: &Transaction<'_>, account_id: &str, content: &Content, now: i64) -> Result<i64, StoreError> {
    let (mut cc, mut bcc) = (content.cc.clone(), content.bcc.clone());
    // Only a copy actually added is ours to take back later. When the address
    // was already there, it belongs to the person, not to the setting.
    let state = AutoCopyState {
        added: new_auto_copy(tx, account_id, &content.to, &mut cc, &mut bcc)?,
        declined: vec![],
    };
    tx.execute(
        "INSERT INTO drafts (account_id, to_json, cc_json, bcc_json, subject, body, in_reply_to, references_json, \
         replying_to, created_at, updated_at, identity_id, html, offer_identity_id, auto_copy_json, parts) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            account_id,
            json(&content.to),
            json(&cc),
            json(&bcc),
            content.subject,
            content.body,
            content.in_reply_to,
            json(&content.references),
            content.replying_to,
            now,
            content.identity_id,
            content.html,
            content.offer_identity_id,
            state_json(&state),
            content.parts,
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

/// The account's copy, if it was really added: remember only that.
fn new_auto_copy(
    tx: &Transaction<'_>,
    account_id: &str,
    to: &[Person],
    cc: &mut Vec<Person>,
    bcc: &mut Vec<Person>,
) -> Result<Option<AutoCopy>, StoreError> {
    Ok(crate::accounts::auto_copy(tx, account_id)?.and_then(|copy| copy.apply(to, cc, bcc).then_some(copy)))
}

/// Send it from another identity, with `body` (its signature swapped).
/// Refused while it is being sent.
pub fn set_identity(tx: &Transaction<'_>, id: i64, identity_id: i64, body: &str, now: i64) -> Result<(), StoreError> {
    if get(tx, id)?.is_none_or(|draft| draft.sending) {
        return Err(StoreError::Conflict(
            "this message is being sent; undo or cancel it first".into(),
        ));
    }
    tx.execute(
        "UPDATE drafts SET identity_id = ?2, body = ?3, updated_at = ?4, offer_identity_id = NULL WHERE id = ?1",
        params![id, identity_id, body, now],
    )?;
    Ok(())
}

/// Send a draft from another account: `identity_id` is one of its
/// addresses. Its copy on the old account's server is to be deleted, and
/// the new account's Drafts folder gets one in time; the automatic copy
/// follows the account it now belongs to. Refused while it is being sent.
pub fn move_to(
    tx: &Transaction<'_>,
    id: i64,
    account_id: &str,
    identity_id: i64,
    body: &str,
    now: i64,
) -> Result<(), StoreError> {
    let Some(draft) = get(tx, id)?.filter(|draft| !draft.sending) else {
        return Err(StoreError::Conflict(
            "this message is being sent; undo or cancel it first".into(),
        ));
    };
    let copy: (Option<i64>, Option<u32>) = tx.query_row(
        "SELECT server_mailbox_id, server_uid FROM drafts WHERE id = ?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if let (Some(mailbox_id), Some(uid)) = copy {
        crate::draft_sync::queue_delete(tx, &draft.account_id, mailbox_id, uid)?;
    }
    // Take back only the copy this draft got from the old account's setting:
    // a real recipient with that address (even from an earlier reply-all) stays.
    let (mut cc, mut bcc) = (draft.cc.clone(), draft.bcc.clone());
    let mut state = draft.auto_copy.clone();
    if let Some(had) = state.added.take() {
        had.remove(&mut cc, &mut bcc);
    }
    // The account it joins puts its own copy in, unless the person took that
    // one off by hand. Declining one account's copy says nothing about another
    // account's — a compliance archive must not be skipped in silence.
    if let Some(copy) = crate::accounts::auto_copy(tx, account_id)?
        && !state.declined.contains(&copy)
        && copy.apply(&draft.to, &mut cc, &mut bcc)
    {
        state.added = Some(copy);
    }
    tx.execute(
        "UPDATE drafts SET account_id = ?2, identity_id = ?3, body = ?4, cc_json = ?5, bcc_json = ?6, updated_at = ?7, \
         auto_copy_json = ?8, offer_identity_id = NULL, \
         server_message_id = NULL, server_mailbox_id = NULL, server_uid = NULL, uploaded_at = NULL \
         WHERE id = ?1",
        params![
            id,
            account_id,
            identity_id,
            body,
            json(&cc),
            json(&bcc),
            now,
            state_json(&state),
        ],
    )?;
    Ok(())
}

/// What the person writing can change: recipients, subject and text.
#[derive(Debug, Clone, Copy)]
pub struct Edit<'a> {
    pub to: &'a [Person],
    pub cc: &'a [Person],
    pub bcc: &'a [Person],
    pub subject: &'a str,
    pub body: &'a str,
    pub html: Option<&'a str>,
}

/// Change what the draft says. Refused while it is being sent.
pub fn update(tx: &Transaction<'_>, id: i64, edit: &Edit<'_>, now: i64) -> Result<(), StoreError> {
    let Edit {
        to,
        cc,
        bcc,
        subject,
        body,
        html,
    } = *edit;
    let Some(draft) = get(tx, id)? else {
        return Err(StoreError::Conflict("no such draft".into()));
    };
    if draft.sending {
        return Err(StoreError::Conflict(
            "this message is being sent; undo or cancel it first".into(),
        ));
    }
    // Taken out by hand, or moved to another field: remember which copy was
    // refused, so neither this account nor any other adds it back silently.
    let mut state = draft.auto_copy.clone();
    if state.added.as_ref().is_some_and(|copy| !copy.still_there(cc, bcc)) {
        let copy = state.added.take().unwrap();
        if !state.declined.contains(&copy) {
            state.declined.push(copy);
        }
    }
    tx.execute(
        "UPDATE drafts SET to_json = ?2, cc_json = ?3, bcc_json = ?4, subject = ?5, body = ?6, updated_at = ?7, \
         html = ?8, auto_copy_json = ?9 WHERE id = ?1",
        params![
            id,
            json(to),
            json(cc),
            json(bcc),
            subject,
            body,
            now,
            html,
            state_json(&state),
        ],
    )?;
    // A forward given another subject leaves its original's conversation.
    if subject != draft.subject {
        tx.execute(
            "UPDATE drafts SET references_json = '[]', forward_thread = 0 WHERE id = ?1 AND forward_thread = 1",
            [id],
        )?;
    }
    Ok(())
}

/// A forward stays in its original's conversation: it carries the
/// original's Message-ID in References (set when it is made) for as long as its subject
/// is the one it was made with. Changed, the forward starts a conversation
/// of its own (`update`). Mail programs that group by References show it
/// beside its original; In-Reply-To stays a reply's.
pub fn thread_forward(tx: &Transaction<'_>, id: i64) -> Result<(), StoreError> {
    tx.execute("UPDATE drafts SET forward_thread = 1 WHERE id = ?1", [id])?;
    Ok(())
}

/// Whether the draft is a forward still in its original's conversation
/// (`thread_forward`), to make it so again when its deletion is undone.
pub fn is_threaded_forward(conn: &Connection, id: i64) -> Result<bool, StoreError> {
    let threaded = conn
        .query_row("SELECT forward_thread FROM drafts WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(threaded == Some(1))
}

const COLUMNS: &str = "d.id, d.account_id, d.to_json, d.cc_json, d.bcc_json, d.subject, d.body, d.in_reply_to, \
    d.references_json, d.replying_to, d.created_at, d.updated_at, \
    EXISTS (SELECT 1 FROM outbox o WHERE o.draft_id = d.id), d.html, d.identity_id, d.offer_identity_id, \
    d.auto_copy_json, d.parts";

pub fn get(conn: &Connection, id: i64) -> Result<Option<Draft>, StoreError> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM drafts d WHERE d.id = ?1"),
        [id],
        from_row,
    )
    .optional()?
    .transpose()
}

/// Drafts being written (not those in the outbox), most recently changed
/// first: one account's, or every account's.
pub fn list(conn: &Connection, account_id: Option<&str>) -> Result<Vec<Draft>, StoreError> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM drafts d WHERE (?1 IS NULL OR d.account_id = ?1) \
         AND NOT EXISTS (SELECT 1 FROM outbox o WHERE o.draft_id = d.id) \
         ORDER BY d.updated_at DESC, d.id DESC"
    ))?;
    let drafts = statement
        .query_map([account_id], from_row)?
        .map(|row| row?)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(drafts)
}

/// Drafts being written (not those in the outbox) that answer one of these
/// messages: by its Message-ID, which stays when the message moves, or by
/// the stored message itself. Every account's: a reply may be written in
/// another account's drafts than the mail's own (a declared route moves it
/// there), and the conversation is still one. Oldest first.
pub fn answering(conn: &Connection, message_ids: &[String], rows: &[i64]) -> Result<Vec<Draft>, StoreError> {
    let message_ids = serde_json::to_string(message_ids).expect("strings always serialize");
    let rows = serde_json::to_string(rows).expect("numbers always serialize");
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM drafts d \
         WHERE NOT EXISTS (SELECT 1 FROM outbox o WHERE o.draft_id = d.id) \
         AND (d.in_reply_to IN (SELECT value FROM json_each(?1)) OR d.replying_to IN (SELECT value FROM json_each(?2))) \
         ORDER BY d.updated_at, d.id"
    ))?;
    let drafts = statement
        .query_map(params![message_ids, rows], from_row)?
        .map(|row| row?)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(drafts)
}

/// Discard a draft. Refused while it is being sent.
pub fn delete(tx: &Transaction<'_>, id: i64) -> Result<bool, StoreError> {
    if get(tx, id)?.is_some_and(|draft| draft.sending) {
        return Err(StoreError::Conflict(
            "this message is being sent; undo or cancel it first".into(),
        ));
    }
    Ok(tx.execute("DELETE FROM drafts WHERE id = ?1", [id])? > 0)
}

/// A file attached to a draft; its bytes are the blob `blob_hash`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub id: i64,
    pub blob_hash: String,
    pub name: String,
    pub mime: String,
    pub size: u64,
    /// An image in the text, which the HTML refers to as `cid:`.
    pub content_id: Option<String>,
    /// Added by an agent: where from, as JSON the daemon reads (ADR-0023 §9).
    pub agent_origin: Option<String>,
}

/// Attach a stored blob. Refused while the draft is being sent.
pub fn attach(
    tx: &Transaction<'_>,
    draft_id: i64,
    blob_hash: &str,
    name: &str,
    mime: &str,
    size: u64,
) -> Result<i64, StoreError> {
    attach_as(tx, draft_id, (blob_hash, name, mime, size), None, None)
}

/// [`attach`] an image for the draft's text, by its Content-ID.
pub fn attach_inline(
    tx: &Transaction<'_>,
    draft_id: i64,
    file: (&str, &str, &str, u64),
    content_id: &str,
) -> Result<i64, StoreError> {
    attach_as(tx, draft_id, file, Some(content_id), None)
}

/// [`attach`] a file an agent added (ADR-0023 §9), `origin` saying where
/// from (JSON, which the daemon reads). `uploaded`: the agent sent its
/// bytes, which count towards the draft's [`agent_uploaded`] bytes.
pub fn attach_by_agent(
    tx: &Transaction<'_>,
    draft_id: i64,
    file: (&str, &str, &str, u64),
    origin: &str,
    uploaded: bool,
) -> Result<i64, StoreError> {
    let id = attach_as(tx, draft_id, file, None, Some(origin))?;
    if uploaded {
        tx.execute(
            "UPDATE drafts SET agent_upload_bytes = agent_upload_bytes + ?2 WHERE id = ?1",
            params![draft_id, file.3 as i64],
        )?;
    }
    Ok(id)
}

/// The bytes agents have uploaded to a draft, files taken off since
/// included; `None` if there is no such draft.
pub fn agent_uploaded(conn: &Connection, draft_id: i64) -> Result<Option<u64>, StoreError> {
    Ok(conn
        .query_row(
            "SELECT agent_upload_bytes FROM drafts WHERE id = ?1",
            [draft_id],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .map(|bytes| bytes as u64))
}

/// Whether a file an agent added is on the draft: then its send waits for
/// the person, and it is not copied to the server's Drafts folder.
pub fn has_agent_files(conn: &Connection, draft_id: i64) -> Result<bool, StoreError> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM draft_attachments WHERE draft_id = ?1 AND agent_origin IS NOT NULL)",
        [draft_id],
        |row| row.get(0),
    )?)
}

fn attach_as(
    tx: &Transaction<'_>,
    draft_id: i64,
    file: (&str, &str, &str, u64),
    content_id: Option<&str>,
    agent_origin: Option<&str>,
) -> Result<i64, StoreError> {
    let (blob_hash, name, mime, size) = file;
    editable(tx, draft_id)?;
    tx.execute(
        "INSERT INTO draft_attachments (draft_id, blob_hash, name, mime, size, content_id, agent_origin, added_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, CAST(unixepoch('subsec') * 1000 AS INTEGER))",
        params![draft_id, blob_hash, name, mime, size as i64, content_id, agent_origin],
    )?;
    tx.execute(
        "UPDATE drafts SET updated_at = updated_at + 1 WHERE id = ?1",
        [draft_id],
    )?;
    Ok(tx.last_insert_rowid())
}

/// Take a file off a draft. Refused while the draft is being sent.
pub fn detach(tx: &Transaction<'_>, draft_id: i64, attachment_id: i64) -> Result<bool, StoreError> {
    editable(tx, draft_id)?;
    let removed = tx.execute(
        "DELETE FROM draft_attachments WHERE id = ?1 AND draft_id = ?2",
        params![attachment_id, draft_id],
    )? > 0;
    if removed {
        tx.execute(
            "UPDATE drafts SET updated_at = updated_at + 1 WHERE id = ?1",
            [draft_id],
        )?;
    }
    Ok(removed)
}

/// Take off the draft's images its text no longer has (`html`: `None`
/// when it has no formatting, so no images), if added before `before`
/// (Unix ms): a save begun before an image was put in the text does not
/// have it yet. How many went.
pub fn drop_unused_images(
    tx: &Transaction<'_>,
    draft_id: i64,
    html: Option<&str>,
    before: i64,
) -> Result<usize, StoreError> {
    let old: Vec<(i64, String)> = {
        let mut statement = tx.prepare_cached(
            "SELECT id, content_id FROM draft_attachments \
             WHERE draft_id = ?1 AND content_id IS NOT NULL AND (added_at IS NULL OR added_at < ?2)",
        )?;
        let rows = statement.query_map(params![draft_id, before], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    let unused: Vec<i64> = old
        .into_iter()
        .filter(|(_, cid)| !html.is_some_and(|html| html.contains(&format!("cid:{cid}"))))
        .map(|(id, _)| id)
        .collect();
    let mut statement = tx.prepare_cached("DELETE FROM draft_attachments WHERE id = ?1")?;
    for id in &unused {
        statement.execute([id])?;
    }
    Ok(unused.len())
}

/// A draft's files, in the order they were attached.
pub fn attachments(conn: &Connection, draft_id: i64) -> Result<Vec<Attachment>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT id, blob_hash, name, mime, size, content_id, agent_origin FROM draft_attachments \
         WHERE draft_id = ?1 ORDER BY id",
    )?;
    let rows = statement
        .query_map([draft_id], |row| {
            Ok(Attachment {
                id: row.get(0)?,
                blob_hash: row.get(1)?,
                name: row.get(2)?,
                mime: row.get(3)?,
                size: row.get::<_, i64>(4)? as u64,
                content_id: row.get(5)?,
                agent_origin: row.get(6)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn editable(tx: &Transaction<'_>, draft_id: i64) -> Result<(), StoreError> {
    match get(tx, draft_id)? {
        None => Err(StoreError::Conflict("no such draft".into())),
        Some(draft) if draft.sending => Err(StoreError::Conflict(
            "this message is being sent; undo or cancel it first".into(),
        )),
        Some(_) => Ok(()),
    }
}

fn from_row(row: &Row<'_>) -> rusqlite::Result<Result<Draft, StoreError>> {
    let texts: [String; 4] = [row.get(2)?, row.get(3)?, row.get(4)?, row.get(8)?];
    let parse = || -> Result<Draft, StoreError> {
        Ok(Draft {
            id: row.get(0)?,
            account_id: row.get(1)?,
            to: from_json(&texts[0])?,
            cc: from_json(&texts[1])?,
            bcc: from_json(&texts[2])?,
            subject: row.get(5)?,
            body: row.get(6)?,
            in_reply_to: row.get(7)?,
            references: from_json(&texts[3])?,
            replying_to: row.get(9)?,
            created_at: row.get(10)?,
            updated_at: row.get(11)?,
            sending: row.get(12)?,
            html: row.get(13)?,
            identity_id: row.get(14)?,
            offer_identity_id: row.get(15)?,
            auto_copy: match row.get::<_, Option<String>>(16)? {
                None => AutoCopyState::default(),
                Some(text) => from_json(&text)?,
            },
            parts: row.get(17)?,
        })
    };
    Ok(parse())
}

fn json<T: serde::Serialize + ?Sized>(value: &T) -> String {
    serde_json::to_string(value).expect("plain data always serializes")
}

/// The state as stored: the copy added (if any) and the ones refused by hand.
/// SQL `NULL` is the empty state, for drafts made before this was recorded.
fn state_json(state: &AutoCopyState) -> Option<String> {
    (state.added.is_some() || !state.declined.is_empty()).then(|| json(state))
}

fn from_json<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, StoreError> {
    serde_json::from_str(text).map_err(|error| StoreError::Corrupt(format!("draft: {error}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;
    use crate::accounts::{self, AuthKind, NewAccount, Security, Server};
    use regards_core::compose::CopyKind;
    use regards_core::paths::DataDirs;

    #[tokio::test]
    async fn images_taken_out_of_the_text_go_once_they_have_been_there_a_while() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(&DataDirs::at(temp.path())).await.unwrap();
        let draft = store
            .write(|tx| {
                let server = Server {
                    host: "h".into(),
                    port: 993,
                    security: Security::Tls,
                };
                accounts::insert(
                    tx,
                    NewAccount {
                        id: "a1".into(),
                        display_name: "Ada".into(),
                        email: "ada@example.test".into(),
                        auth_kind: AuthKind::Password,
                        username: "ada".into(),
                        secret_key: "k".into(),
                        imap: server.clone(),
                        smtp: server,
                        imap_capabilities: vec![],
                    },
                )?;
                let draft = create(tx, "a1", &Content::default(), 1_000)?;
                attach(tx, draft, "h1", "plan.pdf", "application/pdf", 10)?;
                attach_inline(tx, draft, ("h2", "kept.png", "image/png", 20), "kept@regards")?;
                attach_inline(tx, draft, ("h3", "gone.png", "image/png", 30), "gone@regards")?;
                Ok(draft)
            })
            .await
            .unwrap()
            .value;
        let names = |files: Vec<Attachment>| files.into_iter().map(|f| (f.name, f.content_id)).collect::<Vec<_>>();
        let html = r#"<p><img src="cid:kept@regards" alt=""></p>"#;

        // Just added: kept, though the save does not have it yet.
        let dropped = store
            .write(move |tx| drop_unused_images(tx, draft, Some(html), 0))
            .await
            .unwrap()
            .value;
        assert_eq!(dropped, 0);
        // A while later: the one the text no longer has goes; files stay.
        let dropped = store
            .write(move |tx| drop_unused_images(tx, draft, Some(html), i64::MAX))
            .await
            .unwrap()
            .value;
        assert_eq!(dropped, 1);
        let left = store.read(move |conn| attachments(conn, draft)).await.unwrap();
        assert_eq!(
            names(left),
            [
                ("plan.pdf".to_owned(), None),
                ("kept.png".to_owned(), Some("kept@regards".to_owned()))
            ]
        );
        // No formatting: no text for images.
        store
            .write(move |tx| drop_unused_images(tx, draft, None, i64::MAX))
            .await
            .unwrap();
        let left = store.read(move |conn| attachments(conn, draft)).await.unwrap();
        assert_eq!(names(left), [("plan.pdf".to_owned(), None)]);
    }

    #[tokio::test]
    async fn the_drafts_answering_a_conversation_are_found_by_message_id() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(&DataDirs::at(temp.path())).await.unwrap();
        let (found, expected) = store
            .write(|tx| {
                let server = Server {
                    host: "h".into(),
                    port: 993,
                    security: Security::Tls,
                };
                for id in ["a1", "a2"] {
                    accounts::insert(
                        tx,
                        NewAccount {
                            id: id.into(),
                            display_name: "Ada".into(),
                            email: format!("{id}@example.test"),
                            auth_kind: AuthKind::Password,
                            username: "ada".into(),
                            secret_key: "k".into(),
                            imap: server.clone(),
                            smtp: server.clone(),
                            imap_capabilities: vec![],
                        },
                    )?;
                }
                let reply = |to: &str| Content {
                    in_reply_to: Some(to.into()),
                    ..Content::default()
                };
                let first = create(tx, "a1", &reply("plan@x"), 1_000)?;
                create(tx, "a1", &reply("other@x"), 2_000)?;
                create(tx, "a1", &Content::default(), 3_000)?;
                let from_other = create(tx, "a2", &reply("plan@x"), 4_000)?;
                let second = create(tx, "a1", &reply("plan-2@x"), 5_000)?;
                let found = answering(tx, &["plan@x".into(), "plan-2@x".into()], &[])?;
                Ok((
                    found.into_iter().map(|draft| draft.id).collect::<Vec<_>>(),
                    vec![first, from_other, second],
                ))
            })
            .await
            .unwrap()
            .value;
        assert_eq!(
            found, expected,
            "every account's replies to the conversation — a declared route writes one in another account's drafts — oldest first"
        );
    }

    #[tokio::test]
    async fn a_forward_leaves_its_original_s_conversation_once_its_subject_is_changed() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(&DataDirs::at(temp.path())).await.unwrap();
        let (forward, reply) = store
            .write(|tx| {
                let server = Server {
                    host: "h".into(),
                    port: 993,
                    security: Security::Tls,
                };
                accounts::insert(
                    tx,
                    NewAccount {
                        id: "a1".into(),
                        display_name: "Ada".into(),
                        email: "ada@example.test".into(),
                        auth_kind: AuthKind::Password,
                        username: "ada".into(),
                        secret_key: "k".into(),
                        imap: server.clone(),
                        smtp: server,
                        imap_capabilities: vec![],
                    },
                )?;
                let threaded = |subject: &str, in_reply_to: Option<&str>| Content {
                    subject: subject.into(),
                    in_reply_to: in_reply_to.map(Into::into),
                    references: vec!["first@x".into(), "plans@x".into()],
                    ..Content::default()
                };
                let forward = create(tx, "a1", &threaded("Fwd: Plans", None), 1_000)?;
                thread_forward(tx, forward)?;
                let reply = create(tx, "a1", &threaded("Re: Plans", Some("plans@x")), 1_000)?;
                Ok((forward, reply))
            })
            .await
            .unwrap()
            .value;
        async fn save(store: &Store, id: i64, subject: &'static str) {
            store
                .write(move |tx| {
                    let edit = Edit {
                        to: &[],
                        cc: &[],
                        bcc: &[],
                        subject,
                        body: "words",
                        html: None,
                    };
                    update(tx, id, &edit, 2_000)
                })
                .await
                .unwrap();
        }
        async fn references(store: &Store, id: i64) -> Vec<String> {
            store.read(move |conn| get(conn, id)).await.unwrap().unwrap().references
        }

        async fn threaded(store: &Store, id: i64) -> bool {
            store.read(move |conn| is_threaded_forward(conn, id)).await.unwrap()
        }

        // Written in, the subject as it was made: still in the conversation.
        save(&store, forward, "Fwd: Plans").await;
        assert_eq!(references(&store, forward).await, ["first@x", "plans@x"]);
        assert!(threaded(&store, forward).await);
        assert!(!threaded(&store, reply).await);
        // Another subject: a conversation of its own, for good.
        save(&store, forward, "The garden plans").await;
        assert!(references(&store, forward).await.is_empty());
        assert!(!threaded(&store, forward).await);
        save(&store, forward, "Fwd: Plans").await;
        assert!(references(&store, forward).await.is_empty());
        // A reply keeps its place whatever its subject.
        save(&store, reply, "Plans, again").await;
        assert_eq!(references(&store, reply).await, ["first@x", "plans@x"]);
    }

    #[tokio::test]
    async fn a_draft_moving_to_another_account_takes_its_automatic_copy() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(&DataDirs::at(temp.path())).await.unwrap();
        let server = Server {
            host: "h".into(),
            port: 993,
            security: Security::Tls,
        };
        let (plain, real, round_trip, changed, deleted, leaving, alias_a1, from_a2, from_a3) = store
            .write(move |tx| {
                for id in ["a1", "a2", "a3"] {
                    accounts::insert(
                        tx,
                        NewAccount {
                            id: id.into(),
                            display_name: "Ada".into(),
                            email: format!("{id}@example.test"),
                            auth_kind: AuthKind::Password,
                            username: "ada".into(),
                            secret_key: "k".into(),
                            imap: server.clone(),
                            smtp: server.clone(),
                            imap_capabilities: vec![],
                        },
                    )?;
                }
                accounts::set_auto_copy(
                    tx,
                    "a1",
                    Some(&AutoCopy {
                        kind: CopyKind::Bcc,
                        address: "archive-a@example.test".into(),
                    }),
                )?;
                accounts::set_auto_copy(
                    tx,
                    "a2",
                    Some(&AutoCopy {
                        kind: CopyKind::Cc,
                        address: "archive-b@example.test".into(),
                    }),
                )?;
                let alias_a1 = crate::identities::add(
                    tx,
                    "a1",
                    &crate::identities::Fields {
                        name: "Ada".into(),
                        email: "alias@example.test".into(),
                        signature_id: None,
                    },
                    1_000,
                )?;
                let person = |address: &str| Person {
                    name: None,
                    address: Some(address.into()),
                };
                let to = |address: &str| vec![person(address)];
                Ok((
                    create(
                        tx,
                        "a1",
                        &Content {
                            to: to("bob@example.test"),
                            ..Content::default()
                        },
                        1_000,
                    )?,
                    // Reply-all already had the address: it is a real Cc, not the setting's copy.
                    create(
                        tx,
                        "a1",
                        &Content {
                            to: to("bob@example.test"),
                            cc: vec![person("Archive@Example.test")],
                            ..Content::default()
                        },
                        1_000,
                    )?,
                    create(
                        tx,
                        "a1",
                        &Content {
                            to: to("bob@example.test"),
                            ..Content::default()
                        },
                        1_000,
                    )?,
                    create(
                        tx,
                        "a1",
                        &Content {
                            to: to("bob@example.test"),
                            ..Content::default()
                        },
                        1_000,
                    )?,
                    create(
                        tx,
                        "a1",
                        &Content {
                            to: to("bob@example.test"),
                            ..Content::default()
                        },
                        1_000,
                    )?,
                    create(
                        tx,
                        "a1",
                        &Content {
                            to: to("bob@example.test"),
                            ..Content::default()
                        },
                        1_000,
                    )?,
                    alias_a1,
                    crate::identities::default_for(tx, "a2")?.unwrap().id,
                    crate::identities::default_for(tx, "a3")?.unwrap().id,
                ))
            })
            .await
            .unwrap()
            .value;
        let person = |address: &str| Person {
            name: None,
            address: Some(address.into()),
        };
        let a1_copy = AutoCopy {
            kind: CopyKind::Bcc,
            address: "archive-a@example.test".into(),
        };
        let a2_copy = AutoCopy {
            kind: CopyKind::Cc,
            address: "archive-b@example.test".into(),
        };

        store
            .write(move |tx| {
                // A new draft of a1 has a1's copy; moved to a2, a1's goes and a2's takes its place.
                move_to(tx, plain, "a2", from_a2, "body", 4_000)?;
                let draft = get(tx, plain)?.unwrap();
                assert_eq!(draft.account_id, "a2");
                assert_eq!(draft.to, [person("bob@example.test")]);
                assert_eq!(draft.cc, [person("archive-b@example.test")]);
                assert!(draft.bcc.is_empty(), "a1's automatic copy went");
                assert_eq!(
                    draft.auto_copy,
                    AutoCopyState {
                        added: Some(a2_copy.clone()),
                        declined: vec![],
                    }
                );

                // A real Cc with the old copy's address is not the copy: it stays.
                move_to(tx, real, "a2", from_a2, "body", 4_000)?;
                let draft = get(tx, real)?.unwrap();
                assert_eq!(
                    draft.cc,
                    [person("Archive@Example.test"), person("archive-b@example.test")]
                );
                assert!(draft.bcc.is_empty());

                // A→B→A ends where it started. An alias of A does not change copies.
                move_to(tx, round_trip, "a2", from_a2, "body", 5_000)?;
                move_to(tx, round_trip, "a1", alias_a1, "body", 6_000)?;
                let draft = get(tx, round_trip)?.unwrap();
                assert_eq!(draft.account_id, "a1");
                assert_eq!(draft.identity_id, Some(alias_a1));
                assert!(draft.cc.is_empty());
                assert_eq!(draft.bcc, [person("archive-a@example.test")]);
                assert_eq!(
                    draft.auto_copy,
                    AutoCopyState {
                        added: Some(a1_copy.clone()),
                        declined: vec![],
                    }
                );
                set_identity(tx, round_trip, alias_a1, "body", 6_100)?;
                let draft = get(tx, round_trip)?.unwrap();
                assert!(draft.cc.is_empty());
                assert_eq!(draft.bcc, [person("archive-a@example.test")]);

                // Taken off by hand on A: which copy was refused is remembered.
                let edit = Edit {
                    to: &[],
                    cc: &[],
                    bcc: &[],
                    subject: "",
                    body: "",
                    html: None,
                };
                update(tx, deleted, &edit, 6_500)?;
                assert_eq!(
                    get(tx, deleted)?.unwrap().auto_copy,
                    AutoCopyState {
                        added: None,
                        declined: vec![a1_copy.clone()],
                    }
                );

                // Declining A's copy must not block B's: B's own copy goes in.
                // A's refused one does not come back on return, even A→B→A.
                move_to(tx, deleted, "a2", from_a2, "body", 7_000)?;
                let draft = get(tx, deleted)?.unwrap();
                assert_eq!(
                    draft.cc,
                    [person("archive-b@example.test")],
                    "B's own copy is not blocked by declining A's"
                );
                assert!(draft.bcc.is_empty());
                assert_eq!(
                    draft.auto_copy,
                    AutoCopyState {
                        added: Some(a2_copy.clone()),
                        declined: vec![a1_copy.clone()],
                    }
                );
                move_to(tx, deleted, "a1", alias_a1, "body", 8_000)?;
                let draft = get(tx, deleted)?.unwrap();
                assert!(
                    draft.cc.is_empty() && draft.bcc.is_empty(),
                    "the copy A had is still refused"
                );
                assert_eq!(
                    draft.auto_copy,
                    AutoCopyState {
                        added: None,
                        declined: vec![a1_copy.clone()],
                    }
                );

                // The setting changed after the draft was made: the old
                // address still goes, and the new one follows it back to A.
                accounts::set_auto_copy(
                    tx,
                    "a1",
                    Some(&AutoCopy {
                        kind: CopyKind::Cc,
                        address: "archive-new@example.test".into(),
                    }),
                )?;
                move_to(tx, changed, "a2", from_a2, "body", 9_000)?;
                let draft = get(tx, changed)?.unwrap();
                assert_eq!(draft.cc, [person("archive-b@example.test")]);
                assert!(draft.bcc.is_empty(), "the old setting's copy went");
                move_to(tx, changed, "a1", alias_a1, "body", 10_000)?;
                let draft = get(tx, changed)?.unwrap();
                assert_eq!(draft.cc, [person("archive-new@example.test")]);
                assert!(draft.bcc.is_empty());

                // The account it joins has no setting: the copy it had goes.
                move_to(tx, leaving, "a3", from_a3, "body", 11_000)?;
                let draft = get(tx, leaving)?.unwrap();
                assert!(draft.cc.is_empty() && draft.bcc.is_empty());
                assert_eq!(draft.auto_copy, AutoCopyState::default());
                Ok(())
            })
            .await
            .unwrap();
    }
}

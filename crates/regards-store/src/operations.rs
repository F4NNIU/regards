//! The operation queue (ADR-0010): what the server still has to be told
//! about actions already applied to the local copy.

use crate::StoreError;
use rusqlite::{Connection, Row, Transaction, params};
use serde::{Deserialize, Serialize};

/// A flag that actions can change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlagName {
    Seen,
    Flagged,
    Answered,
    Draft,
    Deleted,
}

impl FlagName {
    /// The `messages` column holding this flag.
    fn column(self) -> &'static str {
        match self {
            Self::Seen => "seen",
            Self::Flagged => "flagged",
            Self::Answered => "answered",
            Self::Draft => "draft",
            Self::Deleted => "deleted",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationKind {
    AddFlags,
    RemoveFlags,
    /// Move the messages to `target_mailbox_id`.
    Move,
    /// Delete the messages for good: `\Deleted`, then UID EXPUNGE of exactly these.
    Delete,
    /// Copy the messages to `target_mailbox_id`: a Gmail label added (migration 37).
    Copy,
}

impl OperationKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::AddFlags => "add_flags",
            Self::RemoveFlags => "remove_flags",
            Self::Move => "move",
            Self::Delete => "delete",
            Self::Copy => "copy",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewOperation {
    pub mailbox_id: i64,
    pub uid_validity: u32,
    pub kind: OperationKind,
    pub uids: Vec<u32>,
    pub flags: Vec<FlagName>,
    /// For moves and copies.
    pub target_mailbox_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operation {
    pub id: i64,
    pub mailbox_id: i64,
    pub uid_validity: u32,
    pub kind: OperationKind,
    pub uids: Vec<u32>,
    pub flags: Vec<FlagName>,
    pub target_mailbox_id: Option<i64>,
    pub attempts: u32,
    pub next_attempt_at: i64,
    pub last_error: Option<String>,
}

/// Set or clear `flags` on the local copy of `uids`; returns the rows changed.
pub fn apply_locally(
    tx: &Transaction<'_>,
    mailbox_id: i64,
    uids: &[u32],
    flags: &[FlagName],
    value: bool,
) -> Result<usize, StoreError> {
    let mut changed = 0;
    for flag in flags {
        let mut statement = tx.prepare_cached(&format!(
            "UPDATE messages SET {column} = ?1 WHERE mailbox_id = ?2 AND uid = ?3 AND {column} != ?1",
            column = flag.column()
        ))?;
        for uid in uids {
            changed += statement.execute(params![value, mailbox_id, uid])?;
        }
    }
    Ok(changed)
}

pub fn enqueue(tx: &Transaction<'_>, operation: &NewOperation, now: i64) -> Result<i64, StoreError> {
    tx.execute(
        "INSERT INTO operations (mailbox_id, uid_validity, kind, uids, flags, target_mailbox_id, created_at, \
         next_attempt_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
        params![
            operation.mailbox_id,
            operation.uid_validity,
            operation.kind.as_str(),
            json(&operation.uids),
            json(&operation.flags),
            operation.target_mailbox_id,
            now,
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

const COLUMNS: &str = "o.id, o.mailbox_id, o.uid_validity, o.kind, o.uids, o.flags, o.attempts, o.next_attempt_at, \
    o.last_error, o.target_mailbox_id";

/// Operations of an account that are due at `now`, oldest first.
pub fn due(conn: &Connection, account_id: &str, now: i64) -> Result<Vec<Operation>, StoreError> {
    query(
        conn,
        &format!(
            "SELECT {COLUMNS} FROM operations o JOIN mailboxes m ON m.id = o.mailbox_id \
             WHERE m.account_id = ?1 AND o.next_attempt_at <= ?2 ORDER BY o.id"
        ),
        params![account_id, now],
    )
}

/// Every pending operation of an account, oldest first: what the server has
/// not been told yet.
pub fn waiting(conn: &Connection, account_id: &str) -> Result<Vec<Operation>, StoreError> {
    query(
        conn,
        &format!(
            "SELECT {COLUMNS} FROM operations o JOIN mailboxes m ON m.id = o.mailbox_id \
             WHERE m.account_id = ?1 ORDER BY o.id"
        ),
        params![account_id],
    )
}

/// Every pending operation of a mailbox, oldest first.
pub fn pending(conn: &Connection, mailbox_id: i64) -> Result<Vec<Operation>, StoreError> {
    query(
        conn,
        &format!("SELECT {COLUMNS} FROM operations o WHERE o.mailbox_id = ?1 ORDER BY o.id"),
        params![mailbox_id],
    )
}

pub fn get(conn: &Connection, id: i64) -> Result<Option<Operation>, StoreError> {
    Ok(query(
        conn,
        &format!("SELECT {COLUMNS} FROM operations o WHERE o.id = ?1"),
        params![id],
    )?
    .into_iter()
    .next())
}

/// When the next operation of an account is due, if any is pending.
pub fn next_due_at(conn: &Connection, account_id: &str) -> Result<Option<i64>, StoreError> {
    Ok(conn.query_row(
        "SELECT MIN(o.next_attempt_at) FROM operations o JOIN mailboxes m ON m.id = o.mailbox_id \
         WHERE m.account_id = ?1",
        [account_id],
        |row| row.get(0),
    )?)
}

/// Accounts with at least one pending operation.
pub fn accounts_with_pending(conn: &Connection) -> Result<Vec<String>, StoreError> {
    let mut statement =
        conn.prepare("SELECT DISTINCT m.account_id FROM operations o JOIN mailboxes m ON m.id = o.mailbox_id")?;
    let accounts = statement.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?;
    Ok(accounts)
}

/// The server has applied it, or it can never be applied: forget it.
pub fn remove(tx: &Transaction<'_>, id: i64) -> Result<(), StoreError> {
    tx.execute("DELETE FROM operations WHERE id = ?1", [id])?;
    Ok(())
}

/// Try again at `next_attempt_at`.
pub fn retry_later(tx: &Transaction<'_>, id: i64, error: &str, next_attempt_at: i64) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE operations SET attempts = attempts + 1, last_error = ?2, next_attempt_at = ?3 WHERE id = ?1",
        params![id, error, next_attempt_at],
    )?;
    Ok(())
}

/// Make every operation of an account that waits for a retry due at `now`;
/// returns how many were waiting.
pub fn retry_all_now(tx: &Transaction<'_>, account_id: &str, now: i64) -> Result<usize, StoreError> {
    Ok(tx.execute(
        "UPDATE operations SET next_attempt_at = ?2 WHERE next_attempt_at > ?2 \
         AND mailbox_id IN (SELECT id FROM mailboxes WHERE account_id = ?1)",
        params![account_id, now],
    )?)
}

/// After a sync wrote the server's flags: re-apply what the server has not
/// been told yet, so pending actions do not appear to undo themselves
/// (ADR-0010 §2). Operations from another UIDVALIDITY are void and dropped.
pub fn reapply_pending(tx: &Transaction<'_>, mailbox_id: i64, uid_validity: u32) -> Result<(), StoreError> {
    for operation in pending(tx, mailbox_id)? {
        if operation.uid_validity != uid_validity {
            remove(tx, operation.id)?;
            continue;
        }
        match operation.kind {
            OperationKind::AddFlags | OperationKind::RemoveFlags => {
                let value = operation.kind == OperationKind::AddFlags;
                apply_locally(tx, mailbox_id, &operation.uids, &operation.flags, value)?;
            }
            OperationKind::Move => {
                crate::messages::set_moving_to(tx, mailbox_id, &operation.uids, operation.target_mailbox_id)?;
            }
            OperationKind::Delete => {
                apply_locally(tx, mailbox_id, &operation.uids, &[FlagName::Deleted], true)?;
            }
            // The source is unchanged; the label it adds waits in `label_adds`.
            OperationKind::Copy => {}
        }
    }
    Ok(())
}

/// Take `uid` out of any pending move from `mailbox_id`, dropping moves left
/// empty. Returns whether one was pending (undo before the server was told).
pub fn withdraw_move(tx: &Transaction<'_>, mailbox_id: i64, uid: u32) -> Result<bool, StoreError> {
    let mut withdrew = false;
    for operation in pending(tx, mailbox_id)? {
        if operation.kind != OperationKind::Move || !operation.uids.contains(&uid) {
            continue;
        }
        withdrew = true;
        let rest: Vec<u32> = operation.uids.iter().copied().filter(|u| *u != uid).collect();
        if rest.is_empty() {
            remove(tx, operation.id)?;
        } else {
            tx.execute(
                "UPDATE operations SET uids = ?2 WHERE id = ?1",
                params![operation.id, json(&rest)],
            )?;
        }
    }
    Ok(withdrew)
}

/// Withdraw `uid` from pending copies to `target`: a label removed again
/// before the server was told it was added. Whether one was pending.
pub fn withdraw_copy(tx: &Transaction<'_>, mailbox_id: i64, uid: u32, target: i64) -> Result<bool, StoreError> {
    let mut withdrew = false;
    for operation in pending(tx, mailbox_id)? {
        if operation.kind != OperationKind::Copy
            || operation.target_mailbox_id != Some(target)
            || !operation.uids.contains(&uid)
        {
            continue;
        }
        withdrew = true;
        let rest: Vec<u32> = operation.uids.iter().copied().filter(|u| *u != uid).collect();
        if rest.is_empty() {
            remove(tx, operation.id)?;
        } else {
            tx.execute(
                "UPDATE operations SET uids = ?2 WHERE id = ?1",
                params![operation.id, json(&rest)],
            )?;
        }
    }
    Ok(withdrew)
}

fn query(conn: &Connection, sql: &str, params: impl rusqlite::Params) -> Result<Vec<Operation>, StoreError> {
    let mut statement = conn.prepare_cached(sql)?;
    let rows = statement.query_map(params, from_row)?;
    rows.map(|row| row?).collect()
}

fn from_row(row: &Row<'_>) -> rusqlite::Result<Result<Operation, StoreError>> {
    let kind: String = row.get(3)?;
    let uids: String = row.get(4)?;
    let flags: String = row.get(5)?;
    let operation = (|| {
        Ok(Operation {
            id: row.get(0)?,
            mailbox_id: row.get(1)?,
            uid_validity: row.get(2)?,
            kind: match kind.as_str() {
                "add_flags" => OperationKind::AddFlags,
                "remove_flags" => OperationKind::RemoveFlags,
                "move" => OperationKind::Move,
                "delete" => OperationKind::Delete,
                "copy" => OperationKind::Copy,
                other => return Err(StoreError::Corrupt(format!("unknown operation {other:?}"))),
            },
            uids: serde_json::from_str(&uids).map_err(|e| StoreError::Corrupt(format!("operation uids: {e}")))?,
            flags: serde_json::from_str(&flags).map_err(|e| StoreError::Corrupt(format!("operation flags: {e}")))?,
            attempts: row.get(6)?,
            next_attempt_at: row.get(7)?,
            last_error: row.get(8)?,
            target_mailbox_id: row.get(9)?,
        })
    })();
    Ok(operation)
}

fn json<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).expect("plain data always serializes")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;
    use crate::accounts::{self, AuthKind, NewAccount, Security, Server};
    use crate::mailboxes::{self, RemoteMailbox};
    use crate::messages::{self, FlagChange, MessageFlags, NewMessage};
    use regards_core::headers::Headers;
    use regards_core::mailbox::Role;
    use regards_core::paths::DataDirs;

    async fn store_with_messages() -> (tempfile::TempDir, Store, String, i64) {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(&DataDirs::at(temp.path())).await.unwrap();
        let account = accounts::new_id();
        let id = account.clone();
        let mailbox = store
            .write(move |tx| {
                let server = Server {
                    host: "h".into(),
                    port: 993,
                    security: Security::Tls,
                };
                accounts::insert(
                    tx,
                    NewAccount {
                        id: id.clone(),
                        display_name: "A".into(),
                        email: "a@example.test".into(),
                        auth_kind: AuthKind::Password,
                        username: "a".into(),
                        secret_key: "k".into(),
                        imap: server.clone(),
                        smtp: server,
                        imap_capabilities: vec![],
                    },
                )?;
                mailboxes::reconcile(
                    tx,
                    &id,
                    &[RemoteMailbox {
                        remote_name: b"INBOX".to_vec(),
                        name: "INBOX".into(),
                        delimiter: None,
                        role: Some(Role::Inbox),
                        selectable: true,
                        attributes: vec![],
                    }],
                )?;
                let mailbox = mailboxes::list(tx, &id)?[0].id;
                let new = (1..=3)
                    .map(|uid| NewMessage {
                        uid,
                        modseq: None,
                        flags: MessageFlags::default(),
                        received_at: Some(i64::from(uid)),
                        size: None,
                        headers: Headers::default(),
                    })
                    .collect::<Vec<_>>();
                messages::upsert(tx, mailbox, &new)?;
                Ok(mailbox)
            })
            .await
            .unwrap()
            .value;
        (temp, store, account, mailbox)
    }

    #[tokio::test]
    async fn moves_show_in_the_target_at_once_and_complete_in_place() {
        let (_temp, store, account, inbox) = store_with_messages().await;
        let a = account.clone();
        let archive = store
            .write(move |tx| {
                let mut listed: Vec<RemoteMailbox> = mailboxes::list(tx, &a)?
                    .into_iter()
                    .map(|m| RemoteMailbox {
                        remote_name: m.remote_name,
                        name: m.name,
                        delimiter: m.delimiter,
                        role: m.role,
                        selectable: true,
                        attributes: vec![],
                    })
                    .collect();
                listed.push(RemoteMailbox {
                    remote_name: b"Archive".to_vec(),
                    name: "Archive".into(),
                    delimiter: None,
                    role: Some(Role::Archive),
                    selectable: true,
                    attributes: vec![],
                });
                mailboxes::reconcile(tx, &a, &listed)?;
                Ok(mailboxes::list(tx, &a)?
                    .into_iter()
                    .find(|m| m.name == "Archive")
                    .unwrap()
                    .id)
            })
            .await
            .unwrap()
            .value;
        let ids = |list: Vec<messages::Message>| list.into_iter().map(|m| m.uid).collect::<Vec<_>>();

        store
            .write(move |tx| {
                messages::set_moving_to(tx, inbox, &[1, 2], Some(archive))?;
                enqueue(
                    tx,
                    &NewOperation {
                        mailbox_id: inbox,
                        uid_validity: 7,
                        kind: OperationKind::Move,
                        uids: vec![1, 2],
                        flags: vec![],
                        target_mailbox_id: Some(archive),
                    },
                    0,
                )
            })
            .await
            .unwrap();
        assert_eq!(
            ids(store.read(move |c| messages::list(c, inbox, 10, None)).await.unwrap()),
            [3]
        );
        assert_eq!(
            ids(store.read(move |c| messages::list(c, archive, 10, None)).await.unwrap()),
            [2, 1]
        );

        // Undo before the server was told: message 2 goes back.
        store
            .write(move |tx| {
                assert!(withdraw_move(tx, inbox, 2)?);
                messages::set_moving_to(tx, inbox, &[2], None)
            })
            .await
            .unwrap();
        let still = store.read(move |c| pending(c, inbox)).await.unwrap();
        assert_eq!(still[0].uids, [1], "message 2 left the pending move");

        // The server moved message 1 and said it is UID 40 there: same row, new place.
        let before = store.read(move |c| messages::list(c, archive, 10, None)).await.unwrap()[0].id;
        store
            .write(move |tx| messages::complete_move(tx, inbox, archive, &[1], Some(&[(1, 40)])))
            .await
            .unwrap();
        let moved = store.read(move |c| messages::list(c, archive, 10, None)).await.unwrap();
        assert_eq!((moved[0].id, moved[0].uid, moved[0].moving_to), (before, 40, None));
        assert_eq!(
            ids(store.read(move |c| messages::list(c, inbox, 10, None)).await.unwrap()),
            [3, 2]
        );

        // Without COPYUID, and no Message-ID to find it by, the row goes; the next sync of the target brings it back.
        store
            .write(move |tx| {
                messages::set_moving_to(tx, inbox, &[3], Some(archive))?;
                messages::complete_move(tx, inbox, archive, &[3], None)
            })
            .await
            .unwrap();
        assert_eq!(
            ids(store.read(move |c| messages::list(c, inbox, 10, None)).await.unwrap()),
            [2]
        );
    }

    #[tokio::test]
    async fn a_move_without_copyuid_waits_in_its_target_until_the_target_s_sync_brings_it() {
        let (_temp, store, account, inbox) = store_with_messages().await;
        let archive = store
            .write(move |tx| {
                let mut listed: Vec<RemoteMailbox> = mailboxes::list(tx, &account)?
                    .into_iter()
                    .map(|m| RemoteMailbox {
                        remote_name: m.remote_name,
                        name: m.name,
                        delimiter: m.delimiter,
                        role: m.role,
                        selectable: true,
                        attributes: vec![],
                    })
                    .collect();
                listed.push(RemoteMailbox {
                    remote_name: b"Archive".to_vec(),
                    name: "Archive".into(),
                    delimiter: None,
                    role: Some(Role::Archive),
                    selectable: true,
                    attributes: vec![],
                });
                mailboxes::reconcile(tx, &account, &listed)?;
                tx.execute(
                    "UPDATE messages SET message_id_header = 'one@x' WHERE mailbox_id = ?1 AND uid = 1",
                    [inbox],
                )?;
                tx.execute(
                    "UPDATE messages SET message_id_header = 'two@x' WHERE mailbox_id = ?1 AND uid = 2",
                    [inbox],
                )?;
                Ok(mailboxes::list(tx, &account)?
                    .into_iter()
                    .find(|m| m.name == "Archive")
                    .unwrap()
                    .id)
            })
            .await
            .unwrap()
            .value;
        let arrived = |uid: u32, message_id: &str| NewMessage {
            uid,
            modseq: None,
            flags: MessageFlags::default(),
            received_at: Some(i64::from(uid)),
            size: None,
            headers: Headers {
                message_id: Some(message_id.into()),
                ..Headers::default()
            },
        };
        let shown = |mailbox: i64| {
            let store = store.clone();
            async move {
                store
                    .read(move |c| messages::list(c, mailbox, 10, None))
                    .await
                    .unwrap()
                    .into_iter()
                    .map(|m| (m.uid, m.moving_to.is_some()))
                    .collect::<Vec<_>>()
            }
        };

        // The server moved message 2 without saying its new UID: it stays shown in Archive.
        store
            .write(move |tx| {
                messages::set_moving_to(tx, inbox, &[2], Some(archive))?;
                messages::complete_move(tx, inbox, archive, &[2], None)
            })
            .await
            .unwrap();
        assert_eq!(shown(archive).await, [(2, true)]);
        let waiting = store.read(move |c| messages::list(c, archive, 10, None)).await.unwrap()[0].id;
        assert!(store.read(move |c| messages::awaits_target(c, waiting)).await.unwrap());
        // What Archive's sync looks for by Message-ID; the inbox awaits nothing.
        assert_eq!(
            store.read(move |c| messages::awaited_in(c, archive)).await.unwrap(),
            ["two@x"]
        );
        assert!(
            store
                .read(move |c| messages::awaited_in(c, inbox))
                .await
                .unwrap()
                .is_empty()
        );
        // The inbox's sync sees UID 2 gone from it: the message stays, as it is in Archive now.
        let removed = store
            .write(move |tx| messages::delete_uids(tx, inbox, &[2]))
            .await
            .unwrap()
            .value;
        assert_eq!(removed, 0);
        assert_eq!(shown(archive).await, [(2, true)]);
        // A search by its Message-ID may also bring a longer one ending like
        // it: that one does not take its place.
        let near = arrived(45, "xtwo@x");
        store
            .write(move |tx| messages::upsert(tx, archive, &[near]))
            .await
            .unwrap();
        assert!(store.read(move |c| messages::awaits_target(c, waiting)).await.unwrap());
        store
            .write(move |tx| messages::delete_uids(tx, archive, &[45]))
            .await
            .unwrap();
        // Archive's sync brings it, as UID 50: it takes the waiting one's place.
        let two = arrived(50, "two@x");
        store
            .write(move |tx| messages::upsert(tx, archive, &[two]))
            .await
            .unwrap();
        assert_eq!(shown(archive).await, [(50, false)]);
        assert!(
            store
                .read(move |c| messages::awaited_in(c, archive))
                .await
                .unwrap()
                .is_empty()
        );

        // A sync of Archive already fetched message 1 there: the moved row goes at once.
        let one = arrived(60, "one@x");
        store
            .write(move |tx| {
                messages::upsert(tx, archive, &[one])?;
                messages::set_moving_to(tx, inbox, &[1], Some(archive))?;
                messages::complete_move(tx, inbox, archive, &[1], None)
            })
            .await
            .unwrap();
        assert_eq!(shown(archive).await, [(60, false), (50, false)]);
        assert_eq!(shown(inbox).await, [(3, false)]);
    }

    #[tokio::test]
    async fn enqueue_due_retry_and_remove() {
        let (_temp, store, account, mailbox) = store_with_messages().await;
        let operation = NewOperation {
            mailbox_id: mailbox,
            uid_validity: 7,
            kind: OperationKind::AddFlags,
            uids: vec![1, 2],
            flags: vec![FlagName::Seen],
            target_mailbox_id: None,
        };
        let id = store.write(move |tx| enqueue(tx, &operation, 100)).await.unwrap().value;

        let a = account.clone();
        let due_now = store.read(move |conn| due(conn, &a, 100)).await.unwrap();
        assert_eq!(due_now.len(), 1);
        assert_eq!(due_now[0].uids, [1, 2]);
        assert_eq!(due_now[0].flags, [FlagName::Seen]);

        store
            .write(move |tx| retry_later(tx, id, "offline", 500))
            .await
            .unwrap();
        let a = account.clone();
        assert!(store.read(move |conn| due(conn, &a, 499)).await.unwrap().is_empty());
        let a = account.clone();
        assert_eq!(store.read(move |conn| next_due_at(conn, &a)).await.unwrap(), Some(500));
        assert_eq!(
            store.read(accounts_with_pending).await.unwrap(),
            std::slice::from_ref(&account)
        );

        // Back online: what waited is due at once.
        let a = account.clone();
        assert_eq!(
            store.write(move |tx| retry_all_now(tx, &a, 200)).await.unwrap().value,
            1
        );
        let a = account.clone();
        assert_eq!(store.read(move |conn| next_due_at(conn, &a)).await.unwrap(), Some(200));
        let a = account.clone();
        assert_eq!(
            store.write(move |tx| retry_all_now(tx, &a, 200)).await.unwrap().value,
            0
        );

        store.write(move |tx| remove(tx, id)).await.unwrap();
        let a = account.clone();
        assert_eq!(store.read(move |conn| next_due_at(conn, &a)).await.unwrap(), None);
    }

    #[tokio::test]
    async fn pending_actions_survive_a_sync_that_brings_older_server_flags() {
        let (_temp, store, _account, mailbox) = store_with_messages().await;
        // The user marks message 1 read: local change plus a pending operation.
        store
            .write(move |tx| {
                apply_locally(tx, mailbox, &[1], &[FlagName::Seen], true)?;
                enqueue(
                    tx,
                    &NewOperation {
                        mailbox_id: mailbox,
                        uid_validity: 7,
                        kind: OperationKind::AddFlags,
                        uids: vec![1],
                        flags: vec![FlagName::Seen],
                        target_mailbox_id: None,
                    },
                    0,
                )
            })
            .await
            .unwrap();

        // A sync arrives before the server was told: it still says unread.
        store
            .write(move |tx| {
                messages::apply_flags(
                    tx,
                    mailbox,
                    &[FlagChange {
                        uid: 1,
                        modseq: None,
                        flags: MessageFlags::default(),
                    }],
                )?;
                reapply_pending(tx, mailbox, 7)
            })
            .await
            .unwrap();
        let listed = store
            .read(move |conn| messages::list(conn, mailbox, 10, None))
            .await
            .unwrap();
        assert!(
            listed.iter().find(|m| m.uid == 1).unwrap().flags.seen,
            "the action is not undone"
        );

        // After a UIDVALIDITY change the operation is void and dropped.
        store.write(move |tx| reapply_pending(tx, mailbox, 8)).await.unwrap();
        assert!(store.read(move |conn| pending(conn, mailbox)).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn messages_being_deleted_disappear_at_once_and_stay_hidden_through_a_sync() {
        let (_temp, store, _account, mailbox) = store_with_messages().await;
        let uids = |list: Vec<messages::Message>| list.into_iter().map(|m| m.uid).collect::<Vec<_>>();
        store
            .write(move |tx| {
                apply_locally(tx, mailbox, &[2], &[FlagName::Deleted], true)?;
                enqueue(
                    tx,
                    &NewOperation {
                        mailbox_id: mailbox,
                        uid_validity: 7,
                        kind: OperationKind::Delete,
                        uids: vec![2],
                        flags: vec![],
                        target_mailbox_id: None,
                    },
                    0,
                )
            })
            .await
            .unwrap();
        assert_eq!(
            uids(store.read(move |c| messages::list(c, mailbox, 10, None)).await.unwrap()),
            [3, 1]
        );
        assert_eq!(
            store.read(move |c| pending(c, mailbox)).await.unwrap()[0].kind,
            OperationKind::Delete
        );

        // The server has not deleted it yet and a sync says so: it stays hidden.
        store
            .write(move |tx| {
                messages::apply_flags(
                    tx,
                    mailbox,
                    &[FlagChange {
                        uid: 2,
                        modseq: None,
                        flags: MessageFlags::default(),
                    }],
                )?;
                reapply_pending(tx, mailbox, 7)
            })
            .await
            .unwrap();
        assert_eq!(
            uids(store.read(move |c| messages::list(c, mailbox, 10, None)).await.unwrap()),
            [3, 1]
        );
    }
}

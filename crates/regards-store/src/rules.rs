//! Folder rules: automatic sorting of incoming inbox mail into folders,
//! kept on this device in `position` order per account.

use crate::StoreError;
use regards_core::rules::{Condition, MatchMode};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use std::collections::HashSet;

/// A stored folder rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub id: i64,
    pub account_id: String,
    pub name: String,
    pub enabled: bool,
    pub match_mode: MatchMode,
    pub conditions: Vec<Condition>,
    /// `None` once the folder is gone: the rule waits for another.
    pub target_mailbox_id: Option<i64>,
    pub mark_read: bool,
    pub position: i64,
    pub updated_at: i64,
}

/// What a rule says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fields {
    pub account_id: String,
    pub name: String,
    pub enabled: bool,
    pub match_mode: MatchMode,
    pub conditions: Vec<Condition>,
    pub target_mailbox_id: i64,
    pub mark_read: bool,
}

const COLUMNS: &str = "id, account_id, name, enabled, match_mode, conditions_json, \
    target_mailbox_id, mark_read, position, updated_at";

fn from_row(row: &Row<'_>) -> rusqlite::Result<Rule> {
    let mode_text: String = row.get(4)?;
    let match_mode = MatchMode::parse(&mode_text).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            4,
            rusqlite::types::Type::Text,
            format!("unknown match_mode {mode_text:?}").into(),
        )
    })?;
    let conditions_text: String = row.get(5)?;
    let conditions: Vec<Condition> = serde_json::from_str(&conditions_text)
        .map_err(|error| rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(error)))?;
    Ok(Rule {
        id: row.get(0)?,
        account_id: row.get(1)?,
        name: row.get(2)?,
        enabled: row.get::<_, i64>(3)? != 0,
        match_mode,
        conditions,
        target_mailbox_id: row.get(6)?,
        mark_read: row.get::<_, i64>(7)? != 0,
        position: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

/// The rules in `rows`. One this version cannot read (a mode or a field a
/// later version added) is left out, so it never stops a sync.
fn readable(rows: impl Iterator<Item = rusqlite::Result<Rule>>) -> Result<Vec<Rule>, StoreError> {
    let mut rules = Vec::new();
    for row in rows {
        match row {
            Ok(rule) => rules.push(rule),
            Err(rusqlite::Error::FromSqlConversionFailure(..)) => {
                tracing::warn!("left out a folder rule this version cannot read");
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(rules)
}

fn conditions_json(conditions: &[Condition]) -> String {
    serde_json::to_string(conditions).expect("conditions always serialize")
}

/// Rules of one account (or every account when `None`), in priority order.
pub fn list(conn: &Connection, account_id: Option<&str>) -> Result<Vec<Rule>, StoreError> {
    match account_id {
        Some(account_id) => {
            let mut statement = conn.prepare_cached(&format!(
                "SELECT {COLUMNS} FROM rules WHERE account_id = ?1 ORDER BY position, id"
            ))?;
            readable(statement.query_map([account_id], from_row)?)
        }
        None => {
            let mut statement = conn.prepare_cached(&format!(
                "SELECT {COLUMNS} FROM rules ORDER BY account_id, position, id"
            ))?;
            readable(statement.query_map([], from_row)?)
        }
    }
}

/// Enabled rules of one account, in priority order.
pub fn list_enabled(conn: &Connection, account_id: &str) -> Result<Vec<Rule>, StoreError> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM rules WHERE account_id = ?1 AND enabled = 1 ORDER BY position, id"
    ))?;
    readable(statement.query_map([account_id], from_row)?)
}

pub fn get(conn: &Connection, id: i64) -> Result<Option<Rule>, StoreError> {
    Ok(conn
        .query_row(&format!("SELECT {COLUMNS} FROM rules WHERE id = ?1"), [id], from_row)
        .optional()?)
}

/// Add a rule last in its account's order.
pub fn add(tx: &Transaction<'_>, fields: &Fields, now: i64) -> Result<i64, StoreError> {
    tx.execute(
        "INSERT INTO rules (account_id, name, enabled, match_mode, conditions_json, target_mailbox_id, \
         mark_read, position, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, \
                 (SELECT COALESCE(MAX(position), -1) + 1 FROM rules WHERE account_id = ?1), ?8, ?8)",
        params![
            fields.account_id,
            fields.name,
            i64::from(fields.enabled),
            fields.match_mode.as_str(),
            conditions_json(&fields.conditions),
            fields.target_mailbox_id,
            i64::from(fields.mark_read),
            now,
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

/// Update an existing rule; `false` if there is no such rule (or it belongs to another account).
pub fn update(tx: &Transaction<'_>, id: i64, fields: &Fields, now: i64) -> Result<bool, StoreError> {
    Ok(tx.execute(
        "UPDATE rules SET name = ?3, enabled = ?4, match_mode = ?5, conditions_json = ?6, \
         target_mailbox_id = ?7, mark_read = ?8, updated_at = ?9 \
         WHERE id = ?1 AND account_id = ?2",
        params![
            id,
            fields.account_id,
            fields.name,
            i64::from(fields.enabled),
            fields.match_mode.as_str(),
            conditions_json(&fields.conditions),
            fields.target_mailbox_id,
            i64::from(fields.mark_read),
            now,
        ],
    )? == 1)
}

/// Put an account's rules in this order; any not listed keep theirs afterwards.
pub fn reorder(tx: &Transaction<'_>, account_id: &str, ids: &[i64]) -> Result<(), StoreError> {
    let existing = list(tx, Some(account_id))?;
    let known: Vec<i64> = existing.into_iter().map(|rule| rule.id).collect();
    let ordered: Vec<i64> = ids
        .iter()
        .copied()
        .filter(|id| known.contains(id))
        .chain(known.iter().copied().filter(|id| !ids.contains(id)))
        .collect();
    let mut statement = tx.prepare_cached("UPDATE rules SET position = ?2 WHERE id = ?1 AND account_id = ?3")?;
    for (position, id) in ordered.into_iter().enumerate() {
        statement.execute(params![id, position as i64, account_id])?;
    }
    Ok(())
}

/// `false` if there is no such rule.
pub fn remove(tx: &Transaction<'_>, id: i64) -> Result<bool, StoreError> {
    Ok(tx.execute("DELETE FROM rules WHERE id = ?1", [id])? == 1)
}

/// Of `message_ids`, those a rule already sorted in `account_id`.
pub fn sorted_before(
    conn: &Connection,
    account_id: &str,
    message_ids: &[String],
) -> Result<HashSet<String>, StoreError> {
    if message_ids.is_empty() {
        return Ok(HashSet::new());
    }
    let mut statement = conn.prepare_cached(
        "SELECT message_id FROM rule_sorted \
         WHERE account_id = ?1 AND message_id IN (SELECT value FROM json_each(?2))",
    )?;
    let ids = serde_json::to_string(message_ids).expect("strings serialize");
    let found = statement
        .query_map(params![account_id, ids], |row| row.get(0))?
        .collect::<Result<HashSet<String>, _>>()?;
    Ok(found)
}

/// A rule sorted these messages: they are not sorted again.
pub fn note_sorted(tx: &Transaction<'_>, account_id: &str, message_ids: &[String], now: i64) -> Result<(), StoreError> {
    let mut statement =
        tx.prepare_cached("INSERT OR IGNORE INTO rule_sorted (account_id, message_id, sorted_at) VALUES (?1, ?2, ?3)")?;
    for id in message_ids {
        statement.execute(params![account_id, id, now])?;
    }
    Ok(())
}

/// Of `message_ids`, those the account of `mailbox_id` holds in another of
/// its folders: put in this one (moved, restored from Trash), not new mail.
/// Gmail's All Mail and a flagged view hold every message, so they don't count.
pub fn held_elsewhere(
    conn: &Connection,
    mailbox_id: i64,
    message_ids: &[String],
) -> Result<HashSet<String>, StoreError> {
    if message_ids.is_empty() {
        return Ok(HashSet::new());
    }
    let mut statement = conn.prepare_cached(
        "SELECT DISTINCT m.message_id_header FROM messages m JOIN mailboxes b ON b.id = m.mailbox_id \
         WHERE b.account_id = (SELECT account_id FROM mailboxes WHERE id = ?1) AND m.mailbox_id != ?1 \
         AND (b.role IS NULL OR b.role NOT IN ('all', 'flagged')) \
         AND m.message_id_header IN (SELECT value FROM json_each(?2))",
    )?;
    let ids = serde_json::to_string(message_ids).expect("strings serialize");
    let found = statement
        .query_map(params![mailbox_id, ids], |row| row.get(0))?
        .collect::<Result<HashSet<String>, _>>()?;
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;
    use crate::accounts::{self, AuthKind, NewAccount, Security, Server};
    use crate::mailboxes::{self, RemoteMailbox};
    use regards_core::mailbox::Role;
    use regards_core::paths::DataDirs;
    use regards_core::rules::{Field, Operator};

    async fn setup() -> (tempfile::TempDir, Store, i64, i64) {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(&DataDirs::at(temp.path())).await.unwrap();
        let (receipts, news) = store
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
                mailboxes::reconcile(
                    tx,
                    "a1",
                    &[
                        RemoteMailbox {
                            remote_name: b"INBOX".to_vec(),
                            name: "INBOX".into(),
                            delimiter: Some('/'),
                            role: Some(Role::Inbox),
                            selectable: true,
                            attributes: vec![],
                        },
                        RemoteMailbox {
                            remote_name: b"Receipts".to_vec(),
                            name: "Receipts".into(),
                            delimiter: Some('/'),
                            role: None,
                            selectable: true,
                            attributes: vec![],
                        },
                        RemoteMailbox {
                            remote_name: b"News".to_vec(),
                            name: "News".into(),
                            delimiter: Some('/'),
                            role: None,
                            selectable: true,
                            attributes: vec![],
                        },
                    ],
                )?;
                let folders = mailboxes::list(tx, "a1")?;
                let find = |name: &str| folders.iter().find(|m| m.name == name).unwrap().id;
                Ok((find("Receipts"), find("News")))
            })
            .await
            .unwrap()
            .value;
        (temp, store, receipts, news)
    }

    fn rule_fields(name: &str, target: i64, enabled: bool) -> Fields {
        Fields {
            account_id: "a1".into(),
            name: name.into(),
            enabled,
            match_mode: MatchMode::All,
            conditions: vec![Condition {
                field: Field::Subject,
                op: Operator::Contains,
                value: name.into(),
            }],
            target_mailbox_id: target,
            mark_read: false,
        }
    }

    #[tokio::test]
    async fn rules_keep_order_update_reorder_and_outlive_their_folder() {
        let (_temp, store, receipts, news) = setup().await;
        let (first, second) = store
            .write(move |tx| {
                let a = add(tx, &rule_fields("Invoice", receipts, true), 1)?;
                let b = add(tx, &rule_fields("Digest", news, false), 2)?;
                Ok((a, b))
            })
            .await
            .unwrap()
            .value;

        let all = store.read(|c| list(c, Some("a1"))).await.unwrap();
        assert_eq!(all.iter().map(|r| r.id).collect::<Vec<_>>(), [first, second]);
        let enabled = store.read(|c| list_enabled(c, "a1")).await.unwrap();
        assert_eq!(enabled.iter().map(|r| r.id).collect::<Vec<_>>(), [first]);

        // Reorder puts second before first.
        store
            .write(move |tx| reorder(tx, "a1", &[second, first]))
            .await
            .unwrap();
        let all = store.read(|c| list(c, Some("a1"))).await.unwrap();
        assert_eq!(all.iter().map(|r| r.id).collect::<Vec<_>>(), [second, first]);

        // Update toggles enabled and mark_read.
        let mut updated = rule_fields("Weekly Digest", news, true);
        updated.mark_read = true;
        updated.match_mode = MatchMode::Any;
        assert!(
            store
                .write(move |tx| update(tx, second, &updated, 5))
                .await
                .unwrap()
                .value
        );
        let got = store.read(move |c| get(c, second)).await.unwrap().unwrap();
        assert_eq!(
            (got.name.as_str(), got.enabled, got.mark_read, got.match_mode),
            ("Weekly Digest", true, true, MatchMode::Any)
        );

        // A folder gone (deleted, or renamed in webmail): its rule stays, waiting for another.
        store
            .write(move |tx| Ok(tx.execute("DELETE FROM mailboxes WHERE id = ?1", [news])?))
            .await
            .unwrap();
        let remaining = store.read(|c| list(c, Some("a1"))).await.unwrap();
        assert_eq!(remaining.iter().map(|r| r.id).collect::<Vec<_>>(), [second, first]);
        assert_eq!(remaining[0].target_mailbox_id, None);
        assert_eq!(remaining[1].target_mailbox_id, Some(receipts));

        assert!(store.write(move |tx| remove(tx, first)).await.unwrap().value);
        assert!(!store.write(move |tx| remove(tx, first)).await.unwrap().value);
    }

    #[tokio::test]
    async fn a_rule_this_version_cannot_read_is_left_out() {
        let (_temp, store, receipts, _) = setup().await;
        let id = store
            .write(move |tx| add(tx, &rule_fields("Invoice", receipts, true), 1))
            .await
            .unwrap()
            .value;
        store
            .write(move |tx| {
                // As a later version could write them: another mode, another field.
                tx.execute("UPDATE rules SET match_mode = 'most' WHERE id = 1", [])?;
                add(tx, &rule_fields("Later", receipts, true), 2)?;
                Ok(tx.execute(
                    "UPDATE rules SET conditions_json = '[{\"field\":\"reply_to\",\"op\":\"contains\",\"value\":\"x\"}]' WHERE id = 2",
                    [],
                )?)
            })
            .await
            .unwrap();
        assert_eq!(id, 1);
        assert!(store.read(|c| list_enabled(c, "a1")).await.unwrap().is_empty());
        assert!(store.read(|c| list(c, Some("a1"))).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn sorted_messages_are_remembered_per_account() {
        let (_temp, store, _, _) = setup().await;
        let ids = vec!["<a@x>".to_owned(), "<b@x>".to_owned()];
        store.write(move |tx| note_sorted(tx, "a1", &ids, 5)).await.unwrap();
        let asked = vec!["<a@x>".to_owned(), "<c@x>".to_owned()];
        let found = store.read(move |c| sorted_before(c, "a1", &asked)).await.unwrap();
        assert_eq!(found, HashSet::from(["<a@x>".to_owned()]));
    }
}

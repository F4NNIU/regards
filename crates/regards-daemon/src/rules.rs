//! Folder rules: sort incoming inbox mail into folders automatically, and
//! apply rules on demand to mail already in the inbox. `ui` only.

use crate::State;
use crate::actions::{self, FlagUndo};
use crate::compose::now_ms;
use regards_core::headers::Person;
use regards_core::mailbox::Role;
use regards_core::rules::{self as matcher, Candidate, Condition};
use regards_ipc::protocol::{
    RpcError, RuleListParams, RuleListResult, RuleRef, RuleReorderParams, RuleRunParams, RuleRunResult, RuleSaveParams,
    RuleView, codes,
};
use regards_store::operations::FlagName;
use regards_store::rules::{self, Fields, Rule};
use regards_store::{StoreError, accounts, mailboxes};
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

const MAX_NAME: usize = 200;
const MAX_CONDITIONS: usize = 20;
const MAX_VALUE: usize = 500;

pub(crate) async fn list(state: &State, params: RuleListParams) -> Result<Value, RpcError> {
    let account_id = params.account_id;
    let found = state
        .store
        .read(move |conn| rules::list(conn, account_id.as_deref()))
        .await
        .map_err(crate::session::internal)?;
    Ok(json!(RuleListResult {
        rules: found.into_iter().map(view).collect(),
    }))
}

pub(crate) async fn save(state: &State, params: RuleSaveParams) -> Result<Value, RpcError> {
    let name = params.name.trim().to_owned();
    if name.is_empty() || name.len() > MAX_NAME {
        return Err(RpcError::new(codes::INVALID_PARAMS, "give the rule a name"));
    }
    if params.conditions.is_empty() || params.conditions.len() > MAX_CONDITIONS {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            format!("give 1 to {MAX_CONDITIONS} conditions"),
        ));
    }
    let mut conditions = Vec::with_capacity(params.conditions.len());
    for condition in params.conditions {
        let value = condition.value.trim().to_owned();
        if value.is_empty() || value.len() > MAX_VALUE {
            return Err(RpcError::new(
                codes::INVALID_PARAMS,
                "every condition needs text to match",
            ));
        }
        conditions.push(Condition {
            field: condition.field,
            op: condition.op,
            value,
        });
    }

    let fields = Fields {
        account_id: params.account_id,
        name,
        enabled: params.enabled,
        match_mode: params.match_mode,
        conditions,
        target_mailbox_id: params.target_mailbox_id,
        mark_read: params.mark_read,
    };
    let (id, now) = (params.id, now_ms());
    let saved = state
        .store
        .write(move |tx| {
            if accounts::get(tx, &fields.account_id)?.is_none() {
                return Err(StoreError::Conflict("no such account".into()));
            }
            let target = mailboxes::get(tx, fields.target_mailbox_id)?
                .ok_or_else(|| StoreError::Conflict("no such folder".into()))?;
            if target.account_id != fields.account_id {
                return Err(StoreError::Conflict(
                    "choose a folder that belongs to this account".into(),
                ));
            }
            if !target.selectable {
                return Err(StoreError::Conflict(format!("{} cannot hold messages", target.name)));
            }
            if target.role == Some(Role::Inbox) {
                return Err(StoreError::Conflict("choose a folder other than the inbox".into()));
            }
            let id = match id {
                None => rules::add(tx, &fields, now)?,
                Some(id) if rules::update(tx, id, &fields, now)? => id,
                Some(_) => return Err(StoreError::Conflict("no such rule".into())),
            };
            rules::get(tx, id)?.ok_or_else(|| StoreError::Conflict("no such rule".into()))
        })
        .await
        .map_err(conflict)?;
    Ok(json!(view(saved.value)))
}

pub(crate) async fn remove(state: &State, params: RuleRef) -> Result<Value, RpcError> {
    let id = params.id;
    let removed = state
        .store
        .write(move |tx| rules::remove(tx, id))
        .await
        .map_err(crate::session::internal)?
        .value;
    if !removed {
        return Err(RpcError::new(codes::NOT_FOUND, "no such rule"));
    }
    Ok(json!({ "removed": true }))
}

pub(crate) async fn reorder(state: &State, params: RuleReorderParams) -> Result<Value, RpcError> {
    let (account_id, ids) = (params.account_id, params.ids);
    state
        .store
        .write(move |tx| {
            if accounts::get(tx, &account_id)?.is_none() {
                return Err(StoreError::Conflict("no such account".into()));
            }
            rules::reorder(tx, &account_id, &ids)
        })
        .await
        .map_err(conflict)?;
    Ok(json!({ "reordered": true }))
}

/// Apply enabled rules (or one named rule) to messages currently sitting in the
/// account's inbox, with undo.
pub(crate) async fn run(state: &Arc<State>, params: RuleRunParams) -> Result<Value, RpcError> {
    let (account_id, rule_id, now) = (params.account_id, params.rule_id, now_ms());
    let committed = state
        .store
        .write(move |tx| {
            if accounts::get(tx, &account_id)?.is_none() {
                return Err(StoreError::Conflict("no such account".into()));
            }
            let folders = mailboxes::list(tx, &account_id)?;
            let Some(inbox) = folders.iter().find(|folder| folder.role == Some(Role::Inbox)) else {
                return Ok((0, 0, None, BTreeSet::new()));
            };
            let selectable: HashSet<i64> = folders
                .iter()
                .filter(|folder| folder.selectable && folder.id != inbox.id)
                .map(|folder| folder.id)
                .collect();
            let (active, single_name): (Vec<Rule>, Option<String>) = match rule_id {
                Some(id) => {
                    let rule = rules::get(tx, id)?
                        .filter(|rule| rule.account_id == account_id)
                        .ok_or_else(|| StoreError::Conflict("no such rule".into()))?;
                    let name = rule.name.clone();
                    (vec![rule], Some(name))
                }
                None => (rules::list_enabled(tx, &account_id)?, None),
            };
            let active: Vec<Rule> = active
                .into_iter()
                .filter(|rule| {
                    rule.target_mailbox_id
                        .is_some_and(|target| selectable.contains(&target))
                })
                .collect();
            if active.is_empty() {
                return Ok((0, 0, None, BTreeSet::new()));
            }

            let inbox_messages = load_inbox_candidates(tx, inbox.id)?;
            let (move_requests, flag_wanted) = evaluate(&active, &inbox_messages);
            let matched = move_requests.len();
            if move_requests.is_empty() {
                return Ok((0, 0, None, BTreeSet::new()));
            }

            // Mark read before moving so the IMAP queue marks the source UID \Seen first.
            let (flag_undo, mut accounts) = actions::change_flags(tx, &flag_wanted, now)?;
            let (moved, move_inverse, move_accounts) = actions::plan_moves(tx, &move_requests, now)?;
            accounts.extend(move_accounts);
            let sorted = sorted_ids(&inbox_messages, &move_requests);
            rules::note_sorted(tx, &account_id, &sorted, now)?;

            let undo = if moved > 0 {
                let base = match single_name {
                    Some(name) => format!("Applied rule “{name}”"),
                    None => "Sorted by rules".to_owned(),
                };
                let description = if moved == 1 {
                    base
                } else {
                    format!("{base} ({moved} messages)")
                };
                Some(actions::record_rule_undo(
                    tx,
                    &description,
                    move_inverse,
                    &move_requests,
                    flag_undo,
                    now,
                )?)
            } else {
                None
            };
            Ok((matched, moved, undo, accounts))
        })
        .await
        .map_err(conflict)?;

    let (matched, moved, undo, accounts) = committed.value;
    for account in accounts {
        state.queue.wake(state, &account);
    }
    Ok(json!(RuleRunResult { matched, moved, undo }))
}

/// Apply the account's enabled folder rules to newly synced inbox messages.
/// Not to one put back in the inbox: `held` (from [`rules::held_elsewhere`],
/// read before the sync stored its rows) names those another folder holds,
/// and one a rule sorted before stays too. Returns the accounts whose
/// operation queue should be woken.
pub(crate) fn apply_new(
    tx: &Transaction<'_>,
    mailbox_id: i64,
    uids: &[u32],
    held: &HashSet<String>,
    now: i64,
) -> Result<BTreeSet<String>, StoreError> {
    if uids.is_empty() {
        return Ok(BTreeSet::new());
    }
    let Some(inbox) = mailboxes::get(tx, mailbox_id)?.filter(|folder| folder.role == Some(Role::Inbox)) else {
        return Ok(BTreeSet::new());
    };
    let active = rules::list_enabled(tx, &inbox.account_id)?;
    if active.is_empty() {
        return Ok(BTreeSet::new());
    }
    let selectable: HashSet<i64> = mailboxes::list(tx, &inbox.account_id)?
        .into_iter()
        .filter(|folder| folder.selectable && folder.id != inbox.id)
        .map(|folder| folder.id)
        .collect();
    let active: Vec<Rule> = active
        .into_iter()
        .filter(|rule| {
            rule.target_mailbox_id
                .is_some_and(|target| selectable.contains(&target))
        })
        .collect();
    if active.is_empty() {
        return Ok(BTreeSet::new());
    }

    let candidates = load_uid_candidates(tx, mailbox_id, uids)?;
    let ids: Vec<String> = candidates.iter().filter_map(|c| c.message_id.clone()).collect();
    let before = rules::sorted_before(tx, &inbox.account_id, &ids)?;
    let candidates: Vec<StoredCandidate> = candidates
        .into_iter()
        .filter(|c| {
            c.message_id
                .as_ref()
                .is_none_or(|id| !held.contains(id) && !before.contains(id))
        })
        .collect();
    let (move_requests, flag_wanted) = evaluate(&active, &candidates);
    if move_requests.is_empty() {
        return Ok(BTreeSet::new());
    }

    let (_, mut accounts) = actions::change_flags(tx, &flag_wanted, now)?;
    let (_, _, move_accounts) = actions::plan_moves(tx, &move_requests, now)?;
    accounts.extend(move_accounts);
    rules::note_sorted(tx, &inbox.account_id, &sorted_ids(&candidates, &move_requests), now)?;
    Ok(accounts)
}

/// The Message-IDs of the candidates a rule moves.
fn sorted_ids(candidates: &[StoredCandidate], moves: &[(i64, i64)]) -> Vec<String> {
    candidates
        .iter()
        .filter(|c| moves.iter().any(|(id, _)| *id == c.id))
        .filter_map(|c| c.message_id.clone())
        .collect()
}

struct StoredCandidate {
    id: i64,
    message_id: Option<String>,
    subject: String,
    from: Option<Person>,
    to: Vec<Person>,
    cc: Vec<Person>,
}

fn evaluate(rules: &[Rule], candidates: &[StoredCandidate]) -> (Vec<(i64, i64)>, Vec<FlagUndo>) {
    let mut moves = Vec::new();
    let mut flags = Vec::new();
    for item in candidates {
        let candidate = Candidate {
            from: item.from.as_ref(),
            to: &item.to,
            cc: &item.cc,
            subject: &item.subject,
        };
        if let Some(rule) = rules
            .iter()
            .find(|rule| matcher::matches(rule.match_mode, &rule.conditions, &candidate))
        {
            let Some(target) = rule.target_mailbox_id else {
                continue;
            };
            moves.push((item.id, target));
            if rule.mark_read {
                flags.push((item.id, FlagName::Seen, true));
            }
        }
    }
    (moves, flags)
}

fn decode_candidate(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredCandidate> {
    let from_name: Option<String> = row.get(2)?;
    let from_address: Option<String> = row.get(3)?;
    let from = if from_name.is_some() || from_address.is_some() {
        Some(Person {
            name: from_name,
            address: from_address,
        })
    } else {
        None
    };
    let people = |at: usize| -> rusqlite::Result<Vec<Person>> {
        let text: String = row.get(at)?;
        Ok(serde_json::from_str(&text).unwrap_or_default())
    };
    Ok(StoredCandidate {
        id: row.get(0)?,
        subject: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
        from,
        to: people(4)?,
        cc: people(5)?,
        message_id: row.get(6)?,
    })
}

fn load_inbox_candidates(tx: &Transaction<'_>, inbox_id: i64) -> Result<Vec<StoredCandidate>, StoreError> {
    let mut statement = tx.prepare_cached(
        "SELECT id, subject, from_name, from_address, to_json, cc_json, message_id_header \
         FROM messages \
         WHERE mailbox_id = ?1 AND deleted = 0 AND moving_to IS NULL \
         ORDER BY received_at DESC, id DESC",
    )?;
    let rows = statement.query_map([inbox_id], decode_candidate)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn load_uid_candidates(
    tx: &Transaction<'_>,
    mailbox_id: i64,
    uids: &[u32],
) -> Result<Vec<StoredCandidate>, StoreError> {
    let mut statement = tx.prepare_cached(
        "SELECT id, subject, from_name, from_address, to_json, cc_json, message_id_header \
         FROM messages \
         WHERE mailbox_id = ?1 AND uid = ?2 AND deleted = 0 AND moving_to IS NULL",
    )?;
    let mut found = Vec::new();
    for uid in uids {
        if let Some(candidate) = statement
            .query_row(params![mailbox_id, uid], decode_candidate)
            .optional()?
        {
            found.push(candidate);
        }
    }
    Ok(found)
}

fn conflict(error: StoreError) -> RpcError {
    match error {
        StoreError::Conflict(message) => RpcError::new(codes::CONFLICT, message),
        other => crate::session::internal(other),
    }
}

fn view(rule: Rule) -> RuleView {
    RuleView {
        id: rule.id,
        account_id: rule.account_id,
        name: rule.name,
        enabled: rule.enabled,
        match_mode: rule.match_mode,
        conditions: rule.conditions,
        target_mailbox_id: rule.target_mailbox_id,
        mark_read: rule.mark_read,
        position: rule.position,
        updated_at: rule.updated_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use regards_core::headers::Headers;
    use regards_core::paths::DataDirs;
    use regards_core::rules::{Field, MatchMode, Operator};
    use regards_store::Store;
    use regards_store::accounts::{AuthKind, NewAccount, Security, Server};
    use regards_store::mailboxes::{RemoteMailbox, SyncPoint};
    use regards_store::messages::{self, MessageFlags, NewMessage};
    use regards_store::operations::{self, OperationKind};

    fn mail(uid: u32, from: &str, subject: &str) -> NewMessage {
        NewMessage {
            uid,
            modseq: None,
            flags: MessageFlags::default(),
            received_at: Some(1_000 + i64::from(uid)),
            size: Some(128),
            headers: Headers {
                subject: subject.into(),
                from: Some(Person {
                    name: None,
                    address: Some(from.into()),
                }),
                message_id: Some(format!("m{uid}@example.test")),
                ..Headers::default()
            },
        }
    }

    #[tokio::test]
    async fn apply_new_sorts_inbox_mail_in_priority_order_and_marks_read() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(&DataDirs::at(temp.path())).await.unwrap();
        let (inbox, receipts, alerts) = store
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
                            remote_name: b"Junk".to_vec(),
                            name: "Junk".into(),
                            delimiter: Some('/'),
                            role: Some(Role::Junk),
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
                            remote_name: b"Alerts".to_vec(),
                            name: "Alerts".into(),
                            delimiter: Some('/'),
                            role: None,
                            selectable: true,
                            attributes: vec![],
                        },
                        RemoteMailbox {
                            remote_name: b"All Mail".to_vec(),
                            name: "All Mail".into(),
                            delimiter: Some('/'),
                            role: Some(Role::All),
                            selectable: true,
                            attributes: vec![],
                        },
                    ],
                )?;
                let folders = mailboxes::list(tx, "a1")?;
                let find = |name: &str| folders.iter().find(|m| m.name == name).unwrap().id;
                let inbox = find("INBOX");
                // Gmail's All Mail holds a copy of every message: not put back.
                messages::upsert(tx, find("All Mail"), &[mail(1, "billing@cloud.example", "May Invoice")])?;
                let receipts = find("Receipts");
                let alerts = find("Alerts");
                mailboxes::set_sync_point(
                    tx,
                    inbox,
                    SyncPoint {
                        uid_validity: 7,
                        uid_next: Some(10),
                        highest_modseq: None,
                        synced_at: 100,
                    },
                )?;
                // Rule 1 (higher priority): billing + invoice -> Receipts, mark read.
                rules::add(
                    tx,
                    &Fields {
                        account_id: "a1".into(),
                        name: "Invoices".into(),
                        enabled: true,
                        match_mode: MatchMode::All,
                        conditions: vec![
                            Condition {
                                field: Field::From,
                                op: Operator::EndsWith,
                                value: "@cloud.example".into(),
                            },
                            Condition {
                                field: Field::Subject,
                                op: Operator::Contains,
                                value: "invoice".into(),
                            },
                        ],
                        target_mailbox_id: receipts,
                        mark_read: true,
                    },
                    1,
                )?;
                // Rule 2 (lower priority): anything from @cloud.example -> Alerts.
                rules::add(
                    tx,
                    &Fields {
                        account_id: "a1".into(),
                        name: "Cloud alerts".into(),
                        enabled: true,
                        match_mode: MatchMode::Any,
                        conditions: vec![Condition {
                            field: Field::From,
                            op: Operator::EndsWith,
                            value: "@cloud.example".into(),
                        }],
                        target_mailbox_id: alerts,
                        mark_read: false,
                    },
                    2,
                )?;
                // Disabled rule: must not run.
                rules::add(
                    tx,
                    &Fields {
                        account_id: "a1".into(),
                        name: "Disabled".into(),
                        enabled: false,
                        match_mode: MatchMode::Any,
                        conditions: vec![Condition {
                            field: Field::Subject,
                            op: Operator::Contains,
                            value: "hello".into(),
                        }],
                        target_mailbox_id: alerts,
                        mark_read: true,
                    },
                    3,
                )?;
                // Blocked sender: Junk must win over folder rules.
                regards_store::smart::set_blocked(tx, "a1", "spam@cloud.example", true)?;
                Ok((inbox, receipts, alerts))
            })
            .await
            .unwrap()
            .value;

        let (to_wake, arrivals, held, sorted) = store
            .write(move |tx| {
                // An invoice moved back to the inbox from Receipts (here, or
                // on a phone): Receipts still holds it when the inbox syncs.
                messages::upsert(tx, receipts, &[mail(5, "billing@cloud.example", "June Invoice")])?;
                // One a rule sorted before, put back after Receipts synced.
                rules::note_sorted(tx, "a1", &["m6@example.test".to_owned()], 150)?;
                let ids: Vec<String> = (1..=6).map(|n| format!("m{n}@example.test")).collect();
                let held = rules::held_elsewhere(tx, inbox, &ids)?;
                messages::upsert(
                    tx,
                    inbox,
                    &[
                        mail(1, "billing@cloud.example", "May Invoice"),
                        mail(2, "ops@cloud.example", "CPU warning"),
                        mail(3, "spam@cloud.example", "Invoice spam"),
                        mail(4, "lena@friend.example", "Hello there"),
                        mail(5, "billing@cloud.example", "June Invoice"),
                        mail(6, "billing@cloud.example", "July Invoice"),
                    ],
                )?;
                let uids = [1, 2, 3, 4, 5, 6];
                let mut wake = actions::junk_blocked(tx, inbox, &uids, 200)?;
                wake.extend(apply_new(tx, inbox, &uids, &held, 200)?);
                let arrivals = regards_store::arrivals::add(tx, inbox, "a1", &uids, 200)?;
                let sorted = rules::sorted_before(tx, "a1", &ids)?;
                Ok((wake, arrivals, held, sorted))
            })
            .await
            .unwrap()
            .value;

        assert!(to_wake.contains("a1"));
        assert_eq!(held, HashSet::from(["m5@example.test".to_owned()]));
        assert_eq!(arrivals, 3, "only the unfiled messages tell of their arrival");
        assert_eq!(
            sorted,
            HashSet::from([
                "m1@example.test".into(),
                "m2@example.test".into(),
                "m6@example.test".into()
            ])
        );

        let (msgs, ops) = store
            .read(move |conn| {
                let mut rows =
                    conn.prepare("SELECT uid, seen, moving_to FROM messages WHERE mailbox_id = ?1 ORDER BY uid")?;
                let msgs: Vec<(u32, bool, Option<i64>)> = rows
                    .query_map([inbox], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? != 0, r.get(2)?)))?
                    .collect::<Result<_, _>>()?;
                let ops = operations::pending(conn, inbox)?;
                Ok((msgs, ops))
            })
            .await
            .unwrap();

        assert_eq!(
            msgs[0],
            (1, true, Some(receipts)),
            "rule 1 matched first and marked read"
        );
        assert_eq!(msgs[1], (2, false, Some(alerts)), "rule 2 matched second");
        assert!(!msgs[2].1);
        assert_ne!(msgs[2].2, Some(receipts));
        assert_ne!(msgs[2].2, Some(alerts));
        assert!(msgs[2].2.is_some(), "blocked sender went to Junk, not folder rule");
        assert_eq!(msgs[3], (4, false, None), "disabled rule ignored; stays in inbox");
        assert_eq!(msgs[4], (5, false, None), "put back from Receipts: stays");
        assert_eq!(msgs[5], (6, false, None), "sorted before: stays");

        // Verify AddFlags for UID 1 was queued before its Move to Receipts.
        let flag_pos = ops
            .iter()
            .position(|op| op.kind == OperationKind::AddFlags && op.uids == [1])
            .expect("AddFlags queued");
        let move_pos = ops
            .iter()
            .position(|op| op.kind == OperationKind::Move && op.uids == [1] && op.target_mailbox_id == Some(receipts))
            .expect("Move to Receipts queued");
        assert!(flag_pos < move_pos, "mark read must execute before UID MOVE");
    }
}

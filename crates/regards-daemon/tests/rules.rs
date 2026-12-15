//! Folder rules end to end: validation, priority order, running against the
//! inbox with undo, and refusing non-UI clients.

#[path = "../../regards-imap/tests/support/fake_imap.rs"]
mod fake_imap;
#[path = "../../regards-smtp/tests/support/fake_smtp.rs"]
mod fake_smtp;
#[path = "support/world.rs"]
mod world;

use regards_core::headers::{Headers, Person};
use regards_core::mailbox::Role;
use regards_core::paths::DataDirs;
use regards_core::secret::Secret;
use regards_daemon::DEFAULT_LATE_SEND_GRACE;
use regards_ipc::protocol::{
    ClientKind, RuleCondition, RuleField, RuleListParams, RuleListResult, RuleMatchMode, RuleOperator, RuleRef,
    RuleReorderParams, RuleRunParams, RuleRunResult, RuleSaveParams, RuleView, UndoParams, UndoResult, codes, methods,
};
use regards_ipc::{Client, ClientError};
use regards_store::Store;
use regards_store::accounts::{self, AuthKind, NewAccount, Security, Server};
use regards_store::mailboxes::{self, RemoteMailbox, SyncPoint};
use regards_store::messages::{self, MessageFlags, NewMessage};
use regards_vault::{SecretKey, SecretKind};
use serde_json::Value;
use world::{Running, World};

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> i32 {
    match result {
        Err(ClientError::Rpc(error)) => error.code,
        other => panic!("expected an RPC error, got {other:?}"),
    }
}

#[tokio::test]
async fn rules_crud_validation_reorder_run_and_undo() {
    let world = World::new(DEFAULT_LATE_SEND_GRACE).await;

    // An account whose server never answers (a port nothing listens on), so
    // no sync or queued action changes the folders and mail seeded below:
    // actions just wait to be retried.
    let closed_port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let account_id = "rules".to_string();
    let secret_key = SecretKey::new(&account_id, SecretKind::MailPassword);
    world.vault.set(&secret_key, &Secret::new("hunter2")).await.unwrap();

    // Seed Inbox + Receipts + Work folders and two inbox messages directly in
    // mail.db, before the daemon starts.
    let store = Store::open(&DataDirs::at(world.temp.path())).await.unwrap();
    let (inbox_id, receipts_id, work_id) = store
        .write({
            let account_id = account_id.clone();
            let server = Server {
                host: "127.0.0.1".into(),
                port: closed_port,
                security: Security::Tls,
            };
            let secret_key = secret_key.as_str().to_owned();
            move |tx| {
                accounts::insert(
                    tx,
                    NewAccount {
                        id: account_id.clone(),
                        display_name: "Ada".into(),
                        email: "ada@example.test".into(),
                        auth_kind: AuthKind::Password,
                        username: "ada".into(),
                        secret_key,
                        imap: server.clone(),
                        smtp: server,
                        imap_capabilities: vec!["IMAP4rev1".into(), "MOVE".into()],
                    },
                )?;
                mailboxes::reconcile(
                    tx,
                    &account_id,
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
                            remote_name: b"Work".to_vec(),
                            name: "Work".into(),
                            delimiter: Some('/'),
                            role: None,
                            selectable: true,
                            attributes: vec![],
                        },
                    ],
                )?;
                let folders = mailboxes::list(tx, &account_id)?;
                let find = |name: &str| folders.iter().find(|m| m.name == name).unwrap().id;
                let inbox = find("INBOX");
                let receipts = find("Receipts");
                let work = find("Work");
                mailboxes::set_sync_point(
                    tx,
                    inbox,
                    SyncPoint {
                        uid_validity: 11,
                        uid_next: Some(3),
                        highest_modseq: None,
                        synced_at: 100,
                    },
                )?;
                messages::upsert(
                    tx,
                    inbox,
                    &[
                        NewMessage {
                            uid: 1,
                            modseq: None,
                            flags: MessageFlags::default(),
                            received_at: Some(1_000),
                            size: Some(64),
                            headers: Headers {
                                subject: "Cloud invoice #1".into(),
                                from: Some(Person {
                                    name: Some("Billing".into()),
                                    address: Some("billing@cloud.example".into()),
                                }),
                                message_id: Some("inv1@cloud.example".into()),
                                ..Headers::default()
                            },
                        },
                        NewMessage {
                            uid: 2,
                            modseq: None,
                            flags: MessageFlags::default(),
                            received_at: Some(2_000),
                            size: Some(64),
                            headers: Headers {
                                subject: "Lunch tomorrow?".into(),
                                from: Some(Person {
                                    name: Some("Lena".into()),
                                    address: Some("lena@example.org".into()),
                                }),
                                message_id: Some("lunch@example.org".into()),
                                ..Headers::default()
                            },
                        },
                    ],
                )?;
                Ok((inbox, receipts, work))
            }
        })
        .await
        .unwrap()
        .value;
    let Running {
        endpoint,
        mut desktop,
        handle,
    } = world.start().await;

    // Validation checks: blank name, empty conditions, inbox as destination.
    assert_eq!(
        code(
            desktop
                .call::<_, RuleView>(
                    methods::RULE_SAVE,
                    RuleSaveParams {
                        id: None,
                        account_id: account_id.clone(),
                        name: "   ".into(),
                        enabled: true,
                        match_mode: RuleMatchMode::All,
                        conditions: vec![RuleCondition {
                            field: RuleField::Subject,
                            op: RuleOperator::Contains,
                            value: "invoice".into(),
                        }],
                        target_mailbox_id: receipts_id,
                        mark_read: false,
                    }
                )
                .await
        ),
        codes::INVALID_PARAMS
    );
    assert_eq!(
        code(
            desktop
                .call::<_, RuleView>(
                    methods::RULE_SAVE,
                    RuleSaveParams {
                        id: None,
                        account_id: account_id.clone(),
                        name: "Into inbox".into(),
                        enabled: true,
                        match_mode: RuleMatchMode::All,
                        conditions: vec![RuleCondition {
                            field: RuleField::Subject,
                            op: RuleOperator::Contains,
                            value: "invoice".into(),
                        }],
                        target_mailbox_id: inbox_id,
                        mark_read: false,
                    }
                )
                .await
        ),
        codes::CONFLICT
    );

    // Save two rules and reorder them.
    let first: RuleView = desktop
        .call(
            methods::RULE_SAVE,
            RuleSaveParams {
                id: None,
                account_id: account_id.clone(),
                name: "Invoices".into(),
                enabled: true,
                match_mode: RuleMatchMode::All,
                conditions: vec![RuleCondition {
                    field: RuleField::Subject,
                    op: RuleOperator::Contains,
                    value: "invoice".into(),
                }],
                target_mailbox_id: receipts_id,
                mark_read: true,
            },
        )
        .await
        .unwrap();
    let second: RuleView = desktop
        .call(
            methods::RULE_SAVE,
            RuleSaveParams {
                id: None,
                account_id: account_id.clone(),
                name: "Cloud".into(),
                enabled: true,
                match_mode: RuleMatchMode::Any,
                conditions: vec![RuleCondition {
                    field: RuleField::From,
                    op: RuleOperator::EndsWith,
                    value: "@cloud.example".into(),
                }],
                target_mailbox_id: work_id,
                mark_read: false,
            },
        )
        .await
        .unwrap();

    desktop
        .call::<_, Value>(
            methods::RULE_REORDER,
            RuleReorderParams {
                account_id: account_id.clone(),
                ids: vec![second.id, first.id],
            },
        )
        .await
        .unwrap();
    let listed: RuleListResult = desktop
        .call(
            methods::RULE_LIST,
            RuleListParams {
                account_id: Some(account_id.clone()),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        listed.rules.iter().map(|r| r.id).collect::<Vec<_>>(),
        [second.id, first.id]
    );

    // Move first back on top, then run all rules on the inbox.
    desktop
        .call::<_, Value>(
            methods::RULE_REORDER,
            RuleReorderParams {
                account_id: account_id.clone(),
                ids: vec![first.id, second.id],
            },
        )
        .await
        .unwrap();
    let ran: RuleRunResult = desktop
        .call(
            methods::RULE_RUN,
            RuleRunParams {
                account_id: account_id.clone(),
                rule_id: None,
            },
        )
        .await
        .unwrap();
    assert_eq!((ran.matched, ran.moved), (1, 1));
    let undo = ran.undo.expect("rule run can be undone");
    assert_eq!(undo.description, "Sorted by rules");

    let (seen_after, moving_after): (bool, Option<i64>) = store
        .read(move |conn| {
            Ok(conn.query_row(
                "SELECT seen, moving_to FROM messages WHERE mailbox_id = ?1 AND uid = 1",
                [inbox_id],
                |r| Ok((r.get::<_, i64>(0)? != 0, r.get(1)?)),
            )?)
        })
        .await
        .unwrap();
    assert_eq!((seen_after, moving_after), (true, Some(receipts_id)));

    // Undo puts the message back in inbox and marks it unread again.
    let undone: UndoResult = desktop
        .call(methods::UNDO_APPLY, UndoParams { id: undo.id })
        .await
        .unwrap();
    assert!(undone.undone >= 1);
    let (seen_back, moving_back): (bool, Option<i64>) = store
        .read(move |conn| {
            Ok(conn.query_row(
                "SELECT seen, moving_to FROM messages WHERE mailbox_id = ?1 AND uid = 1",
                [inbox_id],
                |r| Ok((r.get::<_, i64>(0)? != 0, r.get(1)?)),
            )?)
        })
        .await
        .unwrap();
    assert_eq!((seen_back, moving_back), (false, None));

    // Agents cannot touch rules (`ui` only).
    let mut agent = Client::connect(&endpoint, ClientKind::Cli).await.unwrap();
    assert_eq!(
        code(
            agent
                .call::<_, RuleListResult>(methods::RULE_LIST, RuleListParams::default())
                .await
        ),
        codes::FORBIDDEN
    );

    // Remove works and refuses a second removal.
    desktop
        .call::<_, Value>(methods::RULE_REMOVE, RuleRef { id: first.id })
        .await
        .unwrap();
    assert_eq!(
        code(
            desktop
                .call::<_, Value>(methods::RULE_REMOVE, RuleRef { id: first.id })
                .await
        ),
        codes::NOT_FOUND
    );

    handle.abort();
}

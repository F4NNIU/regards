//! Accounts whose server lacks Sent, Drafts, Trash, Archive or Junk get them
//! made (new Infomaniak mailboxes have only INBOX and Spam), against a fake
//! IMAP server whose folders change: each is asked for once, and a sent
//! message keeps its copy even when Sent could not be made at first, or the
//! server keeps refusing it (#494).

#[path = "../../regards-imap/tests/support/fake_imap.rs"]
mod fake_imap;
#[path = "../../regards-smtp/tests/support/fake_smtp.rs"]
mod fake_smtp;
#[path = "support/world.rs"]
mod world;

use fake_imap::Folders;
use regards_core::headers::Person;
use regards_core::mailbox::Role;
use regards_core::paths::DataDirs;
use regards_daemon::DEFAULT_LATE_SEND_GRACE;
use regards_ipc::protocol::{
    AccountRef, DraftCreateParams, DraftSendParams, DraftSendResult, DraftView, MailboxListResult, MailboxRoleParams,
    MailboxRoleView, MailboxRolesResult, MailboxSetRoleParams, NoticeKind, NoticeListResult, OutboxEntryView,
    OutboxListResult, OutboxRef, OutboxState, SyncResult, codes, methods,
};
use regards_ipc::{Client, ClientError};
use regards_store::{Store, mailboxes};
use serde_json::Value;
use std::time::{Duration, Instant};
use world::World;

const INBOX: &str = r#"(\HasNoChildren) "/" INBOX"#;
const SPAM: &str = r#"(\HasNoChildren) "/" Spam"#;
const SENT: &str = r#"(\HasNoChildren \Sent) "/" Sent"#;

/// Poll `mailbox.list` until the first sync finished (or failed).
async fn synced_mailboxes(desktop: &mut Client, account_id: &str) -> MailboxListResult {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let result: MailboxListResult = desktop
            .call(
                methods::MAILBOX_LIST,
                AccountRef {
                    account_id: account_id.into(),
                },
            )
            .await
            .unwrap();
        if !result.sync.running && (result.sync.last_success_at.is_some() || result.sync.last_error.is_some()) {
            return result;
        }
        assert!(Instant::now() < deadline, "no sync result in time: {result:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn folder_of(listed: &MailboxListResult, role: Role) -> Option<&str> {
    listed
        .mailboxes
        .iter()
        .find(|folder| folder.role == Some(role) && folder.selectable)
        .map(|folder| folder.name.as_str())
}

fn count(noted: &[String], line: &str) -> usize {
    noted.iter().filter(|noted| *noted == line).count()
}

#[tokio::test]
async fn an_account_with_only_inbox_and_spam_gets_the_rest_made_once() {
    let folders = Folders::leak(&[INBOX, SPAM]);
    folders.refuse(&["Drafts"]);
    let world = World::with_folders(DEFAULT_LATE_SEND_GRACE, Some(folders)).await;
    let mut running = world.start().await;
    let account = world.add_account(&mut running.desktop).await;

    let listed = synced_mailboxes(&mut running.desktop, &account.id).await;
    assert_eq!(listed.sync.last_error, None, "a refused folder does not fail the sync");
    assert_eq!(folder_of(&listed, Role::Sent), Some("Sent"));
    assert_eq!(folder_of(&listed, Role::Trash), Some("Trash"));
    assert_eq!(folder_of(&listed, Role::Archive), Some("Archive"));
    assert_eq!(
        folder_of(&listed, Role::Junk),
        Some("Spam"),
        "the server's own Spam is kept"
    );
    assert_eq!(folder_of(&listed, Role::Drafts), None, "the server refused it");
    let noted = folders.noted();
    for name in ["Sent", "Drafts", "Trash", "Archive"] {
        assert_eq!(count(&noted, &format!("CREATE {name}")), 1, "{noted:?}");
    }
    for name in ["Sent", "Trash", "Archive"] {
        assert_eq!(count(&noted, &format!("SUBSCRIBE {name}")), 1, "{noted:?}");
    }
    assert_eq!(count(&noted, "CREATE Junk"), 0);

    // Syncing again asks for nothing more: not what was made, nor what was refused.
    let again: SyncResult = running
        .desktop
        .call(
            methods::ACCOUNT_SYNC,
            AccountRef {
                account_id: account.id.clone(),
            },
        )
        .await
        .unwrap();
    assert!(!again.already_running);
    assert_eq!(folders.noted(), noted);
    running.handle.abort();
}

#[tokio::test]
async fn a_folder_the_server_will_not_open_does_not_stop_the_others() {
    const SHARED: &str = r#"(\HasNoChildren) "/" Shared"#;
    const ZOO: &str = r#"(\HasNoChildren) "/" Zoo"#;
    let folders = Folders::leak(&[INBOX, SENT, SHARED, SPAM, ZOO]);
    folders.close(&["Shared"]);
    let world = World::with_folders(DEFAULT_LATE_SEND_GRACE, Some(folders)).await;
    let mut running = world.start().await;
    let account = world.add_account(&mut running.desktop).await;

    let listed = synced_mailboxes(&mut running.desktop, &account.id).await;
    assert_eq!(listed.sync.last_error, None);
    assert!(listed.sync.last_success_at.is_some());
    let store = Store::open(&DataDirs::at(world.temp.path())).await.unwrap();
    let id = account.id.clone();
    let opened: Vec<String> = store
        .read(move |conn| mailboxes::list(conn, &id))
        .await
        .unwrap()
        .into_iter()
        .filter(|folder| folder.uid_validity.is_some())
        .map(|folder| folder.name)
        .collect();
    assert!(opened.contains(&"Zoo".to_owned()), "{opened:?}");
    assert!(!opened.contains(&"Shared".to_owned()), "{opened:?}");

    // The inbox is what the account is for: without it, the sync failed.
    folders.close(&["INBOX"]);
    let _ = running
        .desktop
        .call::<_, SyncResult>(
            methods::ACCOUNT_SYNC,
            AccountRef {
                account_id: account.id.clone(),
            },
        )
        .await;
    let listed = synced_mailboxes(&mut running.desktop, &account.id).await;
    assert!(listed.sync.last_error.unwrap().contains("SELECT failed"));
    running.handle.abort();
}

#[tokio::test]
async fn a_sent_message_keeps_its_copy_when_the_account_had_no_sent_folder() {
    let folders = Folders::leak(&[INBOX, SPAM]);
    // The first sync cannot make Sent.
    folders.refuse(&["Sent"]);
    let mut world = World::with_folders(DEFAULT_LATE_SEND_GRACE, Some(folders)).await;
    let mut running = world.start().await;
    let account = world.add_account(&mut running.desktop).await;
    let listed = synced_mailboxes(&mut running.desktop, &account.id).await;
    assert_eq!(folder_of(&listed, Role::Sent), None);

    // Now it can: sending makes it, and the copy goes there.
    folders.refuse(&[]);
    let draft: DraftView = running
        .desktop
        .call(
            methods::DRAFT_CREATE,
            DraftCreateParams {
                account_id: account.id.clone(),
                to: vec![Person {
                    name: None,
                    address: Some("bob@example.test".into()),
                }],
                subject: "Kept".into(),
                body: "Hi".into(),
                ..DraftCreateParams::default()
            },
        )
        .await
        .unwrap();
    let _: DraftSendResult = running
        .desktop
        .call(
            methods::DRAFT_SEND,
            DraftSendParams {
                id: draft.id,
                undo_seconds: Some(0),
                send_at: None,
                remind_at: None,
            },
        )
        .await
        .unwrap();
    world.next_message().await;

    let deadline = Instant::now() + Duration::from_secs(15);
    while count(&folders.noted(), "APPEND Sent") == 0 {
        assert!(Instant::now() < deadline, "no copy in Sent: {:?}", folders.noted());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let noted = folders.noted();
    assert_eq!(
        count(&noted, "CREATE Sent"),
        2,
        "refused, then made for the copy: {noted:?}"
    );
    assert_eq!(count(&noted, "APPEND Sent"), 1, "{noted:?}");
    let made = noted.iter().rposition(|line| line == "CREATE Sent").unwrap();
    let copied = noted.iter().position(|line| line == "APPEND Sent").unwrap();
    assert!(made < copied, "made before the copy: {noted:?}");
    let listed = synced_mailboxes(&mut running.desktop, &account.id).await;
    assert_eq!(folder_of(&listed, Role::Sent), Some("Sent"));
    running.handle.abort();
}

/// Poll `outbox.list` until `check` holds.
async fn outbox_becomes(desktop: &mut Client, check: impl Fn(&[OutboxEntryView]) -> bool) -> Vec<OutboxEntryView> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let listed: OutboxListResult = desktop.call(methods::OUTBOX_LIST, Value::Null).await.unwrap();
        if check(&listed.entries) {
            return listed.entries;
        }
        assert!(Instant::now() < deadline, "the outbox stayed {:?}", listed.entries);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn a_sent_message_whose_copy_the_server_keeps_refusing_waits_for_the_person() {
    let folders = Folders::leak(&[INBOX, SENT]);
    folders.refuse_appends(Some("NO [OVERQUOTA] Mailbox is full"));
    let mut world = World::with_folders(DEFAULT_LATE_SEND_GRACE, Some(folders)).await;
    world.copy_retry = Some(Duration::from_millis(10));
    let mut running = world.start().await;
    let account = world.add_account(&mut running.desktop).await;
    synced_mailboxes(&mut running.desktop, &account.id).await;

    let draft: DraftView = running
        .desktop
        .call(
            methods::DRAFT_CREATE,
            DraftCreateParams {
                account_id: account.id.clone(),
                to: vec![Person {
                    name: None,
                    address: Some("bob@example.test".into()),
                }],
                subject: "Full".into(),
                body: "Hi".into(),
                ..DraftCreateParams::default()
            },
        )
        .await
        .unwrap();
    let sent: DraftSendResult = running
        .desktop
        .call(
            methods::DRAFT_SEND,
            DraftSendParams {
                id: draft.id,
                undo_seconds: Some(0),
                send_at: None,
                remind_at: None,
            },
        )
        .await
        .unwrap();
    world.next_message().await;

    // Refused every time: kept in the Outbox with the server's reason, not dropped.
    let entries = outbox_becomes(&mut running.desktop, |e| {
        e.first().is_some_and(|e| e.state == OutboxState::CopyFailed)
    })
    .await;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].id, sent.outbox_id);
    let reason = entries[0].last_error.as_deref().unwrap_or_default();
    assert!(
        reason.contains("[OVERQUOTA]") && reason.contains("Mailbox is full"),
        "{reason}"
    );
    assert_eq!(count(&folders.noted(), "APPEND Sent"), 10, "{:?}", folders.noted());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(count(&folders.noted(), "APPEND Sent"), 10, "no longer tried by itself");

    // ...and told.
    let told: NoticeListResult = running.desktop.call(methods::NOTICE_LIST, Value::Null).await.unwrap();
    let notice = told
        .notices
        .iter()
        .find(|notice| notice.kind == NoticeKind::CopyFailed)
        .unwrap_or_else(|| panic!("no notice: {told:?}"));
    assert_eq!(
        (notice.outbox_id, notice.subject.as_str()),
        (Some(sent.outbox_id), "Full")
    );

    // There is room again; the person tries again: the copy lands, the entry goes.
    folders.refuse_appends(None);
    let _: Value = running
        .desktop
        .call(methods::OUTBOX_COPY_AGAIN, OutboxRef { id: sent.outbox_id })
        .await
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while count(&folders.noted(), "APPEND Sent") < 11 {
        assert!(Instant::now() < deadline, "not tried again: {:?}", folders.noted());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        count(&folders.noted(), "APPEND Sent"),
        11,
        "copied once: {:?}",
        folders.noted()
    );
    assert!(outbox_becomes(&mut running.desktop, |_| true).await.is_empty());
    assert!(world.nothing_sent(), "the message itself was not sent again");
    let again: Result<Value, ClientError> = running
        .desktop
        .call(methods::OUTBOX_COPY_AGAIN, OutboxRef { id: sent.outbox_id })
        .await;
    assert!(
        matches!(again, Err(ClientError::Rpc(ref error)) if error.code == codes::CONFLICT),
        "{again:?}"
    );
    running.handle.abort();
}

async fn set_role(
    desktop: &mut Client,
    account_id: &str,
    role: Role,
    mailbox_id: Option<i64>,
) -> Result<MailboxRolesResult, ClientError> {
    desktop
        .call(
            methods::MAILBOX_SET_ROLE,
            MailboxSetRoleParams {
                account_id: account_id.into(),
                role,
                mailbox_id,
            },
        )
        .await
}

fn role(view: &MailboxRolesResult, role: Role) -> &MailboxRoleView {
    view.roles.iter().find(|shown| shown.role == role).unwrap()
}

fn code(outcome: Result<MailboxRolesResult, ClientError>) -> i32 {
    match outcome {
        Err(ClientError::Rpc(error)) => error.code,
        other => panic!("not refused: {other:?}"),
    }
}

#[tokio::test]
async fn the_person_chooses_the_folder_for_a_role_or_asks_the_server_again() {
    let folders = Folders::leak(&[
        INBOX,
        SPAM,
        r#"(\HasNoChildren) "/" Archives"#,
        r#"(\HasNoChildren) "/" Invoices"#,
        r#"(\Noselect \HasChildren) "/" Projects"#,
    ]);
    folders.refuse(&["Drafts"]);
    let world = World::with_folders(DEFAULT_LATE_SEND_GRACE, Some(folders)).await;
    let mut running = world.start().await;
    let desktop = &mut running.desktop;
    let account = world.add_account(desktop).await;
    let listed = synced_mailboxes(desktop, &account.id).await;
    let id = |name: &str| listed.mailboxes.iter().find(|m| m.name == name).unwrap().id;

    // What the server has, what Regards made, and what it refused.
    let view: MailboxRolesResult = desktop
        .call(
            methods::MAILBOX_ROLES,
            AccountRef {
                account_id: account.id.clone(),
            },
        )
        .await
        .unwrap();
    let shown: Vec<Role> = view.roles.iter().map(|shown| shown.role).collect();
    assert_eq!(
        shown,
        [Role::Sent, Role::Drafts, Role::Trash, Role::Archive, Role::Junk]
    );
    let archive = role(&view, Role::Archive);
    assert_eq!((archive.mailbox_id, archive.chosen), (Some(id("Archives")), false));
    assert_eq!(archive.automatic, Some(id("Archives")));
    assert_eq!(role(&view, Role::Junk).mailbox_id, Some(id("Spam")));
    let drafts = role(&view, Role::Drafts);
    assert_eq!(drafts.mailbox_id, None);
    assert!(
        drafts
            .refusal
            .as_deref()
            .is_some_and(|why| why.contains("Permission denied")),
        "{drafts:?}"
    );

    // Another folder for Archive: at once, and it stays through a sync.
    let view = set_role(desktop, &account.id, Role::Archive, Some(id("Invoices")))
        .await
        .unwrap();
    let archive = role(&view, Role::Archive);
    assert_eq!((archive.mailbox_id, archive.chosen), (Some(id("Invoices")), true));
    assert_eq!(
        archive.automatic,
        Some(id("Archives")),
        "what Regards would pick by itself"
    );
    let _: SyncResult = desktop
        .call(
            methods::ACCOUNT_SYNC,
            AccountRef {
                account_id: account.id.clone(),
            },
        )
        .await
        .unwrap();
    let listed = synced_mailboxes(desktop, &account.id).await;
    assert_eq!(folder_of(&listed, Role::Archive), Some("Invoices"));
    assert_eq!(
        count(&folders.noted(), "CREATE Archive"),
        0,
        "nothing made for a role the person filled"
    );

    // Not the inbox, nor a folder that holds no mail or is already another role.
    assert_eq!(
        code(set_role(desktop, &account.id, Role::Sent, Some(id("INBOX"))).await),
        codes::CONFLICT
    );
    assert_eq!(
        code(set_role(desktop, &account.id, Role::Trash, Some(id("Invoices"))).await),
        codes::CONFLICT
    );
    assert_eq!(
        code(set_role(desktop, &account.id, Role::Trash, Some(id("Projects"))).await),
        codes::CONFLICT
    );
    assert_eq!(
        code(set_role(desktop, &account.id, Role::Inbox, None).await),
        codes::INVALID_PARAMS
    );

    // Left to Regards again: the server's own folder.
    let view = set_role(desktop, &account.id, Role::Archive, None).await.unwrap();
    let archive = role(&view, Role::Archive);
    assert_eq!((archive.mailbox_id, archive.chosen), (Some(id("Archives")), false));

    // The server makes Drafts now that it is asked again.
    folders.refuse(&[]);
    let view: MailboxRolesResult = desktop
        .call(
            methods::MAILBOX_MAKE_ROLE,
            MailboxRoleParams {
                account_id: account.id.clone(),
                role: Role::Drafts,
            },
        )
        .await
        .unwrap();
    let drafts = role(&view, Role::Drafts);
    assert!(drafts.mailbox_id.is_some(), "{drafts:?}");
    assert_eq!(drafts.refusal, None);
    assert_eq!(count(&folders.noted(), "CREATE Drafts"), 2);
    running.handle.abort();
}

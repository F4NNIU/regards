//! Files agents add to drafts (ADR-0023 §8–§10): sent by their bytes in
//! parts or copied from a stored message, never by a path the daemon opens;
//! flagged, so that their draft's send always waits for the person.

#[path = "../../regards-imap/tests/support/fake_imap.rs"]
mod fake_imap;
#[path = "../../regards-smtp/tests/support/fake_smtp.rs"]
mod fake_smtp;
#[path = "support/world.rs"]
mod world;

use regards_core::encoding::base64;
use regards_core::headers::{Headers, Person};
use regards_core::mailbox::Role;
use regards_core::paths::DataDirs;
use regards_core::secret::Secret;
use regards_daemon::DEFAULT_LATE_SEND_GRACE;
use regards_ipc::protocol::{
    AgentAccess, AgentAccessParams, AgentActivityParams, AgentActivityResult, AgentSendParams, ClientKind,
    DraftAddFileParams, DraftAddFileResult, DraftAttachment, DraftCopyFileParams, DraftCreateParams, DraftDetachParams,
    DraftForwardParams, DraftRef, DraftSendParams, DraftSendResult, DraftView, FileOrigin, HoldListParams,
    HoldListResult, OutboxListResult, OutboxRef, RpcError, UndoInfo, UndoParams, UndoResult, codes, methods,
};
use regards_ipc::{Client, ClientError};
use regards_store::Store;
use regards_store::accounts::{self, AuthKind, NewAccount, Security, Server};
use regards_store::blobs::Blobs;
use regards_store::mailboxes::{self, RemoteMailbox, SyncPoint};
use regards_store::messages::{self, MessageFlags, NewMessage};
use regards_vault::{SecretKey, SecretKind};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use world::{Running, World};

const ACCOUNT: &str = "files";

/// Bob's figures, a PDF ("%PDF-1.7\n") attached.
const FIGURES: &[u8] = b"From: Bob <bob@example.org>\r\n\
To: Ada <ada@example.test>\r\n\
Subject: Figures\r\n\
Message-ID: <figures@example.org>\r\n\
Date: Mon, 21 Dec 2026 11:00:00 +0000\r\n\
MIME-Version: 1.0\r\n\
Content-Type: multipart/mixed; boundary=\"b1\"\r\n\
\r\n\
--b1\r\n\
Content-Type: text/plain; charset=utf-8\r\n\
\r\n\
The figures are attached.\r\n\
--b1\r\n\
Content-Type: application/pdf; name=\"figures.pdf\"\r\n\
Content-Disposition: attachment; filename=\"figures.pdf\"\r\n\
Content-Transfer-Encoding: base64\r\n\
\r\n\
JVBERi0xLjcK\r\n\
--b1--\r\n";

fn refusal<T: std::fmt::Debug>(result: Result<T, ClientError>) -> RpcError {
    match result {
        Err(ClientError::Rpc(error)) => error,
        other => panic!("expected an RPC error, got {other:?}"),
    }
}

fn bob() -> Person {
    Person {
        name: Some("Bob".into()),
        address: Some("bob@example.org".into()),
    }
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The part of `whole` from `offset`, `len` bytes long, as `draft.add_file` takes it.
fn part(draft_id: i64, name: &str, whole: &[u8], offset: usize, len: usize) -> DraftAddFileParams {
    let bytes = &whole[offset..offset + len];
    DraftAddFileParams {
        draft_id,
        name: name.into(),
        size: whole.len() as u64,
        sha256: sha(whole),
        origin: Some("~/Documents/report.pdf".into()),
        offset: offset as u64,
        data: base64(bytes),
        part_sha256: sha(bytes),
    }
}

/// A world whose account holds Bob's figures, source stored, on a server
/// that never answers. The message's id.
async fn seeded() -> (World, i64) {
    let world = World::new(DEFAULT_LATE_SEND_GRACE).await;
    let closed_port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let secret_key = SecretKey::new(ACCOUNT, SecretKind::MailPassword);
    world.vault.set(&secret_key, &Secret::new("hunter2")).await.unwrap();
    let dirs = DataDirs::at(world.temp.path());
    let hash = Blobs::new(dirs.blobs()).put(FIGURES).unwrap();
    let store = Store::open(&dirs).await.unwrap();
    let id = store
        .write({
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
                        id: ACCOUNT.into(),
                        display_name: "Ada".into(),
                        email: "ada@example.test".into(),
                        auth_kind: AuthKind::Password,
                        username: "ada".into(),
                        secret_key,
                        imap: server.clone(),
                        smtp: server,
                        imap_capabilities: vec!["IMAP4rev1".into()],
                    },
                )?;
                mailboxes::reconcile(
                    tx,
                    ACCOUNT,
                    &[RemoteMailbox {
                        remote_name: b"INBOX".to_vec(),
                        name: "INBOX".into(),
                        delimiter: Some('/'),
                        role: Some(Role::Inbox),
                        selectable: true,
                        attributes: vec![],
                    }],
                )?;
                let inbox = mailboxes::list(tx, ACCOUNT)?[0].id;
                mailboxes::set_sync_point(
                    tx,
                    inbox,
                    SyncPoint {
                        uid_validity: 1,
                        uid_next: Some(2),
                        highest_modseq: None,
                        synced_at: 100,
                    },
                )?;
                messages::upsert(
                    tx,
                    inbox,
                    &[NewMessage {
                        uid: 1,
                        modseq: None,
                        flags: MessageFlags::default(),
                        received_at: Some(1_000),
                        size: Some(600),
                        headers: Headers {
                            subject: "Figures".into(),
                            from: Some(bob()),
                            message_id: Some("figures@example.org".into()),
                            ..Headers::default()
                        },
                    }],
                )?;
                let id = messages::by_uids(tx, inbox, &[1])?[0].id;
                messages::set_blob(tx, id, &hash)?;
                Ok(id)
            }
        })
        .await
        .unwrap()
        .value;
    (world, id)
}

/// Agents may send from the account, each send going after a 10 s window
/// the person can call it back in (ADR-0012 §3).
async fn open_to_agents(desktop: &mut Client) {
    let _: Value = desktop
        .call(
            methods::ACCOUNT_SET_AGENT_ACCESS,
            AgentAccessParams {
                account_id: ACCOUNT.into(),
                access: AgentAccess::Send,
            },
        )
        .await
        .unwrap();
    let _: Value = desktop
        .call(
            methods::ACCOUNT_SET_AGENT_SEND,
            AgentSendParams {
                account_id: ACCOUNT.into(),
                window_seconds: Some(10),
            },
        )
        .await
        .unwrap();
}

async fn new_draft(agent: &mut Client, subject: &str) -> DraftView {
    agent
        .call(
            methods::DRAFT_CREATE,
            DraftCreateParams {
                account_id: ACCOUNT.into(),
                to: vec![bob()],
                subject: subject.into(),
                body: "Here it is.".into(),
                ..DraftCreateParams::default()
            },
        )
        .await
        .unwrap()
}

/// A message of a closed account, alone or among others, is refused in the
/// very words used for one that does not exist.
#[tokio::test]
async fn agents_cannot_tell_a_closed_accounts_message_from_none() {
    let (world, id) = seeded().await;
    let Running { endpoint, handle, .. } = world.start().await;
    let mut agent = Client::connect(&endpoint, ClientKind::Cli).await.unwrap();
    let mut answer = async |method: &str, ids: &[i64]| {
        let error = refusal(agent.call::<_, Value>(method, serde_json::json!({ "ids": ids })).await);
        (error.code, error.message, error.data)
    };
    for method in [
        methods::MESSAGE_ARCHIVE,
        methods::MESSAGE_TRASH,
        methods::MESSAGE_DELETE,
    ] {
        let none = answer(method, &[id + 1]).await;
        assert_eq!(none.0, codes::NOT_FOUND, "{method}");
        let closed = answer(method, &[id]).await;
        assert_eq!(closed.1, none.1.replace(&(id + 1).to_string(), &id.to_string()));
        assert_eq!((closed.0, &closed.2), (none.0, &none.2), "{method}");
        // The first one named is the one refused, whichever it is.
        assert_eq!(answer(method, &[id, id + 1]).await, closed, "{method}");
        assert_eq!(answer(method, &[id + 1, id]).await, none, "{method}");
    }
    handle.abort();
}

fn send_now(id: i64) -> DraftSendParams {
    DraftSendParams {
        id,
        undo_seconds: Some(0),
        send_at: None,
        remind_at: None,
    }
}

#[tokio::test]
async fn an_agent_sends_a_file_in_parts_and_its_draft_waits_for_the_person() {
    let (world, _) = seeded().await;
    let Running {
        endpoint,
        mut desktop,
        handle,
    } = world.start().await;
    open_to_agents(&mut desktop).await;
    let mut agent = Client::connect(&endpoint, ClientKind::Cli).await.unwrap();
    let draft = new_draft(&mut agent, "Report").await;
    let report = b"%PDF-1.7\nThe report.\n";
    // A zero-width space hides in the name.
    let name = "re\u{200B}port.pdf";

    // Bad parts are refused, and nothing is kept of them.
    let mut wrong = part(draft.id, name, report, 0, 9);
    wrong.part_sha256 = sha(b"other");
    let refused = agent.call::<_, Value>(methods::DRAFT_ADD_FILE, wrong).await;
    assert_eq!(refusal(refused).code, codes::INVALID_PARAMS);
    let mut huge = part(draft.id, name, report, 0, 9);
    huge.size = 26 * 1024 * 1024;
    let refused = agent.call::<_, Value>(methods::DRAFT_ADD_FILE, huge).await;
    assert_eq!(refusal(refused).code, codes::TOO_LARGE);
    let refused = agent
        .call::<_, Value>(methods::DRAFT_ADD_FILE, part(draft.id, name, report, 9, 5))
        .await;
    assert_eq!(refusal(refused).code, codes::INVALID_PARAMS, "no first part yet");

    // The first part waits; one out of order says where to go on.
    let first: DraftAddFileResult = agent
        .call(methods::DRAFT_ADD_FILE, part(draft.id, name, report, 0, 9))
        .await
        .unwrap();
    assert_eq!((first.received, first.draft), (9, None));
    let skipped = refusal(
        agent
            .call::<_, Value>(methods::DRAFT_ADD_FILE, part(draft.id, name, report, 12, 3))
            .await,
    );
    assert_eq!(skipped.code, codes::INVALID_PARAMS);
    assert_eq!(skipped.data.unwrap()["received"], 9);

    // The last part puts it on, named without the hidden character, typed
    // by its bytes, flagged with what the agent said of where it came from.
    let rest = report.len() - 9;
    let last: DraftAddFileResult = agent
        .call(methods::DRAFT_ADD_FILE, part(draft.id, name, report, 9, rest))
        .await
        .unwrap();
    assert_eq!(last.received, report.len() as u64);
    let on = last.draft.expect("the file is on").attachments;
    let upload = FileOrigin::Upload {
        said: Some("~/Documents/report.pdf".into()),
    };
    assert_eq!(
        on,
        vec![DraftAttachment {
            id: on[0].id,
            name: "report.pdf".into(),
            mime: "application/pdf".into(),
            size: report.len() as u64,
            content_id: None,
            agent: Some(upload.clone()),
        }]
    );
    // The person's app sees where it came from too.
    let seen: DraftView = desktop
        .call(methods::DRAFT_GET, DraftRef { id: draft.id })
        .await
        .unwrap();
    assert_eq!(seen.attachments[0].agent, Some(upload.clone()));

    // A whole that does not match its SHA-256 is not kept.
    let mut lying = part(draft.id, "other.txt", b"hello", 0, 5);
    lying.sha256 = sha(b"world");
    lying.part_sha256 = sha(b"hello");
    let refused = agent.call::<_, Value>(methods::DRAFT_ADD_FILE, lying).await;
    assert_eq!(refusal(refused).code, codes::INVALID_PARAMS);

    // Its send waits for the person, though the account lets agents' sends
    // go after a window.
    let held = refusal(agent.call::<_, Value>(methods::DRAFT_SEND, send_now(draft.id)).await);
    assert_eq!(held.code, codes::HELD);
    let waiting: HoldListResult = desktop
        .call(
            methods::HOLD_LIST,
            HoldListParams {
                pending: true,
                limit: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        waiting.holds[0].description,
        "Send \u{201c}Report\u{201d} to Bob, with report.pdf from an agent"
    );
    let outbox: OutboxListResult = desktop.call(methods::OUTBOX_LIST, Value::Null).await.unwrap();
    assert!(outbox.entries.is_empty(), "nothing on its way");

    // Its activity keeps the file's name, size, SHA-256 and origin, not its bytes.
    let activity: AgentActivityResult = desktop
        .call(methods::AGENT_ACTIVITY, AgentActivityParams::default())
        .await
        .unwrap();
    let added = activity
        .entries
        .iter()
        .find(|entry| entry.method == methods::DRAFT_ADD_FILE && entry.args.get("added").is_some())
        .expect("the last part is kept");
    assert_eq!(added.args["added"]["name"], "report.pdf");
    assert_eq!(added.args["added"]["sha256"], sha(report));
    assert_eq!(added.args["added"]["origin"]["said"], "~/Documents/report.pdf");
    assert!(added.args["data"].as_str().unwrap().ends_with(" characters]"));
    assert!(
        activity
            .entries
            .iter()
            .all(|entry| !entry.args.to_string().contains(&base64(&report[9..]))),
        "no bytes kept"
    );
    handle.abort();
}

#[tokio::test]
async fn an_agent_takes_off_only_files_an_agent_added() {
    let (world, _) = seeded().await;
    let Running {
        endpoint,
        mut desktop,
        handle,
    } = world.start().await;
    open_to_agents(&mut desktop).await;
    let mut agent = Client::connect(&endpoint, ClientKind::Mcp).await.unwrap();
    let draft = new_draft(&mut agent, "Notes").await;
    let notes = b"Ada's notes";
    let theirs: DraftAddFileResult = desktop
        .call(
            methods::DRAFT_ADD_FILE,
            part(draft.id, "notes.txt", notes, 0, notes.len()),
        )
        .await
        .unwrap();
    let theirs = theirs.draft.unwrap().attachments[0].clone();
    assert_eq!((theirs.mime.as_str(), theirs.agent.as_ref()), ("text/plain", None));
    let added: DraftAddFileResult = agent
        .call(methods::DRAFT_ADD_FILE, part(draft.id, "extra.txt", b"extra", 0, 5))
        .await
        .unwrap();
    let ours = added.draft.unwrap().attachments[1].clone();
    assert!(ours.agent.is_some());

    let detach = |attachment_id| DraftDetachParams {
        draft_id: draft.id,
        attachment_id,
    };
    let refused = agent.call::<_, Value>(methods::DRAFT_DETACH, detach(theirs.id)).await;
    assert_eq!(refusal(refused).code, codes::FORBIDDEN);
    let left: DraftView = agent.call(methods::DRAFT_DETACH, detach(ours.id)).await.unwrap();
    assert_eq!(left.attachments, vec![theirs]);

    // With no file of an agent's left, its send goes after the window.
    let queued: DraftSendResult = agent.call(methods::DRAFT_SEND, send_now(draft.id)).await.unwrap();
    let _: Value = desktop
        .call(methods::OUTBOX_UNDO, OutboxRef { id: queued.outbox_id })
        .await
        .unwrap();
    handle.abort();
}

#[derive(Deserialize)]
struct Deleted {
    undo: Option<UndoInfo>,
}

#[tokio::test]
async fn files_an_agent_copies_from_mail_are_flagged_and_stay_so() {
    let (world, figures) = seeded().await;
    let Running {
        endpoint,
        mut desktop,
        handle,
    } = world.start().await;
    open_to_agents(&mut desktop).await;
    let mut agent = Client::connect(&endpoint, ClientKind::Mcp).await.unwrap();
    let from_figures = Some(FileOrigin::Message { message_id: figures });

    // Copied onto a draft of its own.
    let draft = new_draft(&mut agent, "As promised").await;
    let copy = |index| DraftCopyFileParams {
        draft_id: draft.id,
        message_id: figures,
        index,
    };
    let copied: DraftView = agent.call(methods::DRAFT_COPY_FILE, copy(0)).await.unwrap();
    let file = &copied.attachments[0];
    assert_eq!(
        (file.name.as_str(), file.mime.as_str(), file.size, &file.agent),
        ("figures.pdf", "application/pdf", 9, &from_figures)
    );
    let refused = agent.call::<_, Value>(methods::DRAFT_COPY_FILE, copy(1)).await;
    assert_eq!(refusal(refused).code, codes::NOT_FOUND);

    // An agent's forward carries the file flagged; the person's does not.
    let forward = || DraftForwardParams {
        id: figures,
        ..DraftForwardParams::default()
    };
    let by_agent: DraftView = agent.call(methods::DRAFT_FORWARD, forward()).await.unwrap();
    assert_eq!(by_agent.attachments[0].agent, from_figures);
    let by_person: DraftView = desktop.call(methods::DRAFT_FORWARD, forward()).await.unwrap();
    assert_eq!(by_person.attachments[0].agent, None);

    // Deleted and brought back, the agent's forward is still flagged.
    let deleted: Deleted = agent
        .call(methods::DRAFT_DELETE, DraftRef { id: by_agent.id })
        .await
        .unwrap();
    let undo = deleted.undo.expect("it can be undone");
    let undone: UndoResult = desktop
        .call(methods::UNDO_APPLY, UndoParams { id: undo.id })
        .await
        .unwrap();
    assert_eq!(undone.undone, 1);
    let listed: regards_ipc::protocol::DraftListResult = desktop
        .call(
            methods::DRAFT_LIST,
            regards_ipc::protocol::DraftListParams { account_id: None },
        )
        .await
        .unwrap();
    let back = listed
        .drafts
        .iter()
        .find(|draft| draft.subject == "Fwd: Figures" && draft.id != by_person.id)
        .expect("back");
    let back: DraftView = desktop
        .call(methods::DRAFT_GET, DraftRef { id: back.id })
        .await
        .unwrap();
    assert_eq!(back.attachments[0].agent, from_figures);
    handle.abort();
}

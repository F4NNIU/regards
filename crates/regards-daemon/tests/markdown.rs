//! Drafts written in Markdown (ADR-0023): an agent's words made the
//! composer's HTML, the signature and the quote added by the daemon, and
//! nothing hidden in what it writes.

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
    AccountRef, AgentAccess, AgentAccessParams, ClientKind, DraftCreateParams, DraftForwardParams, DraftReplyParams,
    DraftUpdateParams, DraftView, IdentityListResult, IdentitySaveParams, IdentitySetSignatureParams, IdentityView,
    RpcError, SignatureSaveParams, SignatureView, codes, methods,
};
use regards_ipc::{Client, ClientError};
use regards_store::Store;
use regards_store::accounts::{self, AuthKind, NewAccount, Security, Server};
use regards_store::blobs::Blobs;
use regards_store::mailboxes::{self, RemoteMailbox, SyncPoint};
use regards_store::messages::{self, MessageFlags, NewMessage};
use regards_vault::{SecretKey, SecretKind};
use serde_json::Value;
use world::{Running, World};

const ACCOUNT: &str = "md";

const LUNCH: &[u8] = b"From: Lena <lena@example.org>\r\n\
To: Ada <ada@example.test>\r\n\
Subject: Lunch tomorrow?\r\n\
Message-ID: <lunch@example.org>\r\n\
Date: Mon, 21 Dec 2026 10:00:00 +0000\r\n\
Content-Type: text/plain; charset=utf-8\r\n\
\r\n\
Shall we meet at noon?\r\n";

const BUDGET: &[u8] = b"From: Bob <bob@example.org>\r\n\
To: Ada <ada@example.test>\r\n\
Subject: Budget\r\n\
Message-ID: <budget@example.org>\r\n\
Date: Mon, 21 Dec 2026 11:00:00 +0000\r\n\
MIME-Version: 1.0\r\n\
Content-Type: text/html; charset=utf-8\r\n\
\r\n\
<p>Here is the <b>budget</b>.</p>\r\n";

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

/// A world whose account holds the two messages above, sources stored, on a
/// server that never answers: no sync changes what is seeded. Their ids.
async fn seeded() -> (World, i64, i64) {
    let world = World::new(DEFAULT_LATE_SEND_GRACE).await;
    let closed_port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let secret_key = SecretKey::new(ACCOUNT, SecretKind::MailPassword);
    world.vault.set(&secret_key, &Secret::new("hunter2")).await.unwrap();
    let dirs = DataDirs::at(world.temp.path());
    let blobs = Blobs::new(dirs.blobs());
    let hashes = [blobs.put(LUNCH).unwrap(), blobs.put(BUDGET).unwrap()];
    let store = Store::open(&dirs).await.unwrap();
    let ids = store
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
                        uid_next: Some(3),
                        highest_modseq: None,
                        synced_at: 100,
                    },
                )?;
                let message = |uid: u32, subject: &str, from: Person, id: &str| NewMessage {
                    uid,
                    modseq: None,
                    flags: MessageFlags::default(),
                    received_at: Some(i64::from(uid) * 1_000),
                    size: Some(200),
                    headers: Headers {
                        subject: subject.into(),
                        from: Some(from),
                        message_id: Some(id.into()),
                        ..Headers::default()
                    },
                };
                let lena = Person {
                    name: Some("Lena".into()),
                    address: Some("lena@example.org".into()),
                };
                messages::upsert(
                    tx,
                    inbox,
                    &[
                        message(1, "Lunch tomorrow?", lena, "lunch@example.org"),
                        message(2, "Budget", bob(), "budget@example.org"),
                    ],
                )?;
                let stored = messages::by_uids(tx, inbox, &[1, 2])?;
                let id = |uid: u32| stored.iter().find(|m| m.uid == uid).unwrap().id;
                let (lunch, budget) = (id(1), id(2));
                messages::set_blob(tx, lunch, &hashes[0])?;
                messages::set_blob(tx, budget, &hashes[1])?;
                Ok((lunch, budget))
            }
        })
        .await
        .unwrap()
        .value;
    (world, ids.0, ids.1)
}

/// Ada's address, signed `signature`, and agents let triage the account.
async fn open_to_agents(desktop: &mut Client, signature: &str) -> IdentityView {
    let own: IdentityListResult = desktop
        .call(
            methods::IDENTITY_LIST,
            AccountRef {
                account_id: ACCOUNT.into(),
            },
        )
        .await
        .unwrap();
    let identity: IdentityView = desktop
        .call(
            methods::IDENTITY_SAVE,
            IdentitySaveParams {
                id: Some(own.identities[0].id),
                account_id: ACCOUNT.into(),
                name: "Ada".into(),
                email: "ada@example.test".into(),
                signature_id: None,
                signature: signature.into(),
            },
        )
        .await
        .unwrap();
    let _: Value = desktop
        .call(
            methods::ACCOUNT_SET_AGENT_ACCESS,
            AgentAccessParams {
                account_id: ACCOUNT.into(),
                access: AgentAccess::Triage,
            },
        )
        .await
        .unwrap();
    identity
}

#[tokio::test]
async fn an_agent_writes_markdown_and_its_signature_goes_below() {
    let (world, _, _) = seeded().await;
    let Running {
        endpoint,
        mut desktop,
        handle,
    } = world.start().await;
    open_to_agents(&mut desktop, "Ada Lovelace\nEngines Ltd").await;
    let mut agent = Client::connect(&endpoint, ClientKind::Mcp).await.unwrap();

    let draft: DraftView = agent
        .call(
            methods::DRAFT_CREATE,
            DraftCreateParams {
                account_id: ACCOUNT.into(),
                to: vec![bob()],
                // Tag characters spell words the person would not see.
                subject: format!("Budget{}", "\u{E0050}\u{E0041}\u{E0059}"),
                markdown: Some(
                    "Hi Bob,\n\n| Item | Cost |\n|---|---:|\n| Hosting | 120 CHF |\n\n\
                     **Thanks** and [the plan](https://example.com/plan)\u{200B}."
                        .into(),
                ),
                ..DraftCreateParams::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(draft.subject, "Budget");
    let html = draft.html.as_deref().unwrap();
    assert_eq!(
        html,
        "<p>Hi Bob,</p><table border=\"1\" cellpadding=\"6\" cellspacing=\"0\"><tbody>\
         <tr><th><p style=\"margin: 0\">Item</p></th><th style=\"text-align: right\"><p style=\"margin: 0\">Cost</p></th></tr>\
         <tr><td><p style=\"margin: 0\">Hosting</p></td><td style=\"text-align: right\"><p style=\"margin: 0\">120 CHF</p></td></tr>\
         </tbody></table>\
         <p><strong>Thanks</strong> and <a href=\"https://example.com/plan\">the plan</a>.</p>\
         <p>Ada Lovelace<br>Engines Ltd</p>"
    );
    assert!(draft.body.starts_with("Hi Bob,\n\nItem"), "{}", draft.body);
    assert!(draft.body.contains("Hosting | 120 CHF"), "{}", draft.body);
    assert!(
        draft
            .body
            .ends_with("Thanks and the plan <https://example.com/plan>.\n\nAda Lovelace\nEngines Ltd"),
        "{}",
        draft.body
    );

    // Its plain edit loses hidden characters too.
    let edited: DraftView = agent
        .call(
            methods::DRAFT_UPDATE,
            DraftUpdateParams {
                id: draft.id,
                to: vec![bob()],
                cc: Vec::new(),
                bcc: Vec::new(),
                subject: "Budget\u{202E}".into(),
                body: "Pay\u{2066}pal".into(),
                html: None,
            },
        )
        .await
        .unwrap();
    assert_eq!((edited.subject.as_str(), edited.body.as_str()), ("Budget", "Paypal"));

    // The person's own subject is theirs, whatever it holds.
    let theirs: DraftView = desktop
        .call(
            methods::DRAFT_UPDATE,
            DraftUpdateParams {
                id: draft.id,
                to: vec![bob()],
                cc: Vec::new(),
                bcc: Vec::new(),
                subject: "Love ❤\u{FE0F}\u{200B}".into(),
                body: "Hello".into(),
                html: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(theirs.subject, "Love ❤\u{FE0F}\u{200B}");
    handle.abort();
}

#[tokio::test]
async fn markdown_that_cannot_be_written_is_refused() {
    let (world, _, _) = seeded().await;
    let Running {
        endpoint,
        mut desktop,
        handle,
    } = world.start().await;
    open_to_agents(&mut desktop, "").await;
    let mut agent = Client::connect(&endpoint, ClientKind::Mcp).await.unwrap();
    let create = |body: &str, markdown: String| DraftCreateParams {
        account_id: ACCOUNT.into(),
        body: body.into(),
        markdown: Some(markdown),
        ..DraftCreateParams::default()
    };

    let both = refusal(
        agent
            .call::<_, DraftView>(methods::DRAFT_CREATE, create("Hello", "**Hello**".into()))
            .await,
    );
    assert_eq!(both.code, codes::INVALID_PARAMS, "{}", both.message);

    // A picture shows a file of the draft's own, never one from the web.
    let picture = refusal(
        agent
            .call::<_, DraftView>(
                methods::DRAFT_CREATE,
                create("", "See ![chart](https://tracker.test/p.gif)".into()),
            )
            .await,
    );
    assert_eq!(picture.code, codes::INVALID_PARAMS);
    assert!(
        picture.message.contains("https://tracker.test/p.gif"),
        "{}",
        picture.message
    );

    let started = std::time::Instant::now();
    let many = refusal(
        agent
            .call::<_, DraftView>(methods::DRAFT_CREATE, create("", "- item\n".repeat(20_000)))
            .await,
    );
    assert_eq!(many.code, codes::INVALID_PARAMS, "{}", many.message);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );

    let drafts: Value = agent
        .call(methods::DRAFT_LIST, serde_json::json!({ "account_id": ACCOUNT }))
        .await
        .unwrap();
    assert_eq!(drafts["drafts"].as_array().unwrap().len(), 0, "{drafts}");
    handle.abort();
}

#[tokio::test]
async fn replies_and_forwards_take_markdown_above_the_signature_and_the_quote() {
    let (world, lunch, budget) = seeded().await;
    let Running {
        endpoint,
        mut desktop,
        handle,
    } = world.start().await;
    let identity = open_to_agents(&mut desktop, "Ada").await;
    let mut agent = Client::connect(&endpoint, ClientKind::Mcp).await.unwrap();

    // A plain message: its quote shown as the composer shows plain text.
    let reply: DraftView = agent
        .call(
            methods::DRAFT_REPLY,
            DraftReplyParams {
                message_id: lunch,
                markdown: Some("Sure, **noon** works.".into()),
                ..DraftReplyParams::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(reply.subject, "Re: Lunch tomorrow?");
    let html = reply.html.as_deref().unwrap();
    assert!(
        html.starts_with("<p>Sure, <strong>noon</strong> works.</p><p>Ada</p><p>On "),
        "{html}"
    );
    assert!(
        html.ends_with("wrote:</p><blockquote><p>Shall we meet at noon?</p></blockquote>"),
        "{html}"
    );
    assert!(
        reply.body.starts_with("Sure, noon works.\n\nAda\n\nOn "),
        "{}",
        reply.body
    );
    assert!(
        reply.body.trim_end().ends_with("> Shall we meet at noon?"),
        "{}",
        reply.body
    );

    // A formatted signature goes in formatted, its picture the draft's own.
    let card: SignatureView = desktop
        .call(
            methods::SIGNATURE_SAVE,
            SignatureSaveParams {
                id: None,
                name: "Card".into(),
                body: "Ada Lovelace".into(),
                html: Some(
                    "<p><strong>Ada Lovelace</strong></p>\
                     <p><img src=\"data:image/png;base64,iVBORw0KGgo=\" alt=\"Logo\"></p>"
                        .into(),
                ),
            },
        )
        .await
        .unwrap();
    let _: IdentityView = desktop
        .call(
            methods::IDENTITY_SET_SIGNATURE,
            IdentitySetSignatureParams {
                id: identity.id,
                signature_id: Some(card.id),
            },
        )
        .await
        .unwrap();

    // A formatted message: quoted formatted, under the words and the card.
    let reply: DraftView = agent
        .call(
            methods::DRAFT_REPLY,
            DraftReplyParams {
                message_id: budget,
                markdown: Some("Looks *right*.".into()),
                ..DraftReplyParams::default()
            },
        )
        .await
        .unwrap();
    let html = reply.html.as_deref().unwrap();
    assert!(
        html.starts_with("<p>Looks <em>right</em>.</p><p><strong>Ada Lovelace</strong></p><p><img src=\"cid:"),
        "{html}"
    );
    assert!(html.contains("<blockquote type=\"cite\">"), "{html}");
    assert!(html.contains("<b>budget</b>"), "{html}");
    let pictures: Vec<_> = reply
        .attachments
        .iter()
        .filter(|file| file.content_id.is_some())
        .collect();
    assert_eq!(pictures.len(), 1, "{:?}", reply.attachments);
    assert!(
        html.contains(&format!("cid:{}", pictures[0].content_id.as_deref().unwrap())),
        "{html}"
    );

    let forward: DraftView = agent
        .call(
            methods::DRAFT_FORWARD,
            DraftForwardParams {
                id: budget,
                markdown: Some("FYI, see below.".into()),
                ..DraftForwardParams::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(forward.subject, "Fwd: Budget");
    let html = forward.html.as_deref().unwrap();
    assert!(
        html.starts_with("<p>FYI, see below.</p><p><strong>Ada Lovelace</strong></p>"),
        "{html}"
    );
    assert!(html.contains("<b>budget</b>"), "{html}");
    assert!(
        forward.body.starts_with("FYI, see below.\n\nAda Lovelace\n\n"),
        "{}",
        forward.body
    );

    // A forwarded file is not one the agent attached to show.
    let picture = refusal(
        agent
            .call::<_, DraftView>(
                methods::DRAFT_FORWARD,
                DraftForwardParams {
                    id: budget,
                    markdown: Some(format!("![x]({})", "logo.png")),
                    ..DraftForwardParams::default()
                },
            )
            .await,
    );
    assert_eq!(picture.code, codes::INVALID_PARAMS);
    handle.abort();
}

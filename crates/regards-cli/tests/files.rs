//! Files and Markdown the `regards` command reads for an agent (ADR-0023
//! §1, §8): the real binary against a daemon whose account is open to
//! agents. How the daemon keeps and flags files is tested in the daemon;
//! here, that the command reads what it names, sends it in parts, and
//! refuses what it should before anything is made.

use regards_core::agents::Access;
use regards_core::headers::{Headers, Person};
use regards_core::mailbox::Role;
use regards_core::paths::{DATA_DIR_ENV, DataDirs};
use regards_core::secret::Secret;
use regards_daemon::Daemon;
use regards_ipc::protocol::MAX_FILE_PART;
use regards_store::Store;
use regards_store::accounts::{self, AuthKind, NewAccount, Security, Server};
use regards_store::blobs::Blobs;
use regards_store::mailboxes::{self, RemoteMailbox, SyncPoint};
use regards_store::messages::{self, MessageFlags, NewMessage};
use regards_vault::{SecretKey, SecretKind, Vault};
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;

const ACCOUNT: &str = "files";

/// Bob's figures, a PDF attached.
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

/// `regards --json <args>`, given `stdin`: its exit code and what it printed.
async fn regards(data: &Path, args: &[&str], stdin: &[u8]) -> (i32, Value) {
    let (data, args, stdin) = (
        data.to_owned(),
        args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>(),
        stdin.to_vec(),
    );
    let output = tokio::task::spawn_blocking(move || {
        let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_regards"))
            .arg("--json")
            .args(&args)
            .env(DATA_DIR_ENV, &data)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        // It may not read it, nor wait for it.
        let _ = child.stdin.take().unwrap().write_all(&stdin);
        child.wait_with_output().unwrap()
    })
    .await
    .unwrap();
    let printed = String::from_utf8(output.stdout).unwrap();
    let value = serde_json::from_str(printed.trim()).unwrap_or_else(|_| panic!("not JSON: {printed:?}"));
    (output.status.code().unwrap_or(-1), value)
}

/// An account open to agents at Triage, on a server that never answers,
/// holding Bob's figures. The message's id.
async fn seeded(dirs: &DataDirs, vault: &Vault) -> i64 {
    let closed_port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let secret_key = SecretKey::new(ACCOUNT, SecretKind::MailPassword);
    vault.set(&secret_key, &Secret::new("hunter2")).await.unwrap();
    let hash = Blobs::new(dirs.blobs()).put(FIGURES).unwrap();
    let store = Store::open(dirs).await.unwrap();
    store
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
                accounts::set_agent_access(tx, ACCOUNT, Access::Triage)?;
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
                            from: Some(Person {
                                name: Some("Bob".into()),
                                address: Some("bob@example.org".into()),
                            }),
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
        .value
}

fn names(draft: &Value) -> Vec<&str> {
    draft["attachments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file["name"].as_str().unwrap())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_command_reads_files_for_an_agent_and_sends_them_in_parts() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = DataDirs::at(temp.path());
    let vault = Vault::in_memory();
    let figures = seeded(&dirs, &vault).await;
    let daemon = Daemon::bind(dirs.clone()).await.unwrap().with_vault(vault);
    let handle = tokio::spawn(daemon.serve(std::future::pending()));
    let data = temp.path();

    let elsewhere = tempfile::tempdir().unwrap();
    let path = |name: &str| elsewhere.path().join(name).to_str().unwrap().to_owned();
    std::fs::write(path("note.md"), "Here are **the figures**.\n").unwrap();
    std::fs::write(path("report.pdf"), b"%PDF-1.7\n").unwrap();
    // More than one part.
    let big: Vec<u8> = (0..MAX_FILE_PART + 10).map(|i| (i % 251) as u8).collect();
    std::fs::write(path("big.bin"), &big).unwrap();

    // A file that is not there: refused before any draft is made.
    let (code, lost) = regards(
        data,
        &[
            "write",
            "--account-id",
            ACCOUNT,
            "--subject",
            "Lost",
            "--attach",
            &path("lost.pdf"),
        ],
        b"",
    )
    .await;
    assert_eq!(code, 6, "{lost}");
    let (_, drafts) = regards(data, &["drafts"], b"").await;
    assert_eq!(drafts["drafts"], json!([]), "nothing made");

    // A new draft, its Markdown from a file, with this computer's files and a stored message's.
    let (code, draft) = regards(
        data,
        &[
            "write",
            "--account-id",
            ACCOUNT,
            "--to",
            "bob@example.org",
            "--subject",
            "Figures",
            "--markdown-file",
            &path("note.md"),
            "--attach",
            &path("report.pdf"),
            &path("big.bin"),
            "--attach-from",
            &figures.to_string(),
            "0",
        ],
        b"",
    )
    .await;
    assert_eq!(code, 0, "{draft}");
    assert_eq!(draft["markdown"], "Here are **the figures**.", "as the daemon keeps it");
    assert_eq!(names(&draft), ["figures.pdf", "report.pdf", "big.bin"]);
    let files = draft["attachments"].as_array().unwrap();
    assert_eq!(files[0]["agent"], json!({ "kind": "message", "message_id": figures }));
    assert_eq!(files[1]["agent"]["kind"], "upload");
    let said = files[1]["agent"]["said"].as_str().unwrap();
    assert!(said.ends_with("report.pdf") && !said.starts_with(r"\\?\"), "{said}");
    assert_eq!(files[1]["mime"], "application/pdf");
    assert_eq!(files[2]["size"], big.len());
    assert_eq!(
        draft["link"].as_str().unwrap(),
        format!("regards://draft/{}", draft["id"])
    );
    let id = draft["id"].to_string();

    // Standard input: a file of a given name, then new Markdown.
    let (code, draft) = regards(data, &["attach", &id, "--stream", "notes.txt"], b"one\ntwo\n").await;
    assert_eq!(code, 0, "{draft}");
    let notes = draft["attachments"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        (notes["name"].as_str(), notes["size"].as_u64()),
        (Some("notes.txt"), Some(8))
    );
    assert_eq!(notes["agent"], json!({ "kind": "upload" }), "no path to say");
    let (code, draft) = regards(data, &["revise", &id, "--markdown", "-"], b"The figures, *revised*.").await;
    assert_eq!(code, 0, "{draft}");
    assert_eq!(draft["markdown"], "The figures, *revised*.");

    // Regards' own data folder is not sent from, however it is named.
    let own = dirs.mail_db();
    let (code, refused) = regards(data, &["attach", &id, own.to_str().unwrap()], b"").await;
    assert_eq!(code, 5, "{refused}");
    assert!(
        refused["error"]["message"]
            .as_str()
            .unwrap()
            .contains("own data folder")
    );
    let (code, unclear) = regards(data, &["attach", &id], b"").await;
    assert_eq!(code, 2, "{unclear}");

    // A file an agent added comes off again.
    let (code, draft) = regards(data, &["detach", &id, &notes["id"].to_string()], b"").await;
    assert_eq!(code, 0, "{draft}");
    assert_eq!(names(&draft), ["figures.pdf", "report.pdf", "big.bin"]);

    handle.abort();
}

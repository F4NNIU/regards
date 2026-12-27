//! What an agent can ask for at all (ADR-0006, ADR-0012): every method of the
//! protocol is refused to it unless it is listed here. A new method is the
//! app's alone until someone adds it, having thought about agents.

#[path = "../../regards-imap/tests/support/fake_imap.rs"]
mod fake_imap;
#[path = "../../regards-smtp/tests/support/fake_smtp.rs"]
mod fake_smtp;
#[path = "support/world.rs"]
mod world;

use futures_util::future::join_all;
use regards_daemon::DEFAULT_LATE_SEND_GRACE;
use regards_ipc::protocol::{ClientKind, codes, methods};
use regards_ipc::{Client, ClientError};
use serde_json::Value;
use world::{Running, World};

/// Each checks the account's access level, or tells nothing of anyone's mail.
const FOR_AGENTS: &[&str] = &[
    methods::HELLO,
    methods::DAEMON_HEALTH,
    methods::DAEMON_SHUTDOWN,
    methods::ACCOUNT_LIST,
    methods::HOLD_GET,
    methods::ACCESS_ASK,
    methods::MAILBOX_LIST,
    methods::MESSAGE_LIST,
    methods::SEARCH,
    methods::SEARCH_SERVER,
    methods::MESSAGE_GET,
    methods::MESSAGE_SOURCE,
    methods::ATTACHMENT_PREVIEW,
    methods::MESSAGE_HTML,
    methods::MESSAGE_DELETE,
    methods::DRAFT_CREATE,
    methods::DRAFT_REPLY,
    methods::DRAFT_FORWARD,
    methods::DRAFT_AGAIN,
    methods::DRAFT_GET,
    methods::DRAFT_CHECK,
    methods::DRAFT_LIST,
    methods::DRAFT_UPDATE,
    methods::DRAFT_REVISE,
    methods::DRAFT_DELETE,
    methods::DRAFT_DETACH,
    methods::DRAFT_ADD_FILE,
    methods::DRAFT_COPY_FILE,
    methods::SIGNATURE_LIST,
    methods::SIGNATURE_SUGGEST,
    methods::VOICE_SUGGEST,
    methods::NOTE_LIST,
    methods::NOTE_ADD,
    methods::NOTE_REMOVE,
    methods::SERVER_STATUS,
    methods::MEMORY_GET,
    methods::DRAFT_SET_FROM,
    methods::DRAFT_SEND,
    methods::PEOPLE_SUGGEST,
    methods::CONTACTS_LOOKUP,
    methods::CONTACTS_SEARCH,
    methods::MESSAGE_PIN,
    methods::MESSAGE_MUTE,
    methods::MESSAGE_PRIORITY,
    methods::MESSAGE_SET_ASIDE,
    methods::SMART_OVERVIEW,
    methods::MESSAGE_EXPLAIN,
    methods::SENDER_BLOCK,
    methods::SENDER_SET,
    methods::MESSAGE_REMIND,
    methods::MESSAGE_SNOOZE,
    methods::MESSAGE_VIEW,
    methods::MESSAGE_CONVERSATION_IDS,
    methods::MESSAGE_LABELS,
    methods::MESSAGE_SET_LABELS,
    methods::THREAD_GET,
    methods::MESSAGE_SET_FLAGS,
    methods::MESSAGE_MOVE,
    methods::MESSAGE_ARCHIVE,
    methods::MESSAGE_TRASH,
];

/// Every method's name, from the protocol's source: Rust cannot list constants.
fn every_method() -> Vec<&'static str> {
    let source = include_str!("../../regards-ipc/src/protocol.rs");
    let (_, module) = source.split_once("pub mod methods {").unwrap();
    let (module, _) = module.split_once("\n}").unwrap();
    let mut names = Vec::new();
    for constant in module.split("pub const ").skip(1) {
        let (_, value) = constant.split_once('"').unwrap();
        names.push(value.split_once('"').unwrap().0);
    }
    names
}

#[tokio::test]
async fn an_agent_is_refused_every_method_not_meant_for_it() {
    let every = every_method();
    assert!(every.len() > 150, "only {} methods found", every.len());
    for listed in FOR_AGENTS {
        assert!(every.contains(listed), "{listed} is no longer a method");
    }

    let refused: Vec<&str> = every.into_iter().filter(|one| !FOR_AGENTS.contains(one)).collect();
    // A few at a time, each with a daemon of its own: how fast agents may ask is limited.
    let reached = join_all(refused.chunks(25).map(reached)).await.concat();
    assert!(
        reached.is_empty(),
        "an agent got past the refusal:\n{}",
        reached.join("\n")
    );
}

/// Those of `names` that answer an agent anything but a refusal, and what they answer.
async fn reached(names: &[&str]) -> Vec<String> {
    let world = World::new(DEFAULT_LATE_SEND_GRACE).await;
    let Running {
        endpoint,
        desktop: _desktop,
        handle,
    } = world.start().await;
    let mut agent = Client::connect(&endpoint, ClientKind::Mcp).await.unwrap();
    let mut reached = Vec::new();
    for name in names {
        match agent.call::<_, Value>(name, Value::Null).await {
            Err(ClientError::Rpc(error)) if error.code == codes::FORBIDDEN => {}
            other => reached.push(format!("{name}: {other:?}")),
        }
    }
    handle.abort();
    reached
}

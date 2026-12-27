//! End-to-end tests of the daemon over the real per-user transport.

use futures_util::SinkExt;
use regards_core::paths::DataDirs;
use regards_daemon::{Daemon, DaemonError};
use regards_ipc::protocol::{ClientKind, Principal, Request, ServerMessage, codes, methods};
use regards_ipc::{Client, Endpoint, UiToken, framing, transport};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::task::JoinHandle;

async fn start(dirs: DataDirs) -> (Endpoint, JoinHandle<()>) {
    let daemon = Daemon::bind(dirs).await.expect("daemon binds");
    let endpoint = daemon.endpoint().clone();
    let handle = tokio::spawn(daemon.serve(std::future::pending()));
    (endpoint, handle)
}

async fn raw_request(endpoint: &Endpoint, request: Value) -> ServerMessage {
    let mut framed = framing::framed(transport::connect(endpoint).await.unwrap());
    framing::send(&mut framed, &request).await.unwrap();
    framing::recv(&mut framed).await.unwrap().unwrap()
}

fn error_code(message: ServerMessage) -> i32 {
    match message {
        ServerMessage::Response(response) => response.error.expect("an error response").code,
        ServerMessage::Notification(notification) => panic!("unexpected notification {notification:?}"),
    }
}

#[tokio::test]
async fn handshake_health_and_shutdown() {
    let temp = tempfile::tempdir().unwrap();
    let (endpoint, handle) = start(DataDirs::at(temp.path())).await;

    let mut client = Client::connect(&endpoint, ClientKind::Cli).await.unwrap();
    assert_eq!(client.hello().protocol_version, 1);
    assert_eq!(client.hello().principal, Principal::Agent);
    assert!(client.is_same_build());

    let health = client.health().await.unwrap();
    assert_eq!(health.status, "ok");
    assert_eq!(health.pid, std::process::id());

    client.shutdown().await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .expect("daemon stops after shutdown")
        .unwrap();

    // The lock is released, so a new daemon can start on the same data directory.
    let (_endpoint, again) = start(DataDirs::at(temp.path())).await;
    again.abort();
}

#[tokio::test]
async fn while_the_app_is_open_only_the_app_stops_the_daemon() {
    let temp = tempfile::tempdir().unwrap();
    let token = UiToken::generate().unwrap();
    let daemon = Daemon::bind(DataDirs::at(temp.path()))
        .await
        .unwrap()
        .with_ui_token(token.clone());
    let endpoint = daemon.endpoint().clone();
    let handle = tokio::spawn(daemon.serve(std::future::pending()));

    let mut app = Client::connect_with(&endpoint, ClientKind::Desktop, Some(&token))
        .await
        .unwrap();
    let mut agent = Client::connect(&endpoint, ClientKind::Cli).await.unwrap();
    let refused = agent.shutdown().await;
    assert!(matches!(refused, Err(regards_ipc::ClientError::Rpc(ref e)) if e.code == codes::CONFLICT));
    app.health().await.expect("it still serves the app");

    // The app closed: the installer, or the person in a terminal, may stop it.
    drop(app);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while agent.shutdown().await.is_err() {
        assert!(std::time::Instant::now() < deadline, "still refused");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .expect("the daemon stops")
        .unwrap();
}

#[tokio::test]
async fn a_second_daemon_for_the_same_data_dir_is_rejected() {
    let temp = tempfile::tempdir().unwrap();
    let _first = Daemon::bind(DataDirs::at(temp.path())).await.unwrap();
    let second = Daemon::bind(DataDirs::at(temp.path())).await;
    assert!(
        matches!(second, Err(DaemonError::AlreadyRunning(_))),
        "got {:?}",
        second.err()
    );
}

#[tokio::test]
async fn requests_before_hello_are_rejected() {
    let temp = tempfile::tempdir().unwrap();
    let (endpoint, handle) = start(DataDirs::at(temp.path())).await;
    let request = serde_json::to_value(Request::new(1, methods::DAEMON_HEALTH, Value::Null)).unwrap();
    assert_eq!(
        error_code(raw_request(&endpoint, request).await),
        codes::HANDSHAKE_REQUIRED
    );
    handle.abort();
}

#[tokio::test]
async fn hello_without_a_common_protocol_version_is_rejected() {
    let temp = tempfile::tempdir().unwrap();
    let (endpoint, handle) = start(DataDirs::at(temp.path())).await;
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "hello",
        "params": { "protocol_versions": [999], "build_id": "test", "client_kind": "cli" }
    });
    assert_eq!(
        error_code(raw_request(&endpoint, request).await),
        codes::UNSUPPORTED_PROTOCOL
    );
    handle.abort();
}

#[tokio::test]
async fn unknown_methods_and_malformed_json_get_errors() {
    let temp = tempfile::tempdir().unwrap();
    let (endpoint, handle) = start(DataDirs::at(temp.path())).await;

    let mut client = Client::connect(&endpoint, ClientKind::Cli).await.unwrap();
    let unknown = client
        .call::<_, Value>("no.such.method", Value::Null)
        .await
        .unwrap_err();
    assert!(matches!(unknown, regards_ipc::ClientError::Rpc(ref e) if e.code == codes::METHOD_NOT_FOUND));

    let mut framed = framing::framed(transport::connect(&endpoint).await.unwrap());
    framed
        .send(bytes::Bytes::from_static(b"this is not json"))
        .await
        .unwrap();
    let reply: ServerMessage = framing::recv(&mut framed).await.unwrap().unwrap();
    assert_eq!(error_code(reply), codes::PARSE_ERROR);

    handle.abort();
}

#[tokio::test]
async fn only_the_handed_off_token_gives_the_ui_principal() {
    let temp = tempfile::tempdir().unwrap();
    let token = UiToken::generate().unwrap();
    let daemon = Daemon::bind(DataDirs::at(temp.path()))
        .await
        .unwrap()
        .with_ui_token(token.clone());
    let endpoint = daemon.endpoint().clone();
    let handle = tokio::spawn(daemon.serve(std::future::pending()));

    let desktop = Client::connect_with(&endpoint, ClientKind::Desktop, Some(&token))
        .await
        .unwrap();
    assert_eq!(desktop.principal(), Principal::Ui);

    // No token: an agent, whatever the client says it is.
    let unauthenticated = Client::connect(&endpoint, ClientKind::Desktop).await.unwrap();
    assert_eq!(unauthenticated.principal(), Principal::Agent);

    let wrong = Client::connect_with(&endpoint, ClientKind::Desktop, Some(&UiToken::generate().unwrap())).await;
    assert!(
        matches!(wrong, Err(regards_ipc::ClientError::Rpc(ref e)) if e.code == codes::FORBIDDEN),
        "a wrong token must be refused, not downgraded"
    );
    handle.abort();
}

#[tokio::test]
async fn a_daemon_without_a_token_refuses_every_token() {
    let temp = tempfile::tempdir().unwrap();
    let (endpoint, handle) = start(DataDirs::at(temp.path())).await;
    let result = Client::connect_with(&endpoint, ClientKind::Desktop, Some(&UiToken::generate().unwrap())).await;
    assert!(matches!(result, Err(regards_ipc::ClientError::Rpc(ref e)) if e.code == codes::FORBIDDEN));
    handle.abort();
}

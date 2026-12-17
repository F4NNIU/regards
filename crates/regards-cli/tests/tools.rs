//! The mail commands as agents run them: the real `regards` binary against
//! a daemon on a scratch data directory. What they find is tested in the
//! daemon; here, that each command reaches it and answers as documented.

use regards_core::paths::{DATA_DIR_ENV, DataDirs};
use regards_daemon::Daemon;
use serde_json::Value;
use std::path::Path;

/// `regards --json <args>`: its exit code and what it printed.
async fn regards(data: &Path, args: &[&str]) -> (i32, Value) {
    let (data, args): (std::path::PathBuf, Vec<String>) =
        (data.to_owned(), args.iter().map(|a| (*a).to_owned()).collect());
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new(env!("CARGO_BIN_EXE_regards"))
            .arg("--json")
            .args(&args)
            .env(DATA_DIR_ENV, &data)
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    let printed = String::from_utf8(output.stdout).unwrap();
    let value = serde_json::from_str(printed.trim()).unwrap_or_else(|_| panic!("not JSON: {printed:?}"));
    (output.status.code().unwrap_or(-1), value)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_mail_commands_reach_the_daemon_and_answer_in_json() {
    let temp = tempfile::tempdir().unwrap();
    let daemon = Daemon::bind(DataDirs::at(temp.path())).await.unwrap();
    let handle = tokio::spawn(daemon.serve(std::future::pending()));
    let data = temp.path();

    // Nothing open to agents: nothing listed, nothing found.
    // An empty list says where accounts are opened to agents.
    let (code, accounts) = regards(data, &["accounts"]).await;
    assert_eq!((code, &accounts["accounts"]), (0, &serde_json::json!([])));
    assert!(accounts["hint"].as_str().unwrap().contains("Settings › Agents"));
    let (code, found) = regards(data, &["search", "garden", "from:lena"]).await;
    assert_eq!(code, 0);
    assert_eq!(found["messages"], serde_json::json!([]));

    // What does not exist, or is not allowed: an error, as JSON, and its exit code.
    let (code, missing) = regards(data, &["read", "999"]).await;
    assert_eq!(code, 6);
    assert_eq!(missing["error"]["code"], -32004);
    let (code, refused) = regards(data, &["folders", "--account-id", "nobody"]).await;
    assert_eq!((code, refused["error"]["code"].as_i64()), (6, Some(-32004)));
    let (code, unsent) = regards(data, &["send", "1"]).await;
    assert_eq!((code, unsent["error"]["message"].as_str()), (6, Some("no such draft")));

    // Checked before asking the daemon.
    let (code, unclear) = regards(data, &["mark", "4"]).await;
    assert_eq!(
        (code, unclear["error"]["message"].as_str()),
        (2, Some("say read, flagged or both"))
    );
    let (code, unclear) = regards(data, &["snooze", "4", "--until", "soon"]).await;
    assert_eq!(code, 2, "{unclear}");

    handle.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn regards_mcp_serves_the_same_tools_over_stdio() {
    use std::io::{BufRead, BufReader, Write};
    let temp = tempfile::tempdir().unwrap();
    let daemon = Daemon::bind(DataDirs::at(temp.path())).await.unwrap();
    let handle = tokio::spawn(daemon.serve(std::future::pending()));
    let data = temp.path().to_owned();

    let replies = tokio::task::spawn_blocking(move || {
        let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_regards"))
            .arg("mcp")
            .env(DATA_DIR_ENV, &data)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut ask = |message: Value, answered: bool| -> Option<Value> {
            writeln!(input, "{message}").unwrap();
            input.flush().unwrap();
            answered.then(|| {
                let mut line = String::new();
                output.read_line(&mut line).unwrap();
                serde_json::from_str(&line).unwrap()
            })
        };
        let hello = ask(
            serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": { "protocolVersion": "2025-06-18", "capabilities": {},
                            "clientInfo": { "name": "test", "version": "1" } } }),
            true,
        );
        ask(
            serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            false,
        );
        let listed = ask(
            serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
            true,
        );
        let accounts = ask(
            serde_json::json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call",
                "params": { "name": "accounts", "arguments": {} } }),
            true,
        );
        let missing = ask(
            serde_json::json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call",
                "params": { "name": "read", "arguments": { "message_id": 999 } } }),
            true,
        );
        let signatures = ask(
            serde_json::json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call",
                "params": { "name": "signatures", "arguments": {} } }),
            true,
        );
        let suggested = ask(
            serde_json::json!({ "jsonrpc": "2.0", "id": 6, "method": "tools/call",
                "params": { "name": "suggest_signature", "arguments": {
                    "action": "save", "name": "Lumen", "text": "Ada", "default_for": ["ada@example.test"] } } }),
            true,
        );
        drop(input);
        let status = child.wait().unwrap();
        (
            hello.unwrap(),
            listed.unwrap(),
            accounts.unwrap(),
            missing.unwrap(),
            (signatures.unwrap(), suggested.unwrap()),
            status,
        )
    })
    .await
    .unwrap();
    let (hello, listed, accounts, missing, (signatures, suggested), status) = replies;

    assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
    let names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"search") && names.contains(&"send") && names.contains(&"hold"));
    assert_eq!(accounts["result"]["isError"], false);
    assert_eq!(
        accounts["result"]["structuredContent"]["accounts"],
        serde_json::json!([])
    );
    assert!(accounts["result"]["structuredContent"]["hint"].is_string());
    assert_eq!(missing["result"]["isError"], true);
    assert_eq!(missing["result"]["structuredContent"]["error"]["code"], -32004);

    // Signatures (ADR-0021, amended): read, and suggested in the daemon's own shape.
    let tool = |name: &str| {
        listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap_or_else(|| panic!("{name} is not listed"))
            .clone()
    };
    assert_eq!(tool("signatures")["annotations"]["readOnlyHint"], true);
    let suggest = tool("suggest_signature");
    let schema = &suggest["inputSchema"];
    assert_eq!(schema["required"], serde_json::json!(["action"]));
    assert_eq!(
        schema["properties"]["action"]["enum"],
        serde_json::json!(["save", "remove", "default"])
    );
    assert_eq!(schema["properties"]["default_for"]["type"], "array");
    assert!(
        suggest["description"]
            .as_str()
            .unwrap()
            .contains("always waits for the person")
    );
    assert_eq!(signatures["result"]["isError"], false);
    assert_eq!(
        signatures["result"]["structuredContent"]["signatures"],
        serde_json::json!([])
    );
    // No account is open to agents: the address is not there for it.
    assert_eq!(suggested["result"]["isError"], true);
    assert_eq!(suggested["result"]["structuredContent"]["error"]["code"], -32004);
    assert!(status.success(), "ends when its input does");
    handle.abort();
}

//! An agent asks for access (ADR-0012 §2): the person answers in the app,
//! and a closed account stays invisible to the agent whatever it asks.

#[path = "../../regards-imap/tests/support/fake_imap.rs"]
mod fake_imap;
#[path = "../../regards-smtp/tests/support/fake_smtp.rs"]
mod fake_smtp;
#[path = "support/world.rs"]
mod world;

use regards_daemon::DEFAULT_LATE_SEND_GRACE;
use regards_ipc::protocol::{
    AccessAskParams, AccessAskResult, AccessGrantParams, AccessRequestListResult, AccessRequestRef,
    AccessRequestStatus, AccessRequestView, AccountSummary, AgentAccess, AgentAccessParams, ClientKind, NoticeKind,
    NoticeListResult, RpcError, codes, methods,
};
use regards_ipc::{Client, ClientError};
use serde_json::Value;
use world::{Running, World};

fn refusal<T: std::fmt::Debug>(result: Result<T, ClientError>) -> RpcError {
    match result {
        Err(ClientError::Rpc(error)) => error,
        other => panic!("expected an RPC error, got {other:?}"),
    }
}

fn asking(level: AgentAccess, account: Option<&str>) -> AccessAskParams {
    AccessAskParams {
        level,
        account: account.map(str::to_owned),
        reason: Some("Five drafts for\nthe newsletter".into()),
    }
}

async fn ask(agent: &mut Client, level: AgentAccess, account: Option<&str>) -> AccessAskResult {
    agent.call(methods::ACCESS_ASK, asking(level, account)).await.unwrap()
}

async fn grant(
    desktop: &mut Client,
    id: i64,
    accounts: &[&str],
    level: AgentAccess,
) -> Result<AccessRequestView, ClientError> {
    desktop
        .call(
            methods::ACCESS_GRANT,
            AccessGrantParams {
                id,
                account_ids: accounts.iter().map(|id| (*id).to_owned()).collect(),
                level,
            },
        )
        .await
}

async fn accounts(client: &mut Client) -> Vec<AccountSummary> {
    client.call(methods::ACCOUNT_LIST, Value::Null).await.unwrap()
}

#[tokio::test]
async fn an_agent_asks_and_the_person_opens_or_declines_in_the_app() {
    let world = World::new(DEFAULT_LATE_SEND_GRACE).await;
    let Running {
        endpoint,
        mut desktop,
        handle,
    } = world.start().await;
    let ada = world.add_account(&mut desktop).await;
    let bo = world.add_account_as(&mut desktop, "Bo", "bo@example.test").await;
    let mut agent = Client::connect_as(&endpoint, ClientKind::Mcp, None, Some("Claude Code"))
        .await
        .unwrap();
    assert!(accounts(&mut agent).await.is_empty());

    // Off is not something to ask for, and the app does not ask.
    let off = refusal(
        agent
            .call::<_, Value>(methods::ACCESS_ASK, asking(AgentAccess::Off, None))
            .await,
    );
    assert_eq!(off.code, codes::INVALID_PARAMS);
    let by_app = refusal(
        desktop
            .call::<_, Value>(methods::ACCESS_ASK, asking(AgentAccess::Read, None))
            .await,
    );
    assert_eq!(by_app.code, codes::FORBIDDEN);

    // Asked for an account here and for one that is not: the same answer.
    let for_ada = ask(&mut agent, AgentAccess::Triage, Some("ADA@example.test")).await;
    let for_nobody = ask(&mut agent, AgentAccess::Triage, Some("nobody@example.test")).await;
    for asked in [&for_ada, &for_nobody] {
        assert_eq!(asked.status, AccessRequestStatus::Pending);
        assert!(asked.request_id.is_some() && asked.expires_at.is_some() && asked.retry_after.is_none());
        assert!(asked.message.contains("Settings › Agents"), "{}", asked.message);
    }
    assert_eq!(for_ada.message, for_nobody.message);
    assert_ne!(for_ada.request_id, for_nobody.request_id);
    let (ada_request, nobody_request) = (for_ada.request_id.unwrap(), for_nobody.request_id.unwrap());

    // Asked again while it waits: that one, and the person is not told twice.
    let again = ask(&mut agent, AgentAccess::Triage, Some("ada@example.test")).await;
    assert_eq!(again.request_id, Some(ada_request));
    let told: NoticeListResult = desktop.call(methods::NOTICE_LIST, Value::Null).await.unwrap();
    let wants: Vec<_> = told
        .notices
        .iter()
        .filter(|notice| notice.kind == NoticeKind::AgentWantsAccess)
        .collect();
    assert_eq!(wants.len(), 2);
    assert_eq!(wants[0].account_id, None);
    assert_eq!(wants[0].subject, "ADA@example.test");
    assert_eq!(wants[0].people[0].name.as_deref(), Some("Claude Code"));

    // Agents neither see the requests nor answer them.
    for (method, params) in [
        (methods::ACCESS_REQUESTS, Value::Null),
        (methods::ACCESS_DECLINE, serde_json::json!({ "id": ada_request })),
        (
            methods::ACCESS_GRANT,
            serde_json::json!({ "id": ada_request, "account_ids": [ada.id], "level": "triage" }),
        ),
    ] {
        let refused = refusal(agent.call::<_, Value>(method, params).await);
        assert_eq!(refused.code, codes::FORBIDDEN, "{method}");
    }

    // The app sees who asks, for what, why, and the account it named if it is one here.
    let listed: AccessRequestListResult = desktop.call(methods::ACCESS_REQUESTS, Value::Null).await.unwrap();
    assert_eq!(
        listed.requests.iter().map(|r| r.id).collect::<Vec<_>>(),
        [ada_request, nobody_request]
    );
    let first = &listed.requests[0];
    assert_eq!(
        (first.app.as_deref(), first.client.as_str(), first.level),
        (Some("Claude Code"), "mcp", AgentAccess::Triage)
    );
    assert_eq!(first.account_id.as_deref(), Some(ada.id.as_str()));
    assert_eq!(first.reason.as_deref(), Some("Five drafts for the newsletter"));
    assert_eq!(listed.requests[1].account_id, None);

    // At most three wait at once.
    let read_any = ask(&mut agent, AgentAccess::Read, None).await;
    let too_many = refusal(
        agent
            .call::<_, Value>(methods::ACCESS_ASK, asking(AgentAccess::Send, None))
            .await,
    );
    assert_eq!(too_many.code, codes::RATE_LIMITED);

    // Granted: the account opens at that level, and the agent sees it.
    let granted = grant(&mut desktop, ada_request, &[&ada.id], AgentAccess::Triage)
        .await
        .unwrap();
    assert_eq!(granted.status, AccessRequestStatus::Granted);
    assert_eq!(granted.granted, [ada.id.as_str()]);
    let seen = accounts(&mut agent).await;
    assert_eq!(
        seen.iter().map(|a| (a.id.as_str(), a.agent_access)).collect::<Vec<_>>(),
        [(ada.id.as_str(), AgentAccess::Triage)]
    );
    // Asked once it is open: nothing to ask.
    let open = ask(&mut agent, AgentAccess::Read, Some("ada@example.test")).await;
    assert_eq!((open.status, open.request_id), (AccessRequestStatus::Granted, None));

    // Opening never lowers: Bo, already at Send, stays there when granted Read.
    let _: Value = desktop
        .call(
            methods::ACCOUNT_SET_AGENT_ACCESS,
            AgentAccessParams {
                account_id: bo.id.clone(),
                access: AgentAccess::Send,
            },
        )
        .await
        .unwrap();
    let read_id = read_any.request_id.unwrap();
    grant(&mut desktop, read_id, &[&bo.id], AgentAccess::Read)
        .await
        .unwrap();
    let levels = accounts(&mut desktop).await;
    assert_eq!(
        levels.iter().find(|a| a.id == bo.id).unwrap().agent_access,
        AgentAccess::Send
    );

    // Declined: the same request is not put to the person again.
    let declined: AccessRequestView = desktop
        .call(methods::ACCESS_DECLINE, AccessRequestRef { id: nobody_request })
        .await
        .unwrap();
    assert_eq!(declined.status, AccessRequestStatus::Declined);
    let after = ask(&mut agent, AgentAccess::Triage, Some("nobody@example.test")).await;
    assert_eq!(
        (after.status, after.request_id),
        (AccessRequestStatus::Declined, Some(nobody_request))
    );
    assert!(after.retry_after.is_some());

    // Answered once only; what does not exist, or is not an account, is said so.
    let twice = refusal(grant(&mut desktop, ada_request, &[&ada.id], AgentAccess::Triage).await);
    assert_eq!(twice.code, codes::CONFLICT);
    let unknown = refusal(grant(&mut desktop, 9_999, &[&ada.id], AgentAccess::Triage).await);
    assert_eq!(unknown.code, codes::NOT_FOUND);
    let send_any = ask(&mut agent, AgentAccess::Send, None).await.request_id.unwrap();
    let none = refusal(grant(&mut desktop, send_any, &[], AgentAccess::Send).await);
    assert_eq!(none.code, codes::INVALID_PARAMS);
    let no_account = refusal(grant(&mut desktop, send_any, &["nope"], AgentAccess::Send).await);
    assert_eq!(no_account.code, codes::NOT_FOUND);
    let still: AccessRequestListResult = desktop.call(methods::ACCESS_REQUESTS, Value::Null).await.unwrap();
    assert_eq!(
        still.requests.iter().map(|r| r.id).collect::<Vec<_>>(),
        [send_any],
        "a refused grant leaves the request waiting"
    );
    handle.abort();
}

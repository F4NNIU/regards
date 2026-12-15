//! An agent asks for access (ADR-0012 §2). Every account is closed to agents
//! until its owner opens it; an agent that finds none open, or not the one it
//! needs, asks for a level, may name the account and say why.
//!
//! - **The person** is told (a notice), and answers in the app, under
//!   Settings › Agents: they open the accounts they choose, at the level they
//!   choose, or decline. Only the app decides.
//! - **Opening** raises an account to that level; one already above keeps its own.
//! - **The agent** is answered the same whether or not the account it named
//!   exists, so a closed account stays invisible. The same request again
//!   while one waits gets that one; after a decline, the person is not asked
//!   again for a day. At most [`MAX_WAITING`] wait at once.
//! - **After a day** an undecided request expires.

use crate::{State, compose};
use regards_core::agents::Access;
use regards_core::headers::Person;
use regards_ipc::protocol::{
    AccessAskParams, AccessAskResult, AccessGrantParams, AccessRequestListResult, AccessRequestRef,
    AccessRequestStatus, AccessRequestView, RpcError, codes,
};
use regards_store::access_requests::{self, NewRequest, Request, Status};
use regards_store::notices::{self, Kind, NewNotice};
use regards_store::{StoreError, accounts};
use rusqlite::Connection;
use serde_json::{Value, json};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// How long a request waits for the person.
const ASK_FOR_MS: i64 = DAY_MS;
/// How long after a decline the same request is not put to the person again.
const DECLINED_FOR_MS: i64 = DAY_MS;
/// The most requests for access waiting at once.
const MAX_WAITING: usize = 3;
/// The longest reason, in characters.
pub(crate) const REASON_MAX: usize = 300;
/// The longest address.
const ADDRESS_MAX: usize = 254;

/// The agent asking.
pub(crate) struct Asker<'a> {
    pub session: &'a str,
    pub client: &'a str,
    pub app: Option<&'a str>,
}

/// What came of an agent's request.
enum Asked {
    /// Put to the person now, or already waiting.
    Waiting(i64, i64),
    /// The person declined the same within the last day: not asked again.
    Declined(i64, i64),
    /// The account named is open at that level already.
    Open,
    /// Too many wait already.
    TooMany(usize),
}

/// An agent asks for access: the answer is the same whether or not the
/// account it named exists.
pub(crate) async fn ask(state: &State, asker: Asker<'_>, params: AccessAskParams) -> Result<Value, RpcError> {
    let level = params.level;
    if level == Access::Off {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            "ask for read, triage or send access",
        ));
    }
    let address = address(params.account)?;
    let reason = reason(params.reason)?;
    let now = compose::now_ms();
    let new = NewRequest {
        created_at: now,
        expires_at: now + ASK_FOR_MS,
        session: asker.session.to_owned(),
        client: asker.client.to_owned(),
        app: asker.app.map(str::to_owned),
        level,
        address: address.clone(),
        reason,
    };
    let notice = NewNotice {
        account_id: None,
        kind: Kind::AgentWantsAccess,
        message_id: None,
        outbox_id: None,
        people: asker
            .app
            .map(|app| Person {
                name: Some(app.to_owned()),
                address: None,
            })
            .into_iter()
            .collect(),
        subject: address.clone().unwrap_or_default(),
    };
    let asked = state
        .store
        .write(move |tx| {
            if let Some(address) = &address
                && named(tx, address)?.is_some_and(|(_, access)| access >= level)
            {
                return Ok(Asked::Open);
            }
            let since = now - ASK_FOR_MS - DECLINED_FOR_MS;
            if let Some(before) = access_requests::latest_like(tx, level, address.as_deref(), since, now)? {
                match (before.status, before.decided_at) {
                    (Status::Pending, _) => return Ok(Asked::Waiting(before.id, before.request.expires_at)),
                    (Status::Declined, Some(at)) if at + DECLINED_FOR_MS > now => {
                        return Ok(Asked::Declined(before.id, at + DECLINED_FOR_MS));
                    }
                    _ => {}
                }
            }
            let waiting = access_requests::pending(tx, now)?.len();
            if waiting >= MAX_WAITING {
                return Ok(Asked::TooMany(waiting));
            }
            let id = access_requests::add(tx, &new)?;
            notices::add(tx, &notice, now)?;
            Ok(Asked::Waiting(id, new.expires_at))
        })
        .await
        .map_err(crate::session::internal)?
        .value;
    let result = match asked {
        Asked::Waiting(id, expires_at) => AccessAskResult {
            request_id: Some(id),
            status: AccessRequestStatus::Pending,
            expires_at: Some(expires_at),
            retry_after: None,
            message: "Asked. The person answers in the Regards app, under Settings › Agents. Once they open an \
                      account, `accounts` lists it; until then, or if they decline, it lists nothing new. Don't \
                      ask again meanwhile: tell the person you asked."
                .to_owned(),
        },
        Asked::Declined(id, retry_after) => AccessAskResult {
            request_id: Some(id),
            status: AccessRequestStatus::Declined,
            expires_at: None,
            retry_after: Some(retry_after),
            message: "The person declined this request. Don't ask again for now: tell them what you needed it for."
                .to_owned(),
        },
        Asked::Open => AccessAskResult {
            request_id: None,
            status: AccessRequestStatus::Granted,
            expires_at: None,
            retry_after: None,
            message: "That account is open to agents at this level already: `accounts` lists it.".to_owned(),
        },
        Asked::TooMany(waiting) => {
            return Err(RpcError::new(
                codes::RATE_LIMITED,
                format!("{waiting} requests for access already wait for the person; ask again once they have answered"),
            ));
        }
    };
    Ok(json!(result))
}

/// The requests still waiting, oldest first. Only the app gets here.
pub(crate) async fn list(state: &State) -> Result<Value, RpcError> {
    let now = compose::now_ms();
    let requests = state
        .store
        .read(move |conn| {
            access_requests::pending(conn, now)?
                .into_iter()
                .map(|request| view(conn, request))
                .collect::<Result<Vec<_>, _>>()
        })
        .await
        .map_err(crate::session::internal)?;
    Ok(json!(AccessRequestListResult { requests }))
}

/// The person opens accounts as asked: each at least at `level`. Only the
/// app gets here.
pub(crate) async fn grant(state: &State, params: AccessGrantParams) -> Result<Value, RpcError> {
    let AccessGrantParams { id, account_ids, level } = params;
    if level == Access::Off {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            "open accounts at read, triage or send",
        ));
    }
    let mut ids = account_ids;
    ids.sort();
    ids.dedup();
    if ids.is_empty() {
        return Err(RpcError::new(codes::INVALID_PARAMS, "choose at least one account"));
    }
    let now = compose::now_ms();
    let count = ids.len();
    let granted = state
        .store
        .write(move |tx| {
            let mut levels = Vec::new();
            for account in &ids {
                match accounts::agent_access_of(tx, account)? {
                    Some((_, current)) => levels.push((account.clone(), current.max(level))),
                    None => return Ok(Err(RpcError::new(codes::NOT_FOUND, "no such account"))),
                }
            }
            let Some(request) = access_requests::decide(tx, id, Some(&ids), now)? else {
                return Ok(Err(not_waiting(tx, id, now)?));
            };
            for (account, access) in &levels {
                accounts::set_agent_access(tx, account, *access)?;
            }
            Ok(Ok(view(tx, request)?))
        })
        .await
        .map_err(crate::session::internal)?
        .value?;
    tracing::info!(
        accounts = count,
        level = level.as_str(),
        "agent access opened on an agent's request"
    );
    Ok(json!(granted))
}

/// The person declines. Only the app gets here.
pub(crate) async fn decline(state: &State, params: AccessRequestRef) -> Result<Value, RpcError> {
    let (id, now) = (params.id, compose::now_ms());
    let declined = state
        .store
        .write(move |tx| match access_requests::decide(tx, id, None, now)? {
            Some(request) => Ok(Ok(view(tx, request)?)),
            None => Ok(Err(not_waiting(tx, id, now)?)),
        })
        .await
        .map_err(crate::session::internal)?
        .value?;
    Ok(json!(declined))
}

fn not_waiting(conn: &Connection, id: i64, now: i64) -> Result<RpcError, StoreError> {
    Ok(match access_requests::get(conn, id, now)? {
        Some(_) => RpcError::new(
            codes::CONFLICT,
            "this request is not waiting any more: it was answered, or expired",
        ),
        None => RpcError::new(codes::NOT_FOUND, "no such request"),
    })
}

/// The account an address names here, and its agent access.
fn named(conn: &Connection, address: &str) -> Result<Option<(String, Access)>, StoreError> {
    let Some(account) = accounts::list(conn)?
        .into_iter()
        .find(|account| account.email.eq_ignore_ascii_case(address))
    else {
        return Ok(None);
    };
    Ok(accounts::agent_access_of(conn, &account.id)?.map(|(_, access)| (account.id, access)))
}

fn view(conn: &Connection, request: Request) -> Result<AccessRequestView, StoreError> {
    let account_id = match &request.request.address {
        Some(address) => named(conn, address)?.map(|(id, _)| id),
        None => None,
    };
    let Request {
        id,
        request,
        status,
        decided_at,
        granted,
    } = request;
    Ok(AccessRequestView {
        id,
        created_at: request.created_at,
        expires_at: request.expires_at,
        client: request.client,
        app: request.app,
        level: request.level,
        address: request.address,
        account_id,
        reason: request.reason,
        status: match status {
            Status::Pending => AccessRequestStatus::Pending,
            Status::Granted => AccessRequestStatus::Granted,
            Status::Declined => AccessRequestStatus::Declined,
            Status::Expired => AccessRequestStatus::Expired,
        },
        decided_at,
        granted,
    })
}

/// The account named, trimmed; `None` when blank.
fn address(given: Option<String>) -> Result<Option<String>, RpcError> {
    let Some(address) = given.map(|text| text.trim().to_owned()).filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    let plain = address.len() <= ADDRESS_MAX
        && address.contains('@')
        && !address.chars().any(|c| c.is_whitespace() || unseen(c));
    if !plain {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            "name the account by its email address, or leave it out",
        ));
    }
    Ok(Some(address))
}

/// A character that shows as nothing, or changes how the text around it
/// shows: control characters, zero-width ones and direction overrides.
fn unseen(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

/// The reason on one line, spaces made plain; `None` when blank.
fn reason(given: Option<String>) -> Result<Option<String>, RpcError> {
    let Some(text) = given else { return Ok(None) };
    let text = text
        .split(|c: char| c.is_whitespace() || unseen(c))
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if text.is_empty() {
        return Ok(None);
    }
    if text.chars().count() > REASON_MAX {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            format!("say why in {REASON_MAX} characters at most"),
        ));
    }
    Ok(Some(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_reasons_are_kept_plain() {
        assert_eq!(address(None).unwrap(), None);
        assert_eq!(address(Some("  ".into())).unwrap(), None);
        assert_eq!(
            address(Some(" Hello@Example.test ".into())).unwrap().as_deref(),
            Some("Hello@Example.test")
        );
        for wrong in [
            "hello",
            "a b@example.test",
            "a@example.test\u{202e}x",
            "a@exam\nple.test",
        ] {
            assert!(address(Some(wrong.into())).is_err(), "{wrong:?}");
        }
        assert_eq!(
            reason(Some("  Five drafts\n\nfor\tEco\u{200b}Access \u{7}\u{202e}".into()))
                .unwrap()
                .as_deref(),
            Some("Five drafts for Eco Access")
        );
        assert_eq!(reason(Some(" \n ".into())).unwrap(), None);
        assert!(reason(Some("x".repeat(REASON_MAX + 1))).is_err());
        assert!(reason(Some("é".repeat(REASON_MAX))).is_ok());
    }
}

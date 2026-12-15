//! Declared account routes: pairs the person declared, that mail written to
//! another account's identity arrives in this account's mailbox, and is
//! answered and forwarded from that identity without asking. `ui` only: an
//! agent never switches the account (ADR-0012), and header evidence never
//! declares one on its own.

use crate::State;
use crate::compose::now_ms;
use regards_ipc::protocol::{
    AccountRef, Person, RouteAddParams, RouteListResult, RouteRef, RouteView, RpcError, codes,
};
use regards_store::routes;
use regards_store::{StoreError, accounts};
use serde_json::{Value, json};

pub(crate) async fn list(state: &State, params: AccountRef) -> Result<Value, RpcError> {
    let account_id = params.account_id;
    let found = state
        .store
        .read(move |conn| {
            if accounts::get(conn, &account_id)?.is_none() {
                return Ok(None);
            }
            Ok(Some(routes::list(conn, &account_id)?))
        })
        .await
        .map_err(crate::session::internal)?
        .ok_or_else(|| RpcError::new(codes::NOT_FOUND, "no such account"))?;
    Ok(json!(RouteListResult {
        routes: found.into_iter().map(view).collect(),
    }))
}

pub(crate) async fn add(state: &State, params: RouteAddParams) -> Result<Value, RpcError> {
    let (account_id, identity_id, now) = (params.account_id, params.identity_id, now_ms());
    let declared = state
        .store
        .write(move |tx| {
            if accounts::get(tx, &account_id)?.is_none() {
                return Err(StoreError::Conflict("no such account".into()));
            }
            routes::add(tx, &account_id, identity_id, now)
        })
        .await
        .map_err(conflict)?
        .value;
    Ok(json!({ "declared": declared }))
}

pub(crate) async fn remove(state: &State, params: RouteRef) -> Result<Value, RpcError> {
    let id = params.id;
    let removed = state
        .store
        .write(move |tx| routes::remove(tx, id))
        .await
        .map_err(conflict)?
        .value;
    if !removed {
        return Err(RpcError::new(codes::NOT_FOUND, "no such route"));
    }
    Ok(json!({ "removed": true }))
}

fn view(route: routes::Route) -> RouteView {
    RouteView {
        id: route.id,
        account_id: route.holding_account_id,
        identity_id: route.identity.id,
        from: Person {
            name: Some(route.identity.name.clone())
                .filter(|name| name != &route.identity.email && !name.trim().is_empty()),
            address: Some(route.identity.email),
        },
    }
}

fn conflict(error: StoreError) -> RpcError {
    match error {
        StoreError::Conflict(message) => RpcError::new(codes::CONFLICT, message),
        other => crate::session::internal(other),
    }
}

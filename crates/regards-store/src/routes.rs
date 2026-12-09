//! Declared account routes: pairs the person declared, that mail written to
//! an identity of the second account arrives in the first's mailbox (a
//! forwarder, say), and may be answered and forwarded from the identity it
//! was written to without asking. Header evidence never switches the
//! account on its own — whoever sent the mail writes the headers — so these
//! declared pairs are the only cross-account switch a reply or forward
//! makes by itself; a match the person has not declared is only offered.

use crate::{StoreError, identities};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

/// A declared pair: mail written to `identity`'s address arrives in the
/// mailbox of `holding_account_id`, and goes out from `identity`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub id: i64,
    pub holding_account_id: String,
    pub identity: identities::Identity,
}

/// The routes declared for an account, in the order declared.
pub fn list(conn: &Connection, holding_account_id: &str) -> Result<Vec<Route>, StoreError> {
    let rows: Vec<(i64, i64)> = conn
        .prepare_cached("SELECT id, identity_id FROM account_routes WHERE holding_account_id = ?1 ORDER BY id")?
        .query_map([holding_account_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    rows.into_iter()
        .map(|(id, identity_id)| {
            Ok(Route {
                id,
                holding_account_id: holding_account_id.to_owned(),
                identity: identities::get(conn, identity_id)?
                    .ok_or_else(|| StoreError::Conflict("a declared route's identity no longer exists".into()))?,
            })
        })
        .collect()
}

/// The route declared for `account` whose identity is at one of
/// `addresses`, the first that matches: mail written there goes out from
/// that identity without asking.
pub fn for_addresses(
    conn: &Connection,
    holding_account_id: &str,
    addresses: &[&str],
) -> Result<Option<Route>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT r.id, r.identity_id FROM account_routes r \
         JOIN identities i ON i.id = r.identity_id \
         WHERE r.holding_account_id = ?1 AND lower(i.email) = lower(?2)",
    )?;
    for address in addresses {
        let found = statement
            .query_row(params![holding_account_id, address], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            })
            .optional()?;
        if let Some((id, identity_id)) = found {
            let identity = identities::get(conn, identity_id)?
                .ok_or_else(|| StoreError::Conflict("the identity of a declared route no longer exists".into()))?;
            return Ok(Some(Route {
                id,
                holding_account_id: holding_account_id.to_owned(),
                identity,
            }));
        }
    }
    Ok(None)
}

/// Declare that mail written to `identity` arrives in `account`'s mailbox.
/// `false` when it was declared already. The identity must belong to
/// another account: within the account, the reply goes out from the address
/// written to anyway.
pub fn add(tx: &Transaction<'_>, holding_account_id: &str, identity_id: i64, now: i64) -> Result<bool, StoreError> {
    let identity = identities::get(tx, identity_id)?.ok_or_else(|| StoreError::Conflict("no such identity".into()))?;
    if identity.account_id == holding_account_id {
        return Err(StoreError::Conflict(
            "the identity belongs to the account that holds the mail".into(),
        ));
    }
    let inserted = tx.execute(
        "INSERT OR IGNORE INTO account_routes (holding_account_id, identity_id, created_at) VALUES (?1, ?2, ?3)",
        params![holding_account_id, identity_id, now],
    )?;
    Ok(inserted == 1)
}

/// Take a declaration back. `false` when `id` is not one of the account's.
pub fn remove(tx: &Transaction<'_>, id: i64, holding_account_id: &str) -> Result<bool, StoreError> {
    Ok(tx.execute(
        "DELETE FROM account_routes WHERE id = ?1 AND holding_account_id = ?2",
        params![id, holding_account_id],
    )? > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;
    use crate::accounts::{self, AuthKind, NewAccount, Security, Server};
    use regards_core::paths::DataDirs;

    /// Two accounts, as when mail written to the second's identity is
    /// forwarded into the first's mailbox.
    async fn two_accounts() -> (tempfile::TempDir, Store, String, String) {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(&DataDirs::at(temp.path())).await.unwrap();
        let mut ids = Vec::new();
        for email in ["ada@example.test", "me@qq.test"] {
            let account = accounts::new_id();
            let a = account.clone();
            let email = email.to_owned();
            store
                .write(move |tx| {
                    let server = Server {
                        host: "h".into(),
                        port: 993,
                        security: Security::Tls,
                    };
                    accounts::insert(
                        tx,
                        NewAccount {
                            id: a,
                            display_name: "Ada Lovelace".into(),
                            email,
                            auth_kind: AuthKind::Password,
                            username: "ada".into(),
                            secret_key: "k".into(),
                            imap: server.clone(),
                            smtp: server,
                            imap_capabilities: vec![],
                        },
                    )
                })
                .await
                .unwrap();
            ids.push(account);
        }
        let [holding, other] = [ids[0].clone(), ids[1].clone()];
        (temp, store, holding, other)
    }

    /// The other account's identity at `email`.
    async fn identity_at(store: &Store, account_id: &str, email: &str) -> i64 {
        store
            .read({
                let account_id = account_id.to_owned();
                let email = email.to_owned();
                move |conn| {
                    Ok(identities::list(conn, &account_id)?
                        .into_iter()
                        .find(|identity| identity.email == email)
                        .expect("the account's own identity")
                        .id)
                }
            })
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_declared_route_answers_the_address_written_to() {
        let (_temp, store, holding, other) = two_accounts().await;
        let identity = identity_at(&store, &other, "me@qq.test").await;

        let declared = store
            .write({
                let holding = holding.clone();
                move |tx| add(tx, &holding, identity, 1_000)
            })
            .await
            .unwrap()
            .value;
        assert!(declared);

        let routes = store
            .read({
                let holding = holding.clone();
                move |conn| list(conn, &holding)
            })
            .await
            .unwrap();
        assert_eq!(routes.len(), 1, "in the order declared");
        assert_eq!(routes[0].holding_account_id, holding);
        assert_eq!(routes[0].identity.email, "me@qq.test");

        // Written to that address: the route found, whoever's case.
        let found = store
            .read({
                let holding = holding.clone();
                move |conn| for_addresses(conn, &holding, &["client@example.test", "ME@QQ.test"])
            })
            .await
            .unwrap()
            .expect("the declared pair");
        assert_eq!(found.id, routes[0].id);
        assert_eq!(found.identity.email, "me@qq.test");

        // Declared again: nothing changes.
        let again = store
            .write({
                let holding = holding.clone();
                move |tx| add(tx, &holding, identity, 2_000)
            })
            .await
            .unwrap()
            .value;
        assert!(!again, "it was there already");
        let count = store
            .read({
                let holding = holding.clone();
                move |conn| Ok(list(conn, &holding)?.len())
            })
            .await
            .unwrap();
        assert_eq!(count, 1);

        // Taken back.
        let removed = store
            .write({
                let holding = holding.clone();
                move |tx| remove(tx, routes[0].id, &holding)
            })
            .await
            .unwrap()
            .value;
        assert!(removed);
        let none = store
            .read({
                let holding = holding.clone();
                move |conn| for_addresses(conn, &holding, &["me@qq.test"])
            })
            .await
            .unwrap();
        assert_eq!(none, None);
    }

    #[tokio::test]
    async fn an_identity_of_the_holding_account_is_not_declared() {
        let (_temp, store, holding, _other) = two_accounts().await;
        let identity = identity_at(&store, &holding, "ada@example.test").await;
        let refused = store
            .write({
                let holding = holding.clone();
                move |tx| add(tx, &holding, identity, 1_000)
            })
            .await
            .unwrap_err();
        assert!(
            refused
                .to_string()
                .contains("belongs to the account that holds the mail"),
            "within the account the reply goes out from the address written to anyway"
        );
    }

    #[tokio::test]
    async fn a_route_of_another_account_is_not_touched_by_a_remove() {
        let (_temp, store, holding, other) = two_accounts().await;
        let identity = identity_at(&store, &other, "me@qq.test").await;
        let route = store
            .write({
                let holding = holding.clone();
                move |tx| {
                    add(tx, &holding, identity, 1_000)?;
                    Ok(conn_last_route(tx))
                }
            })
            .await
            .unwrap()
            .value;
        let removed = store
            .write({
                let other = other.clone();
                move |tx| remove(tx, route, &other)
            })
            .await
            .unwrap()
            .value;
        assert!(!removed, "the route belongs to the holding account");
        let still = store
            .read({
                let holding = holding.clone();
                move |conn| for_addresses(conn, &holding, &["me@qq.test"])
            })
            .await
            .unwrap();
        assert!(still.is_some(), "the declaration stays");
    }

    fn conn_last_route(tx: &Transaction<'_>) -> i64 {
        tx.query_row("SELECT id FROM account_routes ORDER BY id DESC LIMIT 1", [], |row| {
            row.get(0)
        })
        .unwrap()
    }
}

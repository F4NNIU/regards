//! An agent asks for access (ADR-0012 §2): every account is closed to agents
//! until its owner opens it. The agent asks for a level, may name the account
//! it needs and say why; the person opens accounts or declines, in the app.

use crate::StoreError;
use regards_core::agents::Access;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

/// Decided or expired requests older than this are deleted when one is added.
const KEPT_MS: i64 = 7 * 24 * 3600 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Pending,
    /// The person opened one account or more.
    Granted,
    Declined,
    /// Not decided in time.
    Expired,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRequest {
    pub created_at: i64,
    pub expires_at: i64,
    pub session: String,
    pub client: String,
    /// The app the agent runs in, as it named itself.
    pub app: Option<String>,
    /// Read, Triage or Send; never Off.
    pub level: Access,
    /// The account it named, as written.
    pub address: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub id: i64,
    pub request: NewRequest,
    pub status: Status,
    pub decided_at: Option<i64>,
    /// The accounts the person opened, once granted.
    pub granted: Vec<String>,
}

const COLUMNS: &str =
    "id, created_at, expires_at, session, client, app, level, address, reason, status, decided_at, granted";

pub fn add(tx: &Transaction<'_>, request: &NewRequest) -> Result<i64, StoreError> {
    tx.execute(
        "DELETE FROM access_requests WHERE (status <> 'pending' OR expires_at < ?1) AND created_at < ?1",
        [request.created_at - KEPT_MS],
    )?;
    tx.prepare_cached(
        "INSERT INTO access_requests (created_at, expires_at, session, client, app, level, address, reason) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?
    .execute(params![
        request.created_at,
        request.expires_at,
        request.session,
        request.client,
        request.app,
        request.level.as_str(),
        request.address,
        request.reason,
    ])?;
    Ok(tx.last_insert_rowid())
}

/// A request as it stands at `now`: pending past its time is expired.
pub fn get(conn: &Connection, id: i64, now: i64) -> Result<Option<Request>, StoreError> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM access_requests WHERE id = ?1"),
        [id],
        |row| from_row(row, now),
    )
    .optional()?
    .transpose()
}

/// The requests still waiting at `now`, oldest first.
pub fn pending(conn: &Connection, now: i64) -> Result<Vec<Request>, StoreError> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM access_requests WHERE status = 'pending' AND expires_at >= ?1 ORDER BY id"
    ))?;
    let rows = statement.query_map([now], |row| from_row(row, now))?;
    rows.map(|row| row?).collect()
}

/// The latest request for `level` and `address` (compared without case;
/// `None`: one that named no account) made since `since`.
pub fn latest_like(
    conn: &Connection,
    level: Access,
    address: Option<&str>,
    since: i64,
    now: i64,
) -> Result<Option<Request>, StoreError> {
    conn.query_row(
        &format!(
            "SELECT {COLUMNS} FROM access_requests WHERE level = ?1 AND created_at >= ?2 \
             AND ((?3 IS NULL AND address IS NULL) OR lower(address) = lower(?3)) ORDER BY id DESC LIMIT 1"
        ),
        params![level.as_str(), since, address],
        |row| from_row(row, now),
    )
    .optional()?
    .transpose()
}

/// Decide a request still waiting at `now`: granted, with the accounts
/// opened, or declined (`None`). `None` back if it is not waiting any more.
pub fn decide(
    tx: &Transaction<'_>,
    id: i64,
    granted: Option<&[String]>,
    now: i64,
) -> Result<Option<Request>, StoreError> {
    let (status, accounts) = match granted {
        Some(accounts) => (
            "granted",
            Some(serde_json::to_string(accounts).expect("plain data always serializes")),
        ),
        None => ("declined", None),
    };
    let changed = tx.execute(
        "UPDATE access_requests SET status = ?2, decided_at = ?3, granted = ?4 \
         WHERE id = ?1 AND status = 'pending' AND expires_at >= ?3",
        params![id, status, now, accounts],
    )?;
    if changed == 0 {
        return Ok(None);
    }
    get(tx, id, now)
}

fn from_row(row: &Row<'_>, now: i64) -> rusqlite::Result<Result<Request, StoreError>> {
    let expires_at: i64 = row.get(2)?;
    let (level, status, granted): (String, String, Option<String>) = (row.get(6)?, row.get(9)?, row.get(11)?);
    let request = NewRequest {
        created_at: row.get(1)?,
        expires_at,
        session: row.get(3)?,
        client: row.get(4)?,
        app: row.get(5)?,
        level: Access::parse(&level).unwrap_or(Access::Read),
        address: row.get(7)?,
        reason: row.get(8)?,
    };
    let (id, decided_at) = (row.get(0)?, row.get(10)?);
    Ok((|| {
        let status = match status.as_str() {
            "granted" => Status::Granted,
            "declined" => Status::Declined,
            _ if expires_at < now => Status::Expired,
            _ => Status::Pending,
        };
        let granted = match granted {
            Some(text) => {
                serde_json::from_str(&text).map_err(|error| StoreError::Corrupt(format!("access request: {error}")))?
            }
            None => Vec::new(),
        };
        Ok(Request {
            id,
            request,
            status,
            decided_at,
            granted,
        })
    })())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;
    use regards_core::paths::DataDirs;

    fn asked(at: i64, level: Access, address: Option<&str>) -> NewRequest {
        NewRequest {
            created_at: at,
            expires_at: at + 100,
            session: "s1".into(),
            client: "mcp".into(),
            app: Some("Claude Code".into()),
            level,
            address: address.map(str::to_owned),
            reason: Some("Five drafts".into()),
        }
    }

    #[tokio::test]
    async fn waits_until_decided_once_or_until_its_time_is_up() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(&DataDirs::at(temp.path())).await.unwrap();
        let (first, second, third) = store
            .write(|tx| {
                Ok((
                    add(tx, &asked(1_000, Access::Triage, Some("Hello@Example.test")))?,
                    add(tx, &asked(1_010, Access::Read, None))?,
                    add(tx, &asked(1_020, Access::Send, None))?,
                ))
            })
            .await
            .unwrap()
            .value;

        let waiting = store.read(|c| pending(c, 1_050)).await.unwrap();
        assert_eq!(waiting.iter().map(|r| r.id).collect::<Vec<_>>(), [first, second, third]);
        assert_eq!(waiting[0].request.app.as_deref(), Some("Claude Code"));
        assert_eq!(waiting[0].request.level, Access::Triage);

        // Found again by level and address, the address without case.
        let like = store
            .read(|c| latest_like(c, Access::Triage, Some("hello@example.TEST"), 0, 1_050))
            .await
            .unwrap();
        assert_eq!(like.map(|r| r.id), Some(first));
        let none = store
            .read(|c| latest_like(c, Access::Triage, None, 0, 1_050))
            .await
            .unwrap();
        assert_eq!(none, None, "one that named an account is not one that named none");
        let unnamed = store
            .read(|c| latest_like(c, Access::Read, None, 0, 1_050))
            .await
            .unwrap();
        assert_eq!(unnamed.map(|r| r.id), Some(second));

        // Granted once, with the accounts opened; not twice.
        let opened = vec!["a1".to_owned(), "a2".to_owned()];
        let decided = store
            .write(move |tx| decide(tx, first, Some(&opened), 1_060))
            .await
            .unwrap()
            .value
            .unwrap();
        assert_eq!((decided.status, decided.decided_at), (Status::Granted, Some(1_060)));
        assert_eq!(decided.granted, ["a1", "a2"]);
        let again = store
            .write(move |tx| decide(tx, first, None, 1_061))
            .await
            .unwrap()
            .value;
        assert_eq!(again, None);

        // Declined.
        let declined = store
            .write(move |tx| decide(tx, second, None, 1_062))
            .await
            .unwrap()
            .value;
        assert_eq!(
            declined.map(|r| (r.status, r.granted)),
            Some((Status::Declined, vec![]))
        );

        // Past its time: expired, and no longer decidable.
        let late = store.read(move |c| get(c, third, 1_200)).await.unwrap().unwrap();
        assert_eq!(late.status, Status::Expired);
        assert!(store.read(|c| pending(c, 1_200)).await.unwrap().is_empty());
        let too_late = store
            .write(move |tx| decide(tx, third, None, 1_200))
            .await
            .unwrap()
            .value;
        assert_eq!(too_late, None);

        // A week on, adding one clears the decided and expired ones.
        let week = KEPT_MS + 2_000;
        let fourth = store
            .write(move |tx| add(tx, &asked(week, Access::Read, None)))
            .await
            .unwrap()
            .value;
        for gone in [first, second, third] {
            assert_eq!(store.read(move |c| get(c, gone, week)).await.unwrap(), None);
        }
        assert!(store.read(move |c| get(c, fourth, week)).await.unwrap().is_some());
    }
}

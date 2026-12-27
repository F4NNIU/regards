//! The connections messages are read over when opened.
//!
//! Opening a message fetches it from the server. Signing in for each one takes
//! longer than the fetch itself, so the connection is kept a little while for
//! the next message of the same account.

use crate::sync::SyncError;
use regards_imap::{ImapError, ImapServer, Selected, Session};
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// How long an unused connection stays open.
const KEEP: Duration = Duration::from_secs(60);
/// A kept connection that does not answer in this time is taken for lost (the
/// computer slept, the network changed): a new one is quicker than waiting.
const ANSWER: Duration = Duration::from_secs(4);

/// Whose connection it is: an account whose server or user name was changed
/// does not go on with the old one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Login {
    pub(crate) account_id: String,
    pub(crate) server: ImapServer,
    pub(crate) username: String,
}

/// Where a message is on the server.
pub(crate) struct Place<'a> {
    pub(crate) folder: &'a [u8],
    pub(crate) uid_validity: Option<i64>,
    pub(crate) uid: u32,
}

struct Kept {
    login: Login,
    session: Session,
    number: u64,
}

#[derive(Default)]
struct Shelf {
    /// By account.
    kept: HashMap<String, Kept>,
    last: u64,
}

pub(crate) struct Readers {
    shelf: Arc<Mutex<Shelf>>,
    keep: Duration,
}

impl Default for Readers {
    fn default() -> Self {
        Self {
            shelf: Arc::default(),
            keep: KEEP,
        }
    }
}

impl Readers {
    /// The source of the message at `place`, over the kept connection when
    /// there is one that works, else over a new one from `sign_in`. `None`
    /// when the server no longer has it there.
    pub(crate) async fn source(
        &self,
        login: &Login,
        sign_in: impl Future<Output = Result<Session, SyncError>>,
        place: &Place<'_>,
    ) -> Result<Option<Vec<u8>>, SyncError> {
        if let Some(mut session) = self.take(login) {
            // SELECT comes first, and answers for the connection too.
            match tokio::time::timeout(ANSWER, session.select(place.folder)).await {
                Ok(Ok(selected)) => match fetch(&mut session, &selected, place).await {
                    Ok(source) => {
                        self.put(login.clone(), session);
                        return Ok(source);
                    }
                    Err(error) => tracing::debug!(%error, "a kept connection failed; signing in again"),
                },
                Ok(Err(error)) => tracing::debug!(%error, "a kept connection was closed; signing in again"),
                Err(_) => tracing::debug!("a kept connection no longer answers; signing in again"),
            }
        }
        let mut session = sign_in.await?;
        match source_from(&mut session, place).await {
            Ok(source) => {
                self.put(login.clone(), session);
                Ok(source)
            }
            Err(error) => {
                session.logout().await;
                Err(error.into())
            }
        }
    }

    fn take(&self, login: &Login) -> Option<Session> {
        let kept = lock(&self.shelf).kept.remove(&login.account_id)?;
        (kept.login == *login).then_some(kept.session)
    }

    /// Keep `session` for the next message, and sign out when none comes.
    fn put(&self, login: Login, session: Session) {
        let account_id = login.account_id.clone();
        let (number, before) = {
            let mut shelf = lock(&self.shelf);
            shelf.last += 1;
            let number = shelf.last;
            let kept = Kept { login, session, number };
            (number, shelf.kept.insert(account_id.clone(), kept))
        };
        let (shelf, keep) = (Arc::clone(&self.shelf), self.keep);
        tokio::spawn(async move {
            // Two messages opened at once: one connection is enough.
            if let Some(before) = before {
                before.session.logout().await;
            }
            tokio::time::sleep(keep).await;
            let unused = {
                let mut shelf = lock(&shelf);
                let same = shelf.kept.get(&account_id).is_some_and(|kept| kept.number == number);
                same.then(|| shelf.kept.remove(&account_id)).flatten()
            };
            if let Some(unused) = unused {
                unused.session.logout().await;
            }
        });
    }
}

fn lock(shelf: &Mutex<Shelf>) -> std::sync::MutexGuard<'_, Shelf> {
    shelf.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The source of the message at `place`, if the server still has it there.
pub(crate) async fn source_from(session: &mut Session, place: &Place<'_>) -> Result<Option<Vec<u8>>, ImapError> {
    let selected = session.select(place.folder).await?;
    fetch(session, &selected, place).await
}

async fn fetch(session: &mut Session, selected: &Selected, place: &Place<'_>) -> Result<Option<Vec<u8>>, ImapError> {
    // A different UIDVALIDITY means the UID may now name another message.
    if place.uid_validity != Some(i64::from(selected.uid_validity)) {
        return Ok(None);
    }
    session.fetch_source(place.uid).await
}

#[cfg(test)]
#[path = "../../regards-imap/tests/support/fake_imap.rs"]
mod fake_imap;

#[cfg(test)]
mod tests {
    use super::*;
    use fake_imap::{Logins, Script, right_password};
    use regards_core::secret::Secret;
    use regards_imap::TlsOptions;
    use std::sync::atomic::{AtomicU32, Ordering};

    const PLACE: Place<'static> = Place {
        folder: b"INBOX",
        uid_validity: Some(1),
        uid: 7,
    };

    struct Server {
        login: Login,
        tls: TlsOptions,
        logins: Logins,
        signed_in: AtomicU32,
    }

    impl Server {
        async fn new(script: Script) -> Self {
            let pki = fake_imap::pki(&["localhost"]);
            let (port, logins) = fake_imap::serve(&pki, script).await;
            Self {
                login: Login {
                    account_id: "a1".into(),
                    server: ImapServer {
                        host: "localhost".into(),
                        port,
                    },
                    username: "ada".into(),
                },
                tls: TlsOptions::platform()
                    .with_extra_roots_pem(pki.ca_pem.as_bytes())
                    .unwrap(),
                logins,
                signed_in: AtomicU32::new(0),
            }
        }

        async fn sign_in(&self) -> Result<Session, SyncError> {
            self.signed_in.fetch_add(1, Ordering::SeqCst);
            Ok(Session::login(
                &self.login.server,
                &self.login.username,
                &Secret::new(right_password()),
                &self.tls,
            )
            .await?)
        }

        fn signed_in(&self) -> u32 {
            self.signed_in.load(Ordering::SeqCst)
        }
    }

    #[tokio::test]
    async fn the_next_message_goes_over_the_same_connection() {
        let server = Server::new(Script::new(right_password())).await;
        let readers = Readers::default();
        for _ in 0..3 {
            readers.source(&server.login, server.sign_in(), &PLACE).await.unwrap();
        }
        assert_eq!(server.signed_in(), 1);

        // The account signs in as someone else now.
        let other = Login {
            username: "grace".into(),
            ..server.login.clone()
        };
        readers.source(&other, server.sign_in(), &PLACE).await.unwrap();
        assert_eq!(server.signed_in(), 2);
    }

    #[tokio::test]
    async fn a_kept_connection_the_server_closed_is_replaced() {
        let closing = Server::new(Script {
            hostile: Some(("SELECT", b"")),
            ..Script::new(right_password())
        })
        .await;
        let server = Server::new(Script::new(right_password())).await;
        let readers = Readers::default();
        readers.put(server.login.clone(), closing.sign_in().await.unwrap());
        readers.source(&server.login, server.sign_in(), &PLACE).await.unwrap();
        assert_eq!(server.signed_in(), 1);
    }

    #[tokio::test]
    async fn an_unused_connection_is_closed() {
        let mut server = Server::new(Script::new(right_password())).await;
        let readers = Readers {
            keep: Duration::from_millis(50),
            ..Readers::default()
        };
        readers.source(&server.login, server.sign_in(), &PLACE).await.unwrap();
        let closed = tokio::time::timeout(Duration::from_secs(10), server.logins.next()).await;
        assert_eq!(closed.expect("still open").as_deref(), Some(right_password()));
        assert!(lock(&readers.shelf).kept.is_empty());
    }
}

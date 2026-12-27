//! Contacts from the person's CardDAV server (ADR-0022), read-only:
//! connecting an account's server (`contacts.discover`, `contacts.connect`),
//! syncing its address books in the background, and reading them
//! (`contacts.lookup`, `contacts.search`, `contacts.photos`).
//!
//! A pass runs [`FIRST_PASS`] after the daemon starts, then every
//! [`PASS_EVERY`], and at once when woken (a server connected, "Sync now").
//! Each book tells its changes with `sync-collection` (RFC 6578) when it
//! can; otherwise by its ctag, then every card's ETag.

use crate::State;
use crate::accounts::{store_error, vault, vault_error};
use regards_core::autoconfig;
use regards_core::dav::{self, Props};
use regards_core::secret::Secret;
use regards_core::vcard::{self, Photo};
use regards_ipc::protocol::{
    AccountRef, ContactPhoto, ContactView, ContactsBook, ContactsBookRef, ContactsBooksParams, ContactsConnectParams,
    ContactsDiscoverResult, ContactsFailure, ContactsImportParams, ContactsImportResult, ContactsImported,
    ContactsLoginParams, ContactsLookupParams, ContactsPhotosParams, ContactsPhotosResult, ContactsResult,
    ContactsSearchParams, ContactsSource, ContactsStatusResult, ContactsSyncParams, FoundBook, LabelledValue, RpcError,
    codes,
};
use regards_net::NetError;
use regards_net::webdav::{self, DavClient, Login};
use regards_store::StoreError;
use regards_store::accounts::{self, Account, AuthKind};
use regards_store::contacts::{self as store, Book, Labelled};
use regards_vault::{SecretKey, SecretKind};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;

/// The first pass after the daemon starts: not in its busy first seconds.
const FIRST_PASS: Duration = Duration::from_secs(30);
/// Then this often.
const PASS_EVERY: Duration = Duration::from_secs(30 * 60);
/// Cards asked for at once: answers with photos are large.
const BATCH: usize = 50;
/// The most of a multiget's answer read.
const MULTIGET_LIMIT: usize = 32 * 1024 * 1024;
/// The most of a listing's answer read (every card's ETag).
const LIST_LIMIT: usize = 16 * 1024 * 1024;
/// The most of a small answer read (where the books are).
const SMALL_LIMIT: usize = 1024 * 1024;
/// A card larger than this is not kept.
const MAX_CARD: usize = 1024 * 1024;
/// Answers cut short (507) asked again, at most.
const MAX_ROUNDS: usize = 100;
/// One place tried while looking for the server.
const PROBE_WAIT: Duration = Duration::from_secs(20);
/// One DNS question.
const DNS_WAIT: Duration = Duration::from_secs(4);
/// At most this many addresses' photos at once.
const MAX_PHOTOS: usize = 100;
/// The largest `.vcf` file imported: a phone's export of thousands of
/// contacts, photos and all, is well under it.
const MAX_IMPORT: u64 = 64 * 1024 * 1024;
/// The longest file name kept as a book's name.
const MAX_FILE_NAME: usize = 200;
const DEFAULT_LIMIT: u32 = 20;
const MAX_LIMIT: u32 = 200;

/// The background sync's state.
#[derive(Default)]
pub(crate) struct Contacts {
    wake: Notify,
    /// The accounts whose server is being synced now.
    syncing: Mutex<HashSet<String>>,
}

impl Contacts {
    /// Sync every server now.
    pub(crate) fn wake(&self) {
        self.wake.notify_one();
    }

    fn is_syncing(&self, account_id: &str) -> bool {
        self.syncing.lock().expect("not poisoned").contains(account_id)
    }
}

/// Why a server could not be used.
#[derive(Debug)]
enum Failure {
    /// The server refused the user name or password (401).
    Login,
    /// The account is gone.
    NoAccount,
    /// No server found for the account.
    NotFound,
    /// A server, but no address book there.
    NoBooks,
    /// The provider has no CardDAV Regards can use.
    NotOffered(&'static str),
    /// Not a CardDAV answer.
    NotCardDav,
    /// The server answered with an error.
    Answer(u16),
    /// It listed cards, then sent none of them.
    Incomplete,
    /// The sync token was refused (internal: start again without one).
    TokenRefused,
    Net(NetError),
    /// The password is not in the credential store.
    NoPassword,
    Vault(String),
    Store(StoreError),
}

impl From<NetError> for Failure {
    fn from(error: NetError) -> Self {
        Self::Net(error)
    }
}

impl From<StoreError> for Failure {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl Failure {
    /// In words for the person; the app translates them.
    fn message(&self) -> String {
        match self {
            Self::NoAccount => "no such account".into(),
            Self::Login => "the contacts server refused the user name or password".into(),
            Self::NotFound => "no contacts server was found for this account: enter its address".into(),
            Self::NoBooks => "the contacts server has no address books".into(),
            Self::NotOffered(provider) => format!("{provider} offers no contacts server that Regards can use"),
            Self::NotCardDav => "that address is not a contacts (CardDAV) server".into(),
            Self::Answer(status) => format!("the contacts server answered with an error ({status})"),
            Self::Incomplete | Self::TokenRefused => "the contacts server did not send the cards it listed".into(),
            Self::Net(error) => error.to_string(),
            Self::NoPassword => "the password for the contacts server is missing: enter it again".into(),
            Self::Vault(message) => message.clone(),
            Self::Store(error) => error.to_string(),
        }
    }

    fn reason(&self) -> ContactsFailure {
        match self {
            Self::Login | Self::NoPassword => ContactsFailure::AuthFailed,
            Self::NoAccount | Self::NotFound => ContactsFailure::NotFound,
            Self::NoBooks => ContactsFailure::NoBooks,
            Self::NotOffered(_) => ContactsFailure::NotOffered,
            Self::NotCardDav => ContactsFailure::NotCardDav,
            Self::Answer(_) | Self::Incomplete | Self::TokenRefused => ContactsFailure::Server,
            Self::Net(NetError::Tls(_)) => ContactsFailure::Tls,
            Self::Net(NetError::Timeout(_)) => ContactsFailure::Timeout,
            Self::Net(NetError::Connect(_)) => ContactsFailure::Connect,
            Self::Vault(_) | Self::Store(_) => ContactsFailure::Server,
        }
    }

    fn rpc(self) -> RpcError {
        match self {
            Self::Store(error) => store_error(error),
            Self::Vault(message) => RpcError::new(codes::CREDENTIAL_STORE, message),
            Self::NoAccount => RpcError::new(codes::NOT_FOUND, "no such account"),
            other => {
                let mut error = RpcError::new(codes::CONTACTS_FAILED, other.message());
                error.data = Some(json!({ "reason": other.reason() }));
                error
            }
        }
    }

    /// How a failed probe ranks, to tell the person the most useful one.
    fn weight(&self) -> u8 {
        match self {
            Self::Login => 4,
            Self::NoBooks => 3,
            Self::NoAccount | Self::NotFound => 0,
            Self::Net(_) => 1,
            _ => 2,
        }
    }
}

// ---------------------------------------------------------------------------
// Background sync.

pub(crate) async fn run(state: Arc<State>) {
    tokio::select! {
        () = tokio::time::sleep(FIRST_PASS) => {}
        () = state.contacts.wake.notified() => {}
    }
    loop {
        pass(&state).await;
        tokio::select! {
            () = tokio::time::sleep(PASS_EVERY) => {}
            () = state.contacts.wake.notified() => {}
        }
    }
}

/// Every server whose login was not refused, one after the other.
async fn pass(state: &Arc<State>) {
    let sources = match state.store.read(store::sources).await {
        Ok(sources) => sources,
        Err(error) => {
            tracing::warn!(%error, "contacts: could not read the servers");
            return;
        }
    };
    for source in sources.into_iter().filter(|source| !source.needs_password) {
        sync_one(state, source).await;
    }
}

async fn sync_one(state: &Arc<State>, source: store::Source) {
    let id = source.account_id.clone();
    state.contacts.syncing.lock().expect("not poisoned").insert(id.clone());
    state.feed.bump();
    let outcome = sync_source(state, &source).await;
    state.contacts.syncing.lock().expect("not poisoned").remove(&id);
    let (error, needs_password) = match &outcome {
        Ok(()) => (None, false),
        Err(failure) => {
            tracing::info!(account = %id, error = %failure.message(), "contacts: sync failed");
            (Some(failure.message()), matches!(failure, Failure::Login))
        }
    };
    let now = crate::compose::now_ms();
    let written = state
        .store
        .write(move |tx| store::note_pass(tx, &id, now, error.as_deref(), needs_password))
        .await;
    if let Err(error) = written {
        tracing::warn!(%error, "contacts: could not note the pass");
    }
    state.feed.bump();
}

/// A book as its home lists it, with what it says of its changes.
#[derive(Debug, Clone)]
struct Listed {
    url: String,
    props: Props,
}

async fn sync_source(state: &State, source: &store::Source) -> Result<(), Failure> {
    let account = account_of(state, &source.account_id).await?;
    let password = stored_password(state, &account, source.own_password).await?;
    let client = client_for(state, &source.url, &source.username, &password)?;
    // The books, from their home; found again from the start if it moved.
    let listing = match &source.home_url {
        Some(home) => match list_books(&client, home).await {
            Ok(listing) if !listing.is_empty() => Some((home.clone(), listing)),
            Err(Failure::Login) => return Err(Failure::Login),
            _ => None,
        },
        None => None,
    };
    let (home, listing) = match listing {
        Some(found) => found,
        None => probe(&client, &source.url).await?,
    };
    if source.home_url.as_deref() != Some(home.as_str()) {
        let (id, home) = (source.account_id.clone(), home.clone());
        state.store.write(move |tx| store::set_home(tx, &id, &home)).await?;
    }
    let found: Vec<(String, Option<String>)> = listing
        .iter()
        .map(|book| (book.url.clone(), book.props.display_name.clone()))
        .collect();
    let id = source.account_id.clone();
    let books = state
        .store
        .write(move |tx| {
            store::set_books(tx, &id, &found, dav::is_generated_book)?;
            store::books(tx, &id)
        })
        .await?
        .value;
    let mut first_failure = None;
    for book in books.into_iter().filter(|book| book.enabled) {
        let Some(listed) = listing.iter().find(|listed| listed.url == book.url) else {
            continue;
        };
        if let Err(failure) = sync_book(state, &client, &book, &listed.props).await {
            if matches!(failure, Failure::Login) {
                return Err(failure);
            }
            tracing::info!(book = book.id, error = %failure.message(), "contacts: a book did not sync");
            first_failure.get_or_insert(failure);
        }
    }
    first_failure.map_or(Ok(()), Err)
}

async fn sync_book(state: &State, client: &DavClient, book: &Book, props: &Props) -> Result<(), Failure> {
    let ctag = props.ctag.clone();
    let can_sync = !book.sync_refused && (props.supports("sync-collection") || props.sync_token.is_some());
    let mut refused = book.sync_refused;
    if can_sync {
        if props.sync_token.is_some() && props.sync_token == book.sync_token {
            return Ok(());
        }
        let first = sync_changes(state, client, book, book.sync_token.clone(), ctag.as_deref()).await;
        let outcome = match first {
            Err(Failure::TokenRefused) if book.sync_token.is_some() => {
                sync_changes(state, client, book, None, ctag.as_deref()).await
            }
            other => other,
        };
        match outcome {
            Ok(()) => return Ok(()),
            Err(Failure::TokenRefused) => refused = true,
            Err(failure) => return Err(failure),
        }
    } else if !refused && ctag.is_some() && ctag == book.ctag {
        return Ok(());
    }
    list_and_fetch(state, client, book, ctag.as_deref(), refused).await
}

/// The key a card is kept under: the path of its address, on the book's site.
fn key_of(book_url: &str, href: &str) -> Option<String> {
    let url = webdav::resolve(book_url, href)?;
    let (host, own) = (webdav::host_of(&url)?, webdav::host_of(book_url)?);
    webdav::same_site(&host, &webdav::site_of(&own)).then(|| webdav::path_of(&url).to_owned())
}

fn same_resource(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

/// What changed since `token` (RFC 6578), fetched and stored; everything
/// when there is no token, and what is no longer listed then removed.
async fn sync_changes(
    state: &State,
    client: &DavClient,
    book: &Book,
    mut token: Option<String>,
    ctag: Option<&str>,
) -> Result<(), Failure> {
    let full = token.is_none();
    let own_path = webdav::path_of(&book.url).to_owned();
    let mut seen: HashSet<String> = HashSet::new();
    for _ in 0..MAX_ROUNDS {
        let answer = client
            .send(
                "REPORT",
                &book.url,
                Some("0"),
                &dav::sync_collection(token.as_deref()),
                LIST_LIMIT,
            )
            .await?;
        let status = answer.response.status;
        match status {
            207 => {}
            401 => return Err(Failure::Login),
            _ if dav::is_invalid_token_error(&answer.response.body) => return Err(Failure::TokenRefused),
            400 | 403 | 404 | 405 | 409 | 410 | 412 | 501 => return Err(Failure::TokenRefused),
            _ => return Err(Failure::Answer(status)),
        }
        let found =
            dav::parse_multistatus(&String::from_utf8_lossy(&answer.response.body)).ok_or(Failure::NotCardDav)?;
        let (mut changed, mut removed, mut more) = (Vec::new(), Vec::new(), false);
        for response in found.responses {
            let Some(key) = key_of(&answer.url, &response.href) else {
                continue;
            };
            if same_resource(&key, &own_path) {
                more |= response.status == Some(507);
                continue;
            }
            match response.status {
                Some(404 | 410) => removed.push(key),
                Some(507) => more = true,
                _ if response.props.is_collection() => {}
                _ => changed.push((key, response.props.etag)),
            }
        }
        if full {
            seen.extend(changed.iter().map(|(key, _)| key.clone()));
        }
        let missing = not_stored(state, book.id, changed).await?;
        let fetched = fetch_and_store(state, client, book, &missing).await?;
        if !missing.is_empty() && fetched == 0 {
            // Moving the token on would lose those cards for good.
            return Err(Failure::Incomplete);
        }
        let next = found.sync_token;
        let (id, kept, ctag) = (book.id, next.clone(), ctag.map(str::to_owned));
        state
            .store
            .write(move |tx| {
                store::remove(tx, id, &removed)?;
                store::set_book_state(tx, id, ctag.as_deref(), kept.as_deref(), false)
            })
            .await?;
        let done = !more || next.is_none() || next == token;
        token = next;
        if done {
            break;
        }
    }
    if full {
        remove_unseen(state, book.id, &seen).await?;
    }
    Ok(())
}

/// Every card's ETag listed, then what is new or changed fetched and what
/// is gone removed: for servers that cannot tell their changes.
async fn list_and_fetch(
    state: &State,
    client: &DavClient,
    book: &Book,
    ctag: Option<&str>,
    refused: bool,
) -> Result<(), Failure> {
    let answer = client
        .send("PROPFIND", &book.url, Some("1"), dav::PROPFIND_ETAGS, LIST_LIMIT)
        .await?;
    match answer.response.status {
        207 => {}
        401 => return Err(Failure::Login),
        status => return Err(Failure::Answer(status)),
    }
    let found = dav::parse_multistatus(&String::from_utf8_lossy(&answer.response.body)).ok_or(Failure::NotCardDav)?;
    let own_path = webdav::path_of(&book.url).to_owned();
    let listed: Vec<(String, Option<String>)> = found
        .responses
        .into_iter()
        .filter(|response| !response.props.is_collection() && !matches!(response.status, Some(404 | 410)))
        .filter_map(|response| {
            let key = key_of(&answer.url, &response.href)?;
            (!same_resource(&key, &own_path)).then_some((key, response.props.etag))
        })
        .collect();
    let seen: HashSet<String> = listed.iter().map(|(key, _)| key.clone()).collect();
    let missing = not_stored(state, book.id, listed).await?;
    let fetched = fetch_and_store(state, client, book, &missing).await?;
    if !missing.is_empty() && fetched == 0 {
        return Err(Failure::Incomplete);
    }
    remove_unseen(state, book.id, &seen).await?;
    let (id, ctag) = (book.id, ctag.map(str::to_owned));
    state
        .store
        .write(move |tx| store::set_book_state(tx, id, ctag.as_deref(), None, refused))
        .await?;
    Ok(())
}

/// Of the cards listed, those not stored with the same ETag.
async fn not_stored(
    state: &State,
    book_id: i64,
    listed: Vec<(String, Option<String>)>,
) -> Result<Vec<String>, Failure> {
    let stored = state.store.read(move |conn| store::etags(conn, book_id)).await?;
    Ok(listed
        .into_iter()
        .filter(|(key, etag)| {
            let known = stored.get(key).cloned().flatten();
            match (etag, known) {
                (Some(etag), Some(known)) => dav::bare_etag(etag) != dav::bare_etag(&known),
                _ => true,
            }
        })
        .map(|(key, _)| key)
        .collect())
}

async fn remove_unseen(state: &State, book_id: i64, seen: &HashSet<String>) -> Result<(), Failure> {
    let stored = state.store.read(move |conn| store::etags(conn, book_id)).await?;
    let gone: Vec<String> = stored.into_keys().filter(|key| !seen.contains(key)).collect();
    if !gone.is_empty() {
        state.store.write(move |tx| store::remove(tx, book_id, &gone)).await?;
    }
    Ok(())
}

/// These cards fetched, in batches, and stored. How many came.
async fn fetch_and_store(state: &State, client: &DavClient, book: &Book, hrefs: &[String]) -> Result<usize, Failure> {
    let mut fetched = 0;
    for batch in hrefs.chunks(BATCH) {
        let refs: Vec<&str> = batch.iter().map(String::as_str).collect();
        let answer = client
            .send(
                "REPORT",
                &book.url,
                Some("1"),
                &dav::addressbook_multiget(&refs),
                MULTIGET_LIMIT,
            )
            .await?;
        match answer.response.status {
            207 => {}
            401 => return Err(Failure::Login),
            status => return Err(Failure::Answer(status)),
        }
        let found =
            dav::parse_multistatus(&String::from_utf8_lossy(&answer.response.body)).ok_or(Failure::NotCardDav)?;
        let mut cards = Vec::new();
        let mut missing = Vec::new();
        for response in found.responses {
            let Some(key) = key_of(&answer.url, &response.href) else {
                continue;
            };
            if matches!(response.status, Some(404 | 410)) {
                missing.push(key);
                continue;
            }
            let Some(raw) = response.props.address_data.filter(|raw| raw.len() <= MAX_CARD) else {
                continue;
            };
            let Some(card) = vcard::parse(raw.as_bytes()).into_iter().next() else {
                continue;
            };
            let photo = match &card.photo {
                Some(Photo::Link(url)) => linked_photo(client, &book.url, url).await,
                _ => None,
            };
            cards.push((key, response.props.etag, raw, card, photo));
        }
        fetched += cards.len();
        let id = book.id;
        state
            .store
            .write(move |tx| {
                for (key, etag, raw, card, photo) in &cards {
                    let photo = photo.as_ref().map(|(kind, bytes)| (*kind, bytes.as_slice()));
                    store::put(tx, id, key, etag.as_deref(), raw, card, photo)?;
                }
                store::remove(tx, id, &missing)?;
                Ok(())
            })
            .await?;
    }
    Ok(fetched)
}

/// A photo the card links to, fetched only from the address book's own
/// site (iCloud's need its login); any other is never fetched.
async fn linked_photo(client: &DavClient, book_url: &str, url: &str) -> Option<(&'static str, Vec<u8>)> {
    let (host, own) = (webdav::host_of(url)?, webdav::host_of(book_url)?);
    if !webdav::same_site(&host, &webdav::site_of(&own)) || !url.starts_with("https://") {
        return None;
    }
    let answer = client.send("GET", url, None, "", vcard::MAX_PHOTO).await.ok()?;
    let body = answer.response.body;
    if answer.response.status != 200 || body.len() > vcard::MAX_PHOTO {
        return None;
    }
    Some((vcard::image_type(&body)?, body))
}

// ---------------------------------------------------------------------------
// Finding the server.

/// Where an account's books are: the address that worked, the home and its books.
struct Found {
    start: String,
    home: String,
    books: Vec<Listed>,
}

/// Places to look, by what the login may do there.
#[derive(Default)]
struct Candidates {
    /// Asked with the login: the address the person gave, their provider's
    /// known server, or one on the address's own domain.
    own: Vec<String>,
    /// Named by the domain's web site or DNS, but elsewhere: whoever answers
    /// in the domain's place (DNS is not signed) could name a server of
    /// theirs, and its certificate would be right. The person is asked before
    /// the password goes there (RFC 6764 §8).
    elsewhere: Vec<String>,
}

/// What looking for a server gave.
enum Looked {
    Found(Found),
    /// Nothing yet, but a server elsewhere to ask the person about.
    Ask(String),
}

/// Look in each place the server may be, in order: the address typed, or
/// the provider's known server, the domain's `/.well-known/carddav`, its SRV record.
async fn look(
    state: &State,
    account: &Account,
    typed: Option<&str>,
    username: &str,
    password: &Secret,
) -> Result<Looked, Failure> {
    let candidates = candidates(state, account, typed).await?;
    match try_each(state, candidates.own, username, password).await {
        Ok(found) => Ok(Looked::Found(found)),
        // Refused by the person's own server: that is the one, and what to say.
        Err(Failure::Login) => Err(Failure::Login),
        Err(failure) => match candidates.elsewhere.into_iter().next() {
            Some(url) => Ok(Looked::Ask(url)),
            None => Err(failure),
        },
    }
}

/// [`look`], where nobody can be asked: a server elsewhere counts as none.
async fn find(
    state: &State,
    account: &Account,
    typed: Option<&str>,
    username: &str,
    password: &Secret,
) -> Result<Found, Failure> {
    match look(state, account, typed, username, password).await? {
        Looked::Found(found) => Ok(found),
        Looked::Ask(_) => Err(Failure::NotFound),
    }
}

/// The first of `candidates` with address books, for this login.
async fn try_each(state: &State, candidates: Vec<String>, username: &str, password: &Secret) -> Result<Found, Failure> {
    let mut best: Option<Failure> = None;
    for candidate in candidates {
        let client = client_for(state, &candidate, username, password)?;
        let outcome = match tokio::time::timeout(PROBE_WAIT, probe(&client, &candidate)).await {
            Ok(outcome) => outcome,
            Err(_) => Err(Failure::Net(NetError::Timeout("contacts server"))),
        };
        match outcome {
            Ok((home, books)) if !books.is_empty() => {
                return Ok(Found {
                    start: candidate,
                    home,
                    books,
                });
            }
            Ok(_) => keep_worst(&mut best, Failure::NoBooks),
            Err(failure) => keep_worst(&mut best, failure),
        }
    }
    Err(best.unwrap_or(Failure::NotFound))
}

fn keep_worst(best: &mut Option<Failure>, failure: Failure) {
    if best.as_ref().is_none_or(|known| failure.weight() > known.weight()) {
        *best = Some(failure);
    }
}

/// An address as typed, made whole: `https://` before it, `/` after a bare host.
fn normalized(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.is_empty() || typed.chars().any(char::is_whitespace) {
        return None;
    }
    let url = if typed.contains("://") {
        typed.to_owned()
    } else {
        format!("https://{typed}")
    };
    let origin = webdav::origin(&url)?;
    Some(if url.len() == origin.len() {
        format!("{url}/")
    } else {
        url
    })
}

/// Whether `url` is a server the mail password may go to without asking: on
/// the address's own domain, or the account's mail server itself.
fn is_own(url: &str, domain: &str, imap_host: &str) -> bool {
    let Some(host) = webdav::host_of(url) else { return false };
    let host = host.trim_end_matches('.');
    let domain = domain.trim_end_matches('.').to_ascii_lowercase();
    host.eq_ignore_ascii_case(imap_host.trim_end_matches('.'))
        || (!domain.is_empty()
            && host
                .strip_suffix(&domain)
                .is_some_and(|before| before.is_empty() || before.ends_with('.')))
}

async fn candidates(state: &State, account: &Account, typed: Option<&str>) -> Result<Candidates, Failure> {
    if let Some(typed) = typed.filter(|typed| !typed.trim().is_empty()) {
        let url = normalized(typed).ok_or(Failure::NotCardDav)?;
        let mut list = vec![url.clone()];
        if webdav::path_of(&url) == "/" {
            list.push(format!(
                "{}/.well-known/carddav",
                webdav::origin(&url).unwrap_or_default()
            ));
        }
        return Ok(Candidates {
            own: list,
            ..Candidates::default()
        });
    }
    let domain = autoconfig::domain_of(&account.email).unwrap_or_default();
    if let Some(provider) = dav::no_carddav(&domain, &account.imap.host) {
        return Err(Failure::NotOffered(provider));
    }
    let mut candidates = Candidates::default();
    if let Some(known) = dav::known_server(&domain, &account.imap.host) {
        candidates.own.push(known.to_owned());
    }
    if !domain.is_empty() {
        let found = [well_known(state, &domain).await, srv(&domain).await];
        candidates.add(found.into_iter().flatten(), &domain, &account.imap.host);
    }
    Ok(candidates)
}

impl Candidates {
    /// Servers the domain named, each where it belongs.
    fn add(&mut self, found: impl Iterator<Item = String>, domain: &str, imap_host: &str) {
        for url in found {
            let list = match is_own(&url, domain, imap_host) {
                true => &mut self.own,
                false => &mut self.elsewhere,
            };
            if !list.contains(&url) {
                list.push(url);
            }
        }
    }
}

/// Where `https://<domain>/.well-known/carddav` leads, asked without the
/// password: only a server that answers as one gets it later.
async fn well_known(state: &State, domain: &str) -> Option<String> {
    let start = format!("https://{domain}/.well-known/carddav");
    let client = DavClient::new(&start, None, state.tls.clone()).ok()?;
    let answer = tokio::time::timeout(PROBE_WAIT, client.send("PROPFIND", &start, Some("0"), "", SMALL_LIMIT))
        .await
        .ok()?
        .ok()?;
    let status = answer.response.status;
    let moved = answer.url != start;
    ((moved && status != 404) || matches!(status, 207 | 401)).then_some(answer.url)
}

/// The `_carddavs._tcp` SRV record and its `path` TXT record (RFC 6764).
async fn srv(domain: &str) -> Option<String> {
    use hickory_resolver::TokioResolver;
    use hickory_resolver::proto::rr::RData;
    let resolver = TokioResolver::builder_tokio()
        .and_then(|builder| builder.build())
        .ok()?;
    let name = format!("_carddavs._tcp.{domain}.");
    let (mut records, text) = tokio::join!(
        crate::discover::srv(&resolver, &name),
        tokio::time::timeout(DNS_WAIT, resolver.txt_lookup(name.as_str())),
    );
    records.sort();
    let (_, target, port) = records.into_iter().next()?;
    let host = target.trim_end_matches('.');
    // "." means the service is not offered.
    if host.is_empty() || port == 0 {
        return None;
    }
    let path = text
        .ok()
        .and_then(Result::ok)
        .and_then(|found| {
            found.answers().iter().find_map(|record| match &record.data {
                RData::TXT(txt) => txt
                    .txt_data
                    .iter()
                    .map(|part| String::from_utf8_lossy(part).into_owned())
                    .find_map(|part| part.strip_prefix("path=").map(str::to_owned)),
                _ => None,
            })
        })
        .filter(|path| path.starts_with('/'))
        .unwrap_or_else(|| "/.well-known/carddav".to_owned());
    let port = if port == 443 { String::new() } else { format!(":{port}") };
    Some(format!("https://{host}{port}{path}"))
}

/// Where the books are, from `start`: the account's principal and its home,
/// a home given at once, or `start` itself (a server without principals, or
/// an address book typed directly).
async fn probe(client: &DavClient, start: &str) -> Result<(String, Vec<Listed>), Failure> {
    let answer = client
        .send("PROPFIND", start, Some("0"), dav::PROPFIND_START, SMALL_LIMIT)
        .await?;
    match answer.response.status {
        207 => {}
        401 => return Err(Failure::Login),
        200 => return Err(Failure::NotCardDav),
        status => return Err(Failure::Answer(status)),
    }
    let here = answer.url;
    let found = dav::parse_multistatus(&String::from_utf8_lossy(&answer.response.body)).ok_or(Failure::NotCardDav)?;
    let props = found
        .responses
        .into_iter()
        .next()
        .map(|response| response.props)
        .unwrap_or_default();
    if props.is_address_book() {
        let books = list_books(client, &here).await?;
        return Ok((here, books));
    }
    let home = match props.addressbook_home_set.first() {
        Some(home) => webdav::resolve(&here, home),
        None => match props
            .current_user_principal
            .as_deref()
            .and_then(|href| webdav::resolve(&here, href))
        {
            Some(principal) => Some(home_of(client, &principal).await?.unwrap_or(principal)),
            None => None,
        },
    }
    .unwrap_or_else(|| here.clone());
    let books = list_books(client, &home).await?;
    Ok((home, books))
}

/// The principal's `addressbook-home-set`.
async fn home_of(client: &DavClient, principal: &str) -> Result<Option<String>, Failure> {
    let answer = client
        .send("PROPFIND", principal, Some("0"), dav::PROPFIND_HOME, SMALL_LIMIT)
        .await?;
    match answer.response.status {
        207 => {}
        401 => return Err(Failure::Login),
        _ => return Ok(None),
    }
    let found = dav::parse_multistatus(&String::from_utf8_lossy(&answer.response.body));
    Ok(found
        .and_then(|found| found.responses.into_iter().next())
        .and_then(|response| response.props.addressbook_home_set.into_iter().next())
        .and_then(|home| webdav::resolve(&answer.url, &home)))
}

/// The address books in a home (or the home itself, if it is one).
async fn list_books(client: &DavClient, home: &str) -> Result<Vec<Listed>, Failure> {
    let answer = client
        .send("PROPFIND", home, Some("1"), dav::PROPFIND_BOOKS, LIST_LIMIT)
        .await?;
    match answer.response.status {
        207 => {}
        401 => return Err(Failure::Login),
        status => return Err(Failure::Answer(status)),
    }
    let found = dav::parse_multistatus(&String::from_utf8_lossy(&answer.response.body)).ok_or(Failure::NotCardDav)?;
    let site = webdav::site_of(&webdav::host_of(&answer.url).unwrap_or_default());
    let mut books: Vec<Listed> = Vec::new();
    for response in found
        .responses
        .into_iter()
        .filter(|response| response.props.is_address_book())
    {
        let Some(url) = webdav::resolve(&answer.url, &response.href) else {
            continue;
        };
        let on_site = webdav::host_of(&url).is_some_and(|host| webdav::same_site(&host, &site));
        if on_site && !books.iter().any(|book| same_resource(&book.url, &url)) {
            books.push(Listed {
                url,
                props: response.props,
            });
        }
    }
    Ok(books)
}

// ---------------------------------------------------------------------------
// Logins.

fn client_for(state: &State, url: &str, username: &str, password: &Secret) -> Result<DavClient, Failure> {
    let login = Login::new(username, password.expose());
    Ok(DavClient::new(url, Some(login), state.tls.clone())?)
}

fn contacts_key(account_id: &str) -> SecretKey {
    SecretKey::new(account_id, SecretKind::ContactsPassword)
}

/// The vault entry of an account's contacts password (to delete with it).
pub(crate) fn key_of_account(account_id: &str) -> SecretKey {
    contacts_key(account_id)
}

async fn account_of(state: &State, account_id: &str) -> Result<Account, Failure> {
    let id = account_id.to_owned();
    state
        .store
        .read(move |conn| accounts::get(conn, &id))
        .await?
        .ok_or(Failure::NoAccount)
}

async fn stored_password(state: &State, account: &Account, own: bool) -> Result<Secret, Failure> {
    let vault = vault(state).await.map_err(|error| Failure::Vault(error.message))?;
    let key = if own {
        contacts_key(&account.id)
    } else {
        SecretKey::from_stored(account.secret_key.clone())
    };
    if !own && account.auth_kind != AuthKind::Password {
        return Err(Failure::NoPassword);
    }
    vault
        .get(&key)
        .await
        .map_err(|error| Failure::Vault(error.to_string()))?
        .ok_or(Failure::NoPassword)
}

/// Whether the address typed is on the server at `known`. None typed is a
/// search, which may end anywhere.
fn same_server(typed: Option<&str>, known: &str) -> bool {
    let typed = typed.and_then(normalized);
    let typed = typed.as_deref().and_then(webdav::origin);
    typed
        .zip(webdav::origin(known))
        .is_some_and(|(typed, known)| typed.eq_ignore_ascii_case(known))
}

/// The login to use: the user name given (or the account's), and the
/// password given, the account's mail password, or the one kept.
async fn login_of(
    state: &State,
    account: &Account,
    params: &ContactsLoginParams,
) -> Result<(String, Secret, bool), RpcError> {
    let username = params
        .username
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(&account.username)
        .to_owned();
    if let Some(password) = params
        .password
        .as_ref()
        .filter(|password| !password.expose().is_empty())
    {
        return Ok((username, password.clone(), true));
    }
    let id = account.id.clone();
    let source = state
        .store
        .read(move |conn| store::source(conn, &id))
        .await
        .map_err(store_error)?
        .filter(|source| source.own_password);
    let own = source.is_some() && !params.mail_password;
    // The password kept goes only to the server it was given for.
    if own && !source.is_some_and(|source| same_server(params.url.as_deref(), &source.url)) {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            "enter the password of the contacts server",
        ));
    }
    match stored_password(state, account, own).await {
        Ok(password) => Ok((username, password, own)),
        Err(Failure::NoPassword) if !own => Err(RpcError::new(
            codes::INVALID_PARAMS,
            "enter the password of the contacts server",
        )),
        Err(failure) => Err(failure.rpc()),
    }
}

// ---------------------------------------------------------------------------
// Protocol.

async fn ensure_account(state: &State, account_id: &str) -> Result<Account, RpcError> {
    account_of(state, account_id).await.map_err(Failure::rpc)
}

/// `contacts.discover`: where an account's books are, for a login, saving nothing.
pub(crate) async fn discover(state: &State, params: ContactsLoginParams) -> Result<Value, RpcError> {
    let account = ensure_account(state, &params.account_id).await?;
    let (username, password, _) = login_of(state, &account, &params).await?;
    let found = match look(state, &account, params.url.as_deref(), &username, &password)
        .await
        .map_err(Failure::rpc)?
    {
        Looked::Found(found) => found,
        Looked::Ask(url) => {
            return Ok(json!(ContactsDiscoverResult {
                url,
                books: Vec::new(),
                confirm: true,
            }));
        }
    };
    Ok(json!(ContactsDiscoverResult {
        confirm: false,
        url: found.start,
        books: found
            .books
            .into_iter()
            .map(|book| FoundBook {
                suggested: !dav::is_generated_book(&book.url),
                name: book.props.display_name,
                url: book.url,
            })
            .collect(),
    }))
}

/// `contacts.connect`: find the books, keep the login and the books chosen, sync.
pub(crate) async fn connect(state: &State, params: ContactsConnectParams) -> Result<Value, RpcError> {
    let login = ContactsLoginParams {
        account_id: params.account_id.clone(),
        url: params.url.clone(),
        username: params.username.clone(),
        password: params.password.clone(),
        mail_password: params.mail_password,
    };
    let account = ensure_account(state, &login.account_id).await?;
    let (username, password, own) = login_of(state, &account, &login).await?;
    let found = find(state, &account, login.url.as_deref(), &username, &password)
        .await
        .map_err(Failure::rpc)?;
    let vault = vault(state).await?;
    let key = contacts_key(&account.id);
    if own {
        vault.set(&key, &password).await.map_err(vault_error)?;
    } else {
        vault.delete(&key).await.map_err(vault_error)?;
    }
    let chosen: Vec<String> = match params.books {
        Some(chosen) => chosen,
        None => found
            .books
            .iter()
            .filter(|book| !dav::is_generated_book(&book.url))
            .map(|book| book.url.clone())
            .collect(),
    };
    let books: Vec<(String, Option<String>)> = found
        .books
        .iter()
        .map(|book| (book.url.clone(), book.props.display_name.clone()))
        .collect();
    let (id, now) = (account.id.clone(), crate::compose::now_ms());
    state
        .store
        .write(move |tx| {
            store::set_source(tx, &id, &found.start, Some(&found.home), &username, own, now)?;
            store::set_books(tx, &id, &books, |url| !chosen.iter().any(|wanted| wanted == url))?;
            store::use_books(tx, &id, &chosen)
        })
        .await
        .map_err(store_error)?;
    tracing::info!(account = %account.id, "contacts: server connected");
    state.contacts.wake();
    source_view(state, &account.id).await
}

/// `contacts.set_books`: use these books of the account's server.
pub(crate) async fn set_books(state: &State, params: ContactsBooksParams) -> Result<Value, RpcError> {
    let id = params.account_id.clone();
    let known = state
        .store
        .read(move |conn| store::books(conn, &id))
        .await
        .map_err(store_error)?;
    if known.is_empty() {
        return Err(RpcError::new(codes::NOT_FOUND, "this account has no contacts server"));
    }
    if let Some(unknown) = params
        .books
        .iter()
        .find(|url| !known.iter().any(|book| &book.url == *url))
    {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            format!("no such address book: {unknown}"),
        ));
    }
    let (id, books) = (params.account_id.clone(), params.books);
    state
        .store
        .write(move |tx| store::use_books(tx, &id, &books))
        .await
        .map_err(store_error)?;
    state.contacts.wake();
    source_view(state, &params.account_id).await
}

/// `contacts.refresh_books`: ask the server for its books again, with the
/// login kept. A new book is listed and not used; one gone leaves, with its
/// contacts; the others keep their choice.
pub(crate) async fn refresh_books(state: &State, params: AccountRef) -> Result<Value, RpcError> {
    let account = ensure_account(state, &params.account_id).await?;
    let id = account.id.clone();
    let Some(source) = state
        .store
        .read(move |conn| store::source(conn, &id))
        .await
        .map_err(store_error)?
    else {
        return Err(RpcError::new(codes::NOT_FOUND, "this account has no contacts server"));
    };
    let password = stored_password(state, &account, source.own_password)
        .await
        .map_err(Failure::rpc)?;
    let found = find(state, &account, Some(&source.url), &source.username, &password)
        .await
        .map_err(Failure::rpc)?;
    let books: Vec<(String, Option<String>)> = found
        .books
        .iter()
        .map(|book| (book.url.clone(), book.props.display_name.clone()))
        .collect();
    let id = account.id.clone();
    state
        .store
        .write(move |tx| {
            store::set_home(tx, &id, &found.home)?;
            store::set_books(tx, &id, &books, |_| true)
        })
        .await
        .map_err(store_error)?;
    state.contacts.wake();
    source_view(state, &account.id).await
}

/// `contacts.disconnect`: forget an account's server, its contacts and password.
pub(crate) async fn disconnect(state: &State, params: AccountRef) -> Result<Value, RpcError> {
    let id = params.account_id.clone();
    let removed = state
        .store
        .write(move |tx| store::remove_source(tx, &id))
        .await
        .map_err(store_error)?
        .value;
    if let Ok(vault) = vault(state).await
        && let Err(error) = vault.delete(&contacts_key(&params.account_id)).await
    {
        tracing::warn!(account = %params.account_id, %error, "contacts: the password could not be deleted");
    }
    Ok(json!({ "removed": removed }))
}

/// `contacts.sync`: sync now.
pub(crate) async fn sync_now(state: &State, params: ContactsSyncParams) -> Result<Value, RpcError> {
    if let Some(id) = params.account_id {
        let known = state
            .store
            .read(move |conn| store::source(conn, &id))
            .await
            .map_err(store_error)?;
        if known.is_none() {
            return Err(RpcError::new(codes::NOT_FOUND, "this account has no contacts server"));
        }
    }
    state.contacts.wake();
    Ok(json!({}))
}

async fn source_view(state: &State, account_id: &str) -> Result<Value, RpcError> {
    let id = account_id.to_owned();
    let view = state
        .store
        .read(move |conn| {
            let Some(source) = store::source(conn, &id)? else {
                return Ok(None);
            };
            let books = store::books(conn, &id)?;
            Ok(Some((source, books)))
        })
        .await
        .map_err(store_error)?;
    let (source, books) = view.ok_or_else(|| RpcError::new(codes::NOT_FOUND, "this account has no contacts server"))?;
    Ok(json!(view_of(state, source, books)))
}

fn view_of(state: &State, source: store::Source, books: Vec<Book>) -> ContactsSource {
    ContactsSource {
        syncing: state.contacts.is_syncing(&source.account_id),
        account_id: source.account_id,
        url: source.url,
        username: source.username,
        own_password: source.own_password,
        books: books
            .into_iter()
            .map(|book| ContactsBook {
                url: book.url,
                name: book.name,
                used: book.enabled,
                count: book.count,
            })
            .collect(),
        last_sync_at: source.last_sync_at,
        last_error: source.last_error,
        needs_password: source.needs_password,
    }
}

/// `contacts.status`: every account's server, and the books imported from files.
pub(crate) async fn status(state: &State) -> Result<Value, RpcError> {
    let (found, imported) = state
        .store
        .read(|conn| {
            let found = store::sources(conn)?
                .into_iter()
                .map(|source| {
                    let books = store::books(conn, &source.account_id)?;
                    Ok((source, books))
                })
                .collect::<Result<Vec<_>, StoreError>>()?;
            Ok((found, store::imported(conn)?))
        })
        .await
        .map_err(store_error)?;
    Ok(json!(ContactsStatusResult {
        sources: found
            .into_iter()
            .map(|(source, books)| view_of(state, source, books))
            .collect(),
        imported: imported.into_iter().map(imported_view).collect(),
    }))
}

fn imported_view(book: Book) -> ContactsImported {
    ContactsImported {
        account_id: book.account_id,
        url: book.url,
        name: book.name,
        count: book.count,
        imported_at: book.imported_at.unwrap_or_default(),
    }
}

/// A file's name, as a book's: what follows its last folder, trimmed.
fn book_name(path: &std::path::Path) -> String {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().trim().to_owned())
        .unwrap_or_default();
    match name.char_indices().nth(MAX_FILE_NAME) {
        Some((end, _)) => name[..end].to_owned(),
        None if name.is_empty() => "contacts.vcf".to_owned(),
        None => name,
    }
}

/// A file's cards, each with its address in the book (its `UID`, else its
/// place in the file) and its text; and how many were left out: unreadable,
/// too large, or with neither a name nor an address.
fn cards_of_file(data: &[u8]) -> (Vec<(String, String, vcard::Card)>, u32) {
    let text = vcard::file_text(data);
    let (mut cards, mut skipped, mut taken) = (Vec::new(), 0, HashSet::new());
    for (index, raw) in vcard::split(&text).into_iter().enumerate() {
        let card = (raw.len() <= MAX_CARD)
            .then(|| vcard::parse(raw).into_iter().next())
            .flatten()
            .filter(|card| card.name.is_some() || !card.emails.is_empty());
        let Some(card) = card else {
            skipped += 1;
            continue;
        };
        let href = card
            .uid
            .as_ref()
            .map(|uid| format!("uid:{uid}"))
            .filter(|href| taken.insert(href.clone()))
            .unwrap_or_else(|| format!("card:{index}"));
        cards.push((href, String::from_utf8_lossy(raw).into_owned(), card));
    }
    (cards, skipped)
}

/// `contacts.import`: a `.vcf` file, read where the person chose it, as one
/// of the account's address books. A file of the same name imported before
/// is replaced. Photos linked to elsewhere are not fetched.
pub(crate) async fn import(state: &State, params: ContactsImportParams) -> Result<Value, RpcError> {
    ensure_account(state, &params.account_id).await?;
    let path = std::path::PathBuf::from(&params.path);
    if !path.is_absolute() {
        return Err(RpcError::new(codes::INVALID_PARAMS, "give the file's full path"));
    }
    let read = tokio::task::spawn_blocking(move || -> Result<(String, Vec<u8>), RpcError> {
        let metadata = std::fs::metadata(&path)
            .map_err(|error| RpcError::new(codes::NOT_FOUND, format!("cannot open the file: {error}")))?;
        if !metadata.is_file() {
            return Err(RpcError::new(codes::INVALID_PARAMS, "that is not a file"));
        }
        if metadata.len() > MAX_IMPORT {
            return Err(RpcError::new(
                codes::TOO_LARGE,
                format!("a contacts file is limited to {} MB", MAX_IMPORT / 1024 / 1024),
            ));
        }
        let data = std::fs::read(&path)
            .map_err(|error| RpcError::new(codes::NOT_FOUND, format!("cannot read the file: {error}")))?;
        Ok((book_name(&path), data))
    })
    .await
    .map_err(crate::session::internal)??;
    let (name, data) = read;
    let (cards, skipped) = tokio::task::spawn_blocking(move || cards_of_file(&data))
        .await
        .map_err(crate::session::internal)?;
    if cards.is_empty() {
        return Err(RpcError::new(codes::INVALID_PARAMS, "this file holds no contacts"));
    }
    let (id, file, now, count) = (
        params.account_id.clone(),
        name.clone(),
        crate::compose::now_ms(),
        cards.len(),
    );
    let book = state
        .store
        .write(move |tx| {
            store::import_book(tx, &id, &file, &cards, now)?;
            let url = store::import_url(&file);
            Ok(store::imported(tx)?
                .into_iter()
                .find(|book| book.account_id == id && book.url == url))
        })
        .await
        .map_err(store_error)?
        .value
        .ok_or_else(|| RpcError::new(codes::INTERNAL_ERROR, "the imported book could not be read back"))?;
    tracing::info!(account = %params.account_id, cards = count, skipped, "contacts: a file was imported");
    Ok(json!(ContactsImportResult {
        book: imported_view(book),
        skipped,
    }))
}

/// `contacts.remove_import`: a book imported from a file, and its contacts.
pub(crate) async fn remove_import(state: &State, params: ContactsBookRef) -> Result<Value, RpcError> {
    let removed = state
        .store
        .write(move |tx| store::remove_import(tx, &params.account_id, &params.url))
        .await
        .map_err(store_error)?
        .value;
    Ok(json!({ "removed": removed }))
}

fn labelled(values: Vec<Labelled>) -> Vec<LabelledValue> {
    values
        .into_iter()
        .map(|value| LabelledValue {
            value: value.value,
            label: value.label,
        })
        .collect()
}

fn contact_view(contact: store::Contact) -> ContactView {
    ContactView {
        account_id: contact.account_id,
        book: contact.book,
        name: contact.name,
        nickname: contact.nickname,
        organization: contact.organization,
        title: contact.title,
        emails: labelled(contact.emails),
        phones: labelled(contact.phones),
        addresses: labelled(contact.addresses),
        categories: contact.categories,
        has_photo: contact.has_photo,
    }
}

/// `contacts.lookup`: the contacts with an address. `scope`: an agent's accounts.
pub(crate) async fn lookup(
    state: &State,
    params: ContactsLookupParams,
    scope: Option<Vec<String>>,
) -> Result<Value, RpcError> {
    let address = params.address.trim().to_owned();
    if !address.contains('@') || address.len() > 320 {
        return Err(RpcError::new(codes::INVALID_PARAMS, "that is not an address"));
    }
    let found = state
        .store
        .read(move |conn| store::lookup(conn, &address, scope.as_deref()))
        .await
        .map_err(store_error)?;
    Ok(json!(ContactsResult {
        contacts: found.into_iter().map(contact_view).collect(),
    }))
}

/// `contacts.search`: contacts by name, organization or address.
pub(crate) async fn search(
    state: &State,
    params: ContactsSearchParams,
    scope: Option<Vec<String>>,
) -> Result<Value, RpcError> {
    let limit = params.limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            format!("limit must be 1 to {MAX_LIMIT}"),
        ));
    }
    if params.query.len() > 200 {
        return Err(RpcError::new(codes::INVALID_PARAMS, "that is too long to look for"));
    }
    let accounts = scope.or(params.account_id.map(|account| vec![account]));
    let query = params.query;
    let found = state
        .store
        .read(move |conn| store::search(conn, &query, accounts.as_deref(), limit))
        .await
        .map_err(store_error)?;
    Ok(json!(ContactsResult {
        contacts: found.into_iter().map(contact_view).collect(),
    }))
}

/// `contacts.photos`: the photos of these addresses, for avatars.
pub(crate) async fn photos(state: &State, params: ContactsPhotosParams) -> Result<Value, RpcError> {
    if params.addresses.len() > MAX_PHOTOS {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            format!("at most {MAX_PHOTOS} addresses at once"),
        ));
    }
    let addresses = params.addresses;
    let (found, known) = state
        .store
        .read(move |conn| {
            Ok((
                store::photos(conn, &addresses, None)?,
                store::known(conn, &addresses, None)?,
            ))
        })
        .await
        .map_err(store_error)?;
    let photos: HashMap<String, ContactPhoto> = found
        .into_iter()
        .map(|(address, media_type, bytes)| {
            let photo = ContactPhoto {
                address: address.clone(),
                media_type,
                data: regards_core::encoding::base64(&bytes),
            };
            (address, photo)
        })
        .collect();
    Ok(json!(ContactsPhotosResult {
        photos: photos.into_values().collect(),
        known,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_addresses_are_made_whole() {
        assert_eq!(
            normalized("sync.example.org").as_deref(),
            Some("https://sync.example.org/")
        );
        assert_eq!(
            normalized(" https://dav.example.org:8443/dav ").as_deref(),
            Some("https://dav.example.org:8443/dav")
        );
        assert_eq!(normalized("a b"), None);
        assert_eq!(normalized(""), None);
    }

    #[test]
    fn a_kept_password_is_for_the_server_it_was_given_for() {
        let known = "https://dav.example.org/ab/";
        for same in [
            "dav.example.org",
            "https://DAV.example.org/other/",
            "https://dav.example.org/ab/",
        ] {
            assert!(same_server(Some(same), known), "{same}");
        }
        for other in [
            "https://dav.example.org:8443/ab/",
            "https://example.org/",
            "https://dav.example.org.elsewhere.example/",
            "https://dav.example.org@elsewhere.example/",
            "",
        ] {
            assert!(!same_server(Some(other), known), "{other}");
        }
        assert!(!same_server(None, known), "a search may end anywhere");
    }

    #[test]
    fn a_server_elsewhere_is_asked_about_before_it_gets_the_password() {
        let mut candidates = Candidates::default();
        let found = [
            "https://dav.example.org/dav/",
            "https://example.org:8443/",
            "https://mail.host.example/dav/",
            "https://dav.host.example/",
            "https://dav.elsewhere.example/",
            "https://notexample.org/",
            "https://example.org.elsewhere.example/",
            "https://example.org@elsewhere.example/",
            "https://dav.example.org/dav/",
        ];
        candidates.add(found.into_iter().map(str::to_owned), "Example.org", "mail.host.example");
        assert_eq!(
            candidates.own,
            [
                "https://dav.example.org/dav/",
                "https://example.org:8443/",
                "https://mail.host.example/dav/"
            ]
        );
        assert_eq!(
            candidates.elsewhere,
            [
                "https://dav.host.example/",
                "https://dav.elsewhere.example/",
                "https://notexample.org/",
                "https://example.org.elsewhere.example/",
                "https://example.org@elsewhere.example/"
            ]
        );
        assert!(!is_own("https://anything.example/", "", ""));
    }

    #[test]
    fn cards_are_kept_by_their_path_on_the_book_s_site() {
        let book = "https://dav.example.org/ab/me/contacts/";
        assert_eq!(key_of(book, "lena.vcf").as_deref(), Some("/ab/me/contacts/lena.vcf"));
        assert_eq!(
            key_of(book, "https://dav.example.org/ab/me/contacts/lena.vcf").as_deref(),
            Some("/ab/me/contacts/lena.vcf"),
            "a full address and a path are the same card"
        );
        assert_eq!(
            key_of(book, "https://elsewhere.example.net/x.vcf"),
            None,
            "another site"
        );
        assert!(same_resource("/ab/me/contacts", "/ab/me/contacts/"));
    }

    #[test]
    fn the_most_useful_failure_is_told() {
        let mut best = None;
        keep_worst(&mut best, Failure::NotFound);
        keep_worst(&mut best, Failure::Answer(404));
        keep_worst(&mut best, Failure::Login);
        keep_worst(&mut best, Failure::NoBooks);
        assert!(matches!(best, Some(Failure::Login)));
        assert_eq!(Failure::Login.reason(), ContactsFailure::AuthFailed);
    }
}

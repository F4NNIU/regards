//! Contacts from a CardDAV server end to end (ADR-0022), against a fake one
//! over TLS: found from the address typed, connected with the account's
//! mail password, synced, then read back by address, by name, as a
//! suggestion and as a photo; then only what changed fetched; closed to agents with no access; refused
//! with a wrong password; and forgotten with the server. And a `.vcf` file
//! imported, without any server: read back, imported again, and removed.
//!
//! And, opt-in, against a real server (Radicale in CI):
//! `REGARDS_TEST_CARDDAV=https://localhost:35232/ REGARDS_TEST_CARDDAV_CA=ca.pem \
//! cargo test -p regards-daemon --test contacts -- --ignored live_`

#[path = "../../regards-imap/tests/support/fake_imap.rs"]
mod fake_imap;
#[path = "../../regards-smtp/tests/support/fake_smtp.rs"]
mod fake_smtp;
#[path = "support/world.rs"]
mod world;

use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose,
};
use regards_core::encoding::base64;
use regards_core::secret::Secret;
use regards_ipc::protocol::{
    AccountRef, ClientKind, ContactsBookRef, ContactsConnectParams, ContactsDiscoverResult, ContactsImportParams,
    ContactsImportResult, ContactsLoginParams, ContactsLookupParams, ContactsPhotosParams, ContactsPhotosResult,
    ContactsResult, ContactsSource, ContactsStatusResult, ContactsSyncParams, PeopleSuggestParams, PeopleSuggestResult,
    codes, methods,
};
use regards_ipc::{Client, ClientError};
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::crypto::ring;
use tokio_rustls::rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use world::World;

/// A CA, and a server certificate for `localhost`.
fn server_config() -> (String, Arc<ServerConfig>) {
    let ca_key = KeyPair::generate().unwrap();
    let mut ca = CertificateParams::new(Vec::<String>::new()).unwrap();
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::DigitalSignature];
    ca.distinguished_name.push(DnType::CommonName, "Regards Test CA");
    let ca_cert = ca.self_signed(&ca_key).unwrap();
    let issuer = Issuer::from_params(&ca, &ca_key);
    let leaf_key = KeyPair::generate().unwrap();
    let mut leaf = CertificateParams::new(vec!["localhost".to_owned()]).unwrap();
    leaf.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let leaf_cert = leaf.signed_by(&leaf_key, &issuer).unwrap();
    let config = ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![leaf_cert.der().clone()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der())),
        )
        .unwrap();
    (ca_cert.pem(), Arc::new(config))
}

const MULTISTATUS: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:" xmlns:card="urn:ietf:params:xml:ns:carddav">"#;

fn propstat(props: &str) -> String {
    format!("<d:propstat><d:prop>{props}</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>")
}

fn response(href: &str, props: &str) -> String {
    format!("<d:response><d:href>{href}</d:href>{}</d:response>", propstat(props))
}

/// Lena's card: a name, an organization, an address, a phone and a photo.
fn lena() -> String {
    let photo = base64(b"\x89PNG\r\n\x1a\n0000");
    format!(
        "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:lena-1\r\nFN:Lena Okafor\r\nORG:Garden Club\r\n\
         EMAIL;TYPE=work:Lena@Example.test\r\nTEL;TYPE=cell:+41 22 000 00 00\r\n\
         ADR;TYPE=home:;;Rue du Jardin 3;Genève;;1201;Switzerland\r\n\
         PHOTO;ENCODING=b;TYPE=PNG:{photo}\r\nEND:VCARD\r\n"
    )
}

fn sam() -> String {
    "BEGIN:VCARD\r\nVERSION:4.0\r\nFN:Sam Rivera\r\nEMAIL:sam@example.test\r\nEND:VCARD\r\n".to_owned()
}

/// What the server says to one request: a principal, its home, two books
/// (one the server's own). The first holds Lena at version 1, then Sam
/// alone at version 2.
fn answer(version: usize, method: &str, path: &str, body: &str) -> (u16, String) {
    let xml = |parts: Vec<String>| format!("{MULTISTATUS}{}</d:multistatus>", parts.concat());
    let token = format!("tok-{version}");
    match (method, path) {
        ("PROPFIND", "/") => (
            207,
            xml(vec![response(
                "/",
                "<d:current-user-principal><d:href>/principals/ada/</d:href></d:current-user-principal>\
                 <d:resourcetype><d:collection/></d:resourcetype>",
            )]),
        ),
        ("PROPFIND", "/principals/ada/") => (
            207,
            xml(vec![response(
                "/principals/ada/",
                "<card:addressbook-home-set><d:href>/ab/ada/</d:href></card:addressbook-home-set>",
            )]),
        ),
        ("PROPFIND", "/ab/ada/") => (
            207,
            xml(vec![
                response("/ab/ada/", "<d:resourcetype><d:collection/></d:resourcetype>"),
                response(
                    "/ab/ada/contacts/",
                    &format!(
                        "<d:resourcetype><d:collection/><card:addressbook/></d:resourcetype>\
                     <d:displayname>Contacts</d:displayname><d:sync-token>{token}</d:sync-token>\
                     <d:supported-report-set><d:supported-report><d:report><d:sync-collection/></d:report>\
                     </d:supported-report></d:supported-report-set>"
                    ),
                ),
                response(
                    "/ab/ada/z-server-generated--system/",
                    "<d:resourcetype><d:collection/><card:addressbook/></d:resourcetype>\
                     <d:displayname>Users</d:displayname>",
                ),
            ]),
        ),
        ("REPORT", "/ab/ada/contacts/") if body.contains("sync-collection") => {
            let lena = response("/ab/ada/contacts/lena.vcf", "<d:getetag>\"e1\"</d:getetag>");
            let sam = response("/ab/ada/contacts/sam.vcf", "<d:getetag>\"e2\"</d:getetag>");
            let gone = "<d:response><d:href>/ab/ada/contacts/lena.vcf</d:href>\
                        <d:status>HTTP/1.1 404 Not Found</d:status></d:response>"
                .to_owned();
            let changes = if body.contains(&format!(">{token}<")) {
                vec![]
            } else if body.contains(">tok-1<") {
                vec![gone, sam]
            } else if version == 1 {
                vec![lena]
            } else {
                vec![sam]
            };
            let mut parts = changes;
            parts.push(format!("<d:sync-token>{token}</d:sync-token>"));
            (207, xml(parts))
        }
        ("REPORT", "/ab/ada/contacts/") if body.contains("addressbook-multiget") => {
            let mut parts = Vec::new();
            for (name, etag, card) in [("lena.vcf", "e1", lena()), ("sam.vcf", "e2", sam())] {
                if body.contains(name) {
                    let card = card.replace('&', "&amp;").replace('<', "&lt;");
                    parts.push(response(
                        &format!("/ab/ada/contacts/{name}"),
                        &format!("<d:getetag>\"{etag}\"</d:getetag><card:address-data>{card}</card:address-data>"),
                    ));
                }
            }
            (207, xml(parts))
        }
        _ => (404, String::new()),
    }
}

/// The fake server: Basic login as `username` with `password`, else 401;
/// the book at `version`.
async fn serve(username: &'static str, password: &'static str, version: Arc<AtomicUsize>) -> (u16, String) {
    let (ca, config) = server_config();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let expected = format!("Basic {}", base64(format!("{username}:{password}").as_bytes()));
    tokio::spawn(async move {
        loop {
            let (tcp, _) = listener.accept().await.unwrap();
            let Ok(mut tls) = TlsAcceptor::from(Arc::clone(&config)).accept(tcp).await else {
                continue;
            };
            let mut request = Vec::new();
            let mut chunk = [0u8; 4096];
            let (line, authorization, body) = loop {
                let read = tls.read(&mut chunk).await.unwrap_or(0);
                if read == 0 {
                    break (String::new(), None, String::new());
                }
                request.extend_from_slice(&chunk[..read]);
                let text = String::from_utf8_lossy(&request).into_owned();
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    continue;
                };
                let mut lines = head.lines();
                let line = lines.next().unwrap_or_default().to_owned();
                let headers: Vec<(String, String)> = lines
                    .filter_map(|line| line.split_once(": "))
                    .map(|(name, value)| (name.to_ascii_lowercase(), value.to_owned()))
                    .collect();
                let header = |name: &str| headers.iter().find(|(own, _)| own == name).map(|(_, v)| v.clone());
                let length: usize = header("content-length").map_or(0, |value| value.parse().unwrap());
                if body.len() >= length {
                    break (line, header("authorization"), body.to_owned());
                }
            };
            let mut parts = line.split(' ');
            let (method, path) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
            let (status, body) = if authorization.as_deref() == Some(expected.as_str()) {
                answer(version.load(Ordering::SeqCst), method, path, &body)
            } else {
                (401, String::new())
            };
            let reason = match status {
                207 => "Multi-Status",
                401 => "Unauthorized",
                _ => "Not Found",
            };
            let challenge = if status == 401 {
                "WWW-Authenticate: Basic realm=\"contacts\"\r\n"
            } else {
                ""
            };
            let reply = format!(
                "HTTP/1.1 {status} {reason}\r\n{challenge}Content-Type: application/xml; charset=utf-8\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            tls.write_all(reply.as_bytes()).await.ok();
            tls.shutdown().await.ok();
        }
    });
    (port, ca)
}

fn refusal<T: std::fmt::Debug>(result: Result<T, ClientError>) -> regards_ipc::protocol::RpcError {
    match result {
        Err(ClientError::Rpc(error)) => error,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// A thread's stack in this test: the 2 MiB threads have, less room to grow.
const STACK: usize = 1280 * 1024;

/// On a smaller stack than threads have: finding the server goes deepest of
/// the daemon's paths (TLS, below the session's dispatch). An unoptimised
/// dispatch keeps a slot for every future it awaits, so what it needs grows
/// with each method; this fails well before 2 MiB would.
#[test]
fn a_server_is_found_synced_read_and_forgotten() {
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(Box::pin(found_synced_read_and_forgotten()));
        })
        .unwrap()
        .join()
        .unwrap();
}

async fn found_synced_read_and_forgotten() {
    let version = Arc::new(AtomicUsize::new(1));
    let (port, ca) = serve("ada@example.test", fake_imap::right_password(), Arc::clone(&version)).await;
    let mut world = World::new(Duration::from_secs(60)).await;
    world.tls = world.tls.clone().with_extra_roots_pem(ca.as_bytes()).unwrap();
    let running = world.start().await;
    let mut desktop = running.desktop;
    let account = world.add_account(&mut desktop).await;
    let url = format!("https://localhost:{port}/");
    let login = |password: Option<&str>| ContactsLoginParams {
        account_id: account.id.clone(),
        url: Some(url.clone()),
        username: None,
        password: password.map(Secret::new),
        mail_password: false,
    };

    // A wrong password is refused, and says so.
    let refused = refusal(
        desktop
            .call::<_, ContactsDiscoverResult>(methods::CONTACTS_DISCOVER, login(Some("nope")))
            .await,
    );
    assert_eq!(refused.code, codes::CONTACTS_FAILED);
    assert_eq!(refused.data.unwrap()["reason"], "auth_failed");

    // With the mail password: the books, the server's own not suggested.
    let found: ContactsDiscoverResult = desktop.call(methods::CONTACTS_DISCOVER, login(None)).await.unwrap();
    let books: Vec<(Option<&str>, bool)> = found
        .books
        .iter()
        .map(|book| (book.name.as_deref(), book.suggested))
        .collect();
    assert_eq!(books, [(Some("Contacts"), true), (Some("Users"), false)]);

    let connected: ContactsSource = desktop
        .call(
            methods::CONTACTS_CONNECT,
            ContactsConnectParams {
                account_id: account.id.clone(),
                url: Some(url.clone()),
                username: None,
                password: None,
                mail_password: false,
                books: None,
            },
        )
        .await
        .unwrap();
    assert!(!connected.own_password, "the mail password, not one of its own");
    assert_eq!(connected.username, "ada@example.test");

    // Synced in the background.
    let deadline = Instant::now() + Duration::from_secs(20);
    let source = loop {
        let status: ContactsStatusResult = desktop.call(methods::CONTACTS_STATUS, Value::Null).await.unwrap();
        let source = status.sources.into_iter().next().unwrap();
        if source.last_sync_at.is_some() && !source.syncing {
            break source;
        }
        assert!(Instant::now() < deadline, "not synced: {source:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(source.last_error, None);
    let books: Vec<(bool, u32)> = source.books.iter().map(|book| (book.used, book.count)).collect();
    assert_eq!(books, [(true, 1), (false, 0)]);

    let lookup = |address: &str| ContactsLookupParams {
        address: address.into(),
    };
    let found: ContactsResult = desktop
        .call(methods::CONTACTS_LOOKUP, lookup("LENA@example.test"))
        .await
        .unwrap();
    let lena = &found.contacts[0];
    assert_eq!(
        (lena.name.as_deref(), lena.organization.as_deref(), lena.book.as_deref()),
        (Some("Lena Okafor"), Some("Garden Club"), Some("Contacts"))
    );
    assert_eq!(lena.phones[0].label.as_deref(), Some("cell"));
    assert_eq!(
        (lena.addresses[0].value.as_str(), lena.addresses[0].label.as_deref()),
        ("Rue du Jardin 3, 1201 Genève, Switzerland", Some("home"))
    );
    assert!(lena.has_photo);

    let suggested: PeopleSuggestResult = desktop
        .call(
            methods::PEOPLE_SUGGEST,
            PeopleSuggestParams {
                query: "okaf".into(),
                ..PeopleSuggestParams::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        (
            suggested.people[0].name.as_deref(),
            suggested.people[0].address.as_deref()
        ),
        (Some("Lena Okafor"), Some("lena@example.test")),
        "a contact is suggested before any mail with them"
    );
    assert!(suggested.people[0].contact, "and said to be one");
    assert_eq!(
        (
            suggested.people[0].book.as_deref(),
            suggested.people[0].organization.as_deref()
        ),
        (Some("Contacts"), Some("Garden Club"))
    );

    let photos: ContactsPhotosResult = desktop
        .call(
            methods::CONTACTS_PHOTOS,
            ContactsPhotosParams {
                addresses: vec!["lena@example.test".into(), "nobody@example.test".into()],
            },
        )
        .await
        .unwrap();
    assert_eq!(photos.photos.len(), 1);
    assert_eq!(photos.photos[0].media_type, "image/png");
    assert_eq!(
        photos.known,
        vec!["lena@example.test".to_owned()],
        "known, the stranger not"
    );

    // Lena removed and Sam added on the server: only the change is fetched.
    version.store(2, Ordering::SeqCst);
    let _: Value = desktop
        .call(methods::CONTACTS_SYNC, ContactsSyncParams::default())
        .await
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let found: ContactsResult = desktop
            .call(methods::CONTACTS_LOOKUP, lookup("sam@example.test"))
            .await
            .unwrap();
        if !found.contacts.is_empty() {
            assert_eq!(found.contacts[0].name.as_deref(), Some("Sam Rivera"));
            break;
        }
        assert!(Instant::now() < deadline, "Sam did not come");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let found: ContactsResult = desktop
        .call(methods::CONTACTS_LOOKUP, lookup("lena@example.test"))
        .await
        .unwrap();
    assert!(found.contacts.is_empty(), "Lena went");

    // An agent with no access to the account sees none of it.
    let mut agent = Client::connect(&running.endpoint, ClientKind::Mcp).await.unwrap();
    let seen: ContactsResult = agent
        .call(methods::CONTACTS_LOOKUP, lookup("lena@example.test"))
        .await
        .unwrap();
    assert!(seen.contacts.is_empty());
    let refused = refusal(
        agent
            .call::<_, ContactsStatusResult>(methods::CONTACTS_STATUS, Value::Null)
            .await,
    );
    assert_eq!(refused.code, codes::FORBIDDEN);

    // Disconnected: the contacts go with the server.
    let _: Value = desktop
        .call(
            methods::CONTACTS_DISCONNECT,
            AccountRef {
                account_id: account.id.clone(),
            },
        )
        .await
        .unwrap();
    let found: ContactsResult = desktop
        .call(methods::CONTACTS_LOOKUP, lookup("lena@example.test"))
        .await
        .unwrap();
    assert!(found.contacts.is_empty());
    let status: ContactsStatusResult = desktop.call(methods::CONTACTS_STATUS, Value::Null).await.unwrap();
    assert!(status.sources.is_empty());
}

#[tokio::test]
async fn a_file_is_imported_read_imported_again_and_removed() {
    let world = World::new(Duration::from_secs(60)).await;
    let running = world.start().await;
    let mut desktop = running.desktop;
    let account = world.add_account(&mut desktop).await;
    let file = world.temp.path().join("Friends.vcf");
    // Lena, as a phone exports her; Zoë, as Outlook does (vCard 2.1);
    // and a card with nothing to show.
    let zoe = "BEGIN:VCARD\r\nVERSION:2.1\r\nN;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:;Zo=C3=AB\r\n\
               FN;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:Zo=C3=AB Bianchi\r\nEMAIL;INTERNET:zoe@example.test\r\nEND:VCARD\r\n";
    std::fs::write(
        &file,
        format!("{}{zoe}BEGIN:VCARD\r\nVERSION:3.0\r\nEND:VCARD\r\n", lena()),
    )
    .unwrap();
    let import = |path: &std::path::Path| ContactsImportParams {
        account_id: account.id.clone(),
        path: path.to_string_lossy().into_owned(),
    };

    let refused = refusal(
        desktop
            .call::<_, ContactsImportResult>(methods::CONTACTS_IMPORT, import(std::path::Path::new("Friends.vcf")))
            .await,
    );
    assert_eq!(refused.code, codes::INVALID_PARAMS, "only a full path");
    let empty = world.temp.path().join("notes.vcf");
    std::fs::write(&empty, "just some notes\r\n").unwrap();
    let refused = refusal(
        desktop
            .call::<_, ContactsImportResult>(methods::CONTACTS_IMPORT, import(&empty))
            .await,
    );
    assert_eq!(refused.message, "this file holds no contacts");

    let imported: ContactsImportResult = desktop.call(methods::CONTACTS_IMPORT, import(&file)).await.unwrap();
    assert_eq!(
        (imported.book.name.as_deref(), imported.book.count, imported.skipped),
        (Some("Friends.vcf"), 2, 1)
    );
    let lookup = |address: &str| ContactsLookupParams {
        address: address.into(),
    };
    let found: ContactsResult = desktop
        .call(methods::CONTACTS_LOOKUP, lookup("zoe@example.test"))
        .await
        .unwrap();
    assert_eq!(
        (found.contacts[0].name.as_deref(), found.contacts[0].book.as_deref()),
        (Some("Zoë Bianchi"), Some("Friends.vcf"))
    );
    let suggested: PeopleSuggestResult = desktop
        .call(
            methods::PEOPLE_SUGGEST,
            PeopleSuggestParams {
                query: "bianc".into(),
                ..PeopleSuggestParams::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(suggested.people[0].address.as_deref(), Some("zoe@example.test"));
    let photos: ContactsPhotosResult = desktop
        .call(
            methods::CONTACTS_PHOTOS,
            ContactsPhotosParams {
                addresses: vec!["lena@example.test".into()],
            },
        )
        .await
        .unwrap();
    assert_eq!(photos.photos.len(), 1, "a photo in the file is kept");

    // No server: the file's book is listed alone, and nothing to disconnect.
    let status: ContactsStatusResult = desktop.call(methods::CONTACTS_STATUS, Value::Null).await.unwrap();
    assert!(status.sources.is_empty());
    assert_eq!(status.imported, std::slice::from_ref(&imported.book));
    let disconnected: Value = desktop
        .call(
            methods::CONTACTS_DISCONNECT,
            AccountRef {
                account_id: account.id.clone(),
            },
        )
        .await
        .unwrap();
    assert_eq!(disconnected["removed"], false);

    // An agent with no access to the account sees none of it.
    let mut agent = Client::connect(&running.endpoint, ClientKind::Mcp).await.unwrap();
    let seen: ContactsResult = agent
        .call(methods::CONTACTS_LOOKUP, lookup("zoe@example.test"))
        .await
        .unwrap();
    assert!(seen.contacts.is_empty());
    let refused = refusal(
        agent
            .call::<_, ContactsImportResult>(methods::CONTACTS_IMPORT, import(&file))
            .await,
    );
    assert_eq!(refused.code, codes::FORBIDDEN);

    // The file again, without Lena: she goes.
    std::fs::write(&file, zoe).unwrap();
    let again: ContactsImportResult = desktop.call(methods::CONTACTS_IMPORT, import(&file)).await.unwrap();
    assert_eq!(
        (again.book.url.as_str(), again.book.count, again.skipped),
        ("file:Friends.vcf", 1, 0)
    );
    let found: ContactsResult = desktop
        .call(methods::CONTACTS_LOOKUP, lookup("lena@example.test"))
        .await
        .unwrap();
    assert!(found.contacts.is_empty());

    // Removed: its contacts go with it.
    let removed: Value = desktop
        .call(
            methods::CONTACTS_REMOVE_IMPORT,
            ContactsBookRef {
                account_id: account.id.clone(),
                url: again.book.url.clone(),
            },
        )
        .await
        .unwrap();
    assert_eq!(removed["removed"], true);
    let found: ContactsResult = desktop
        .call(methods::CONTACTS_LOOKUP, lookup("zoe@example.test"))
        .await
        .unwrap();
    assert!(found.contacts.is_empty());
    let status: ContactsStatusResult = desktop.call(methods::CONTACTS_STATUS, Value::Null).await.unwrap();
    assert!(status.imported.is_empty());
}

/// A real CardDAV server (Radicale in CI): `REGARDS_TEST_CARDDAV` its
/// address, `REGARDS_TEST_CARDDAV_CA` the CA that signed its certificate.
struct LiveDav {
    url: String,
    ca: Vec<u8>,
    user: String,
    password: String,
}

fn live_dav() -> LiveDav {
    let url = std::env::var("REGARDS_TEST_CARDDAV").expect("REGARDS_TEST_CARDDAV=https://localhost:35232/");
    let ca = std::fs::read(std::env::var("REGARDS_TEST_CARDDAV_CA").expect("REGARDS_TEST_CARDDAV_CA=ca.pem")).unwrap();
    LiveDav {
        url: format!("{}/", url.trim_end_matches('/')),
        ca,
        user: std::env::var("REGARDS_TEST_CARDDAV_USER").unwrap_or_else(|_| "ada".into()),
        password: std::env::var("REGARDS_TEST_CARDDAV_PASSWORD").unwrap_or_else(|_| "pass".into()),
    }
}

impl LiveDav {
    /// `method` on `url` as the test's user, as another client would: the
    /// status the server answered.
    async fn send(&self, method: &str, url: &str, content_type: &str, body: &str) -> u16 {
        let tls = regards_net::TlsOptions::platform()
            .with_extra_roots_pem(&self.ca)
            .unwrap();
        let login = format!(
            "Basic {}",
            base64(format!("{}:{}", self.user, self.password).as_bytes())
        );
        let mut headers = vec![("Authorization", login.as_str())];
        if !content_type.is_empty() {
            headers.push(("Content-Type", content_type));
        }
        regards_net::https::request(
            method,
            url,
            &headers,
            body.as_bytes(),
            1 << 20,
            Duration::from_secs(30),
            &tls,
        )
        .await
        .unwrap()
        .status
    }

    async fn put(&self, url: &str, card: &str) {
        let status = self.send("PUT", url, "text/vcard; charset=utf-8", card).await;
        assert!(matches!(status, 201 | 204), "PUT {url}: {status}");
    }
}

#[tokio::test]
#[ignore = "needs a real CardDAV server (REGARDS_TEST_CARDDAV, REGARDS_TEST_CARDDAV_CA)"]
async fn live_contacts_sync_from_a_real_server_and_follow_its_changes() {
    let dav = live_dav();
    let mut world = World::new(Duration::from_secs(60)).await;
    world.tls = world.tls.clone().with_extra_roots_pem(&dav.ca).unwrap();
    let running = world.start().await;
    let mut desktop = running.desktop;
    let account = world.add_account(&mut desktop).await;

    // A book of the test's own, so a run finds only its cards.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let name = format!("Live {nanos}");
    let book = format!("{}{}/live-{nanos}/", dav.url, dav.user);
    let made = dav
        .send(
            "MKCOL",
            &book,
            "application/xml; charset=utf-8",
            &format!(
                r#"<?xml version="1.0" encoding="utf-8"?>
<d:mkcol xmlns:d="DAV:" xmlns:card="urn:ietf:params:xml:ns:carddav"><d:set><d:prop>
<d:resourcetype><d:collection/><card:addressbook/></d:resourcetype><d:displayname>{name}</d:displayname>
</d:prop></d:set></d:mkcol>"#
            ),
        )
        .await;
    assert_eq!(made, 201, "MKCOL {book}");
    dav.put(&format!("{book}lena.vcf"), &lena()).await;
    let zoe = |name: &str| {
        format!(
            "BEGIN:VCARD\r\nVERSION:4.0\r\nUID:zoe-1\r\nFN:{name}\r\nEMAIL;TYPE=home:zoe@example.test\r\nEND:VCARD\r\n"
        )
    };
    dav.put(&format!("{book}zoe.vcf"), &zoe("Zoë Bianchi")).await;

    let login = |password: &str| ContactsLoginParams {
        account_id: account.id.clone(),
        url: Some(dav.url.clone()),
        username: Some(dav.user.clone()),
        password: Some(Secret::new(password)),
        mail_password: false,
    };

    // A wrong password is refused, and says so.
    let refused = refusal(
        desktop
            .call::<_, ContactsDiscoverResult>(methods::CONTACTS_DISCOVER, login("not-the-password"))
            .await,
    );
    assert_eq!(refused.code, codes::CONTACTS_FAILED);
    assert_eq!(refused.data.unwrap()["reason"], "auth_failed");

    // Found from the server's address alone, the test's book among the others.
    let found: ContactsDiscoverResult = desktop
        .call(methods::CONTACTS_DISCOVER, login(&dav.password))
        .await
        .unwrap();
    let ours = found
        .books
        .iter()
        .find(|found| found.name.as_deref() == Some(name.as_str()))
        .unwrap_or_else(|| panic!("{name} not found in {:?}", found.books));
    assert!(ours.suggested);
    let ours = ours.url.clone();

    let connected: ContactsSource = desktop
        .call(
            methods::CONTACTS_CONNECT,
            ContactsConnectParams {
                account_id: account.id.clone(),
                url: Some(dav.url.clone()),
                username: Some(dav.user.clone()),
                password: Some(Secret::new(&dav.password)),
                mail_password: false,
                books: Some(vec![ours.clone()]),
            },
        )
        .await
        .unwrap();
    assert!(connected.own_password);

    let synced = async |desktop: &mut Client, count: u32| {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let status: ContactsStatusResult = desktop.call(methods::CONTACTS_STATUS, Value::Null).await.unwrap();
            let source = status.sources.into_iter().next().unwrap();
            let book = source.books.iter().find(|book| book.url == ours).unwrap();
            if source.last_sync_at.is_some() && !source.syncing && book.count == count {
                assert_eq!(source.last_error, None);
                assert!(book.used);
                return;
            }
            assert!(Instant::now() < deadline, "not synced: {source:?}");
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    };
    synced(&mut desktop, 2).await;

    let lookup = async |desktop: &mut Client, address: &str| -> ContactsResult {
        desktop
            .call(
                methods::CONTACTS_LOOKUP,
                ContactsLookupParams {
                    address: address.into(),
                },
            )
            .await
            .unwrap()
    };
    let found = lookup(&mut desktop, "lena@example.test").await;
    let lena = &found.contacts[0];
    assert_eq!(
        (lena.name.as_deref(), lena.organization.as_deref(), lena.book.as_deref()),
        (Some("Lena Okafor"), Some("Garden Club"), Some(name.as_str()))
    );
    assert!(lena.has_photo);
    let photos: ContactsPhotosResult = desktop
        .call(
            methods::CONTACTS_PHOTOS,
            ContactsPhotosParams {
                addresses: vec!["lena@example.test".into()],
            },
        )
        .await
        .unwrap();
    assert_eq!(photos.photos[0].media_type, "image/png");

    // Another client changes the book: Lena deleted, Zoë renamed, Sam added.
    // Synced again, only that comes, with the server's own sync token.
    let deleted = dav.send("DELETE", &format!("{book}lena.vcf"), "", "").await;
    assert!(matches!(deleted, 200 | 204), "DELETE: {deleted}");
    dav.put(&format!("{book}zoe.vcf"), &zoe("Zoë Bianchi-Rossi")).await;
    // A client stores a card with a UID (RFC 6352, 5.1), and Radicale
    // refuses one without.
    dav.put(&format!("{book}sam.vcf"), &sam().replace("FN:", "UID:sam-1\r\nFN:"))
        .await;
    let _: Value = desktop
        .call(methods::CONTACTS_SYNC, ContactsSyncParams::default())
        .await
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while lookup(&mut desktop, "sam@example.test").await.contacts.is_empty() {
        assert!(Instant::now() < deadline, "Sam did not come");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    synced(&mut desktop, 2).await;
    assert!(
        lookup(&mut desktop, "lena@example.test").await.contacts.is_empty(),
        "Lena went"
    );
    assert_eq!(
        lookup(&mut desktop, "zoe@example.test").await.contacts[0]
            .name
            .as_deref(),
        Some("Zoë Bianchi-Rossi")
    );

    // Disconnected: the contacts go; the server's book is left as it was,
    // then taken away by the test.
    let _: Value = desktop
        .call(
            methods::CONTACTS_DISCONNECT,
            AccountRef {
                account_id: account.id.clone(),
            },
        )
        .await
        .unwrap();
    assert!(lookup(&mut desktop, "sam@example.test").await.contacts.is_empty());
    let removed = dav.send("DELETE", &book, "", "").await;
    assert!(matches!(removed, 200 | 204), "DELETE {book}: {removed}");
}

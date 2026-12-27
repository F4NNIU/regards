//! The WebDAV client against a local TLS server: redirects followed with
//! the method kept, Basic then Digest when the server asks, the password
//! kept to its site, and never a redirect down to plain HTTP.

use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose,
};
use regards_net::TlsOptions;
use regards_net::webdav::{DavClient, Login};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::crypto::ring;
use tokio_rustls::rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use zeroize::Zeroizing;

/// A CA, and a server certificate for `localhost` and `127.0.0.1`.
fn server_config() -> (String, Arc<ServerConfig>) {
    let ca_key = KeyPair::generate().unwrap();
    let mut ca = CertificateParams::new(Vec::<String>::new()).unwrap();
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::DigitalSignature];
    ca.distinguished_name.push(DnType::CommonName, "Regards Test CA");
    let ca_cert = ca.self_signed(&ca_key).unwrap();
    let issuer = Issuer::from_params(&ca, &ca_key);
    let leaf_key = KeyPair::generate().unwrap();
    let mut leaf = CertificateParams::new(vec!["localhost".to_owned(), "127.0.0.1".to_owned()]).unwrap();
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

/// One request as the server read it.
#[derive(Debug, Clone)]
struct Seen {
    line: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Seen {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(own, _)| own.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// A server that answers each request with what `answer` says, and keeps
/// what it was sent.
async fn serve(answer: impl Fn(&Seen, u16) -> String + Send + Sync + 'static) -> (u16, String, Arc<Mutex<Vec<Seen>>>) {
    let (ca, config) = server_config();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&seen);
    let answer = Arc::new(answer);
    tokio::spawn(async move {
        loop {
            let (tcp, _) = listener.accept().await.unwrap();
            let Ok(mut tls) = TlsAcceptor::from(Arc::clone(&config)).accept(tcp).await else {
                continue;
            };
            let mut request = Vec::new();
            let mut chunk = [0u8; 4096];
            let seen_now = loop {
                let read = tls.read(&mut chunk).await.unwrap();
                request.extend_from_slice(&chunk[..read]);
                let text = String::from_utf8_lossy(&request).into_owned();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let mut lines = head.lines();
                    let line = lines.next().unwrap().to_owned();
                    let headers: Vec<(String, String)> = lines
                        .filter_map(|line| line.split_once(": "))
                        .map(|(name, value)| (name.to_owned(), value.to_owned()))
                        .collect();
                    let length: usize = headers
                        .iter()
                        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                        .map_or(0, |(_, value)| value.parse().unwrap());
                    if body.len() >= length {
                        break Seen {
                            line,
                            headers,
                            body: body.to_owned(),
                        };
                    }
                }
            };
            let reply = answer(&seen_now, port);
            kept.lock().unwrap().push(seen_now);
            tls.write_all(reply.as_bytes()).await.unwrap();
            tls.shutdown().await.ok();
        }
    });
    (port, ca, seen)
}

fn reply(status: &str, headers: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn login() -> Option<Login> {
    Some(Login {
        username: "lena".into(),
        password: Zeroizing::new("Circle of Life".into()),
    })
}

#[tokio::test]
async fn a_redirect_then_a_digest_login() {
    let (port, ca, log) = serve(|request, _| {
        let path = request.line.split_whitespace().nth(1).unwrap();
        match (path, request.header("authorization")) {
            ("/.well-known/carddav", _) => reply("301 Moved Permanently", "Location: /dav/\r\n", ""),
            ("/dav/", Some(auth)) if auth.starts_with("Basic ") => reply(
                "401 Unauthorized",
                "WWW-Authenticate: Basic realm=\"dav\"\r\nWWW-Authenticate: Digest realm=\"dav\", nonce=\"n1\", qop=\"auth\", algorithm=MD5\r\n",
                "",
            ),
            ("/dav/", Some(auth)) if auth.starts_with("Digest ") => {
                reply("207 Multi-Status", "Content-Type: application/xml\r\n", "<multistatus/>")
            }
            _ => reply("400 Bad Request", "", ""),
        }
    })
    .await;
    let tls = TlsOptions::default().with_extra_roots_pem(ca.as_bytes()).unwrap();
    let start = format!("https://localhost:{port}/.well-known/carddav");
    let client = DavClient::new(&start, login(), tls).unwrap();
    let answer = client
        .send("PROPFIND", &start, Some("0"), "<propfind/>", 1024 * 1024)
        .await
        .unwrap();
    assert_eq!(answer.response.status, 207);
    assert_eq!(answer.url, format!("https://localhost:{port}/dav/"));
    let seen = log.lock().unwrap().clone();
    assert_eq!(seen.len(), 3, "{seen:#?}");
    for request in &seen {
        assert!(
            request.line.starts_with("PROPFIND "),
            "the method is kept: {}",
            request.line
        );
        assert_eq!(request.header("depth"), Some("0"));
        assert_eq!(request.body, "<propfind/>", "and the body");
    }
    let digest = seen[2].header("authorization").unwrap();
    assert!(digest.contains("username=\"lena\""), "{digest}");
    assert!(
        digest.contains("uri=\"/dav/\"") && digest.contains("nc=00000001"),
        "{digest}"
    );

    // The next request answers the same nonce at once, counted on: no 401 first.
    let again = client
        .send("PROPFIND", &answer.url, Some("0"), "<propfind/>", 1024)
        .await
        .unwrap();
    assert_eq!(again.response.status, 207);
    let seen = log.lock().unwrap().clone();
    assert_eq!(seen.len(), 4, "{seen:#?}");
    assert!(seen[3].header("authorization").unwrap().contains("nc=00000002"));
}

#[tokio::test]
async fn the_password_stays_on_its_site_and_off_plain_http() {
    let (port, ca, seen) = serve(|request, port| {
        let path = request.line.split_whitespace().nth(1).unwrap();
        match path {
            "/elsewhere" => reply(
                "307 Temporary Redirect",
                &format!("Location: https://127.0.0.1:{port}/other\r\n"),
                "",
            ),
            "/other" => reply("401 Unauthorized", "WWW-Authenticate: Basic realm=\"x\"\r\n", ""),
            "/down" => reply("302 Found", &format!("Location: http://localhost:{port}/plain\r\n"), ""),
            "/loop" => reply("302 Found", "Location: /loop\r\n", ""),
            _ => reply("404 Not Found", "", ""),
        }
    })
    .await;
    let tls = TlsOptions::default().with_extra_roots_pem(ca.as_bytes()).unwrap();
    let client = DavClient::new(&format!("https://localhost:{port}/"), login(), tls).unwrap();

    let answer = client
        .send(
            "PROPFIND",
            &format!("https://localhost:{port}/elsewhere"),
            Some("0"),
            "",
            1024,
        )
        .await
        .unwrap();
    assert_eq!(answer.response.status, 401, "followed, but without the password");
    {
        let seen = seen.lock().unwrap();
        assert!(seen[0].header("authorization").is_some(), "its own site");
        assert_eq!(seen[1].header("authorization"), None, "another site: no password");
    }

    let down = client
        .send("GET", &format!("https://localhost:{port}/down"), None, "", 1024)
        .await
        .unwrap_err();
    assert!(down.to_string().contains("not secure"), "{down}");
    // Nor when the server's answer names such an address (where the books are).
    let asked = seen.lock().unwrap().len();
    let plain = client
        .send("PROPFIND", &format!("http://localhost:{port}/books/"), None, "", 1024)
        .await
        .unwrap_err();
    assert!(plain.to_string().contains("not secure"), "{plain}");
    // An address that would end the request early is never sent.
    client
        .send(
            "GET",
            &format!("https://localhost:{port}/x HTTP/1.1\r\nHost: h\r\n\r\nDELETE /y"),
            None,
            "",
            1024,
        )
        .await
        .unwrap_err();
    assert_eq!(seen.lock().unwrap().len(), asked, "neither was asked");
    let endless = client
        .send("GET", &format!("https://localhost:{port}/loop"), None, "", 1024)
        .await
        .unwrap_err();
    assert!(endless.to_string().contains("too many"), "{endless}");
}

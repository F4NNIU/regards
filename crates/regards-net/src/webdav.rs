//! WebDAV requests to a contacts server (ADR-0022): PROPFIND, REPORT and
//! GET over the HTTPS client. It logs in with Basic, or with Digest when the
//! server asks for it, and follows redirects itself so that the password
//! only ever goes to the site the person chose, and never in the clear.

use crate::auth::{self, DigestChallenge};
use crate::https::{self, HttpsResponse};
use crate::{NetError, TlsOptions};
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::Duration;
use zeroize::Zeroizing;

/// Redirects followed for one request.
const MAX_REDIRECTS: usize = 5;
/// How long one request may take: a large address book's answer is big.
const WAIT: Duration = Duration::from_secs(120);

/// A user name and password for a contacts server.
pub struct Login {
    pub username: String,
    pub password: Zeroizing<String>,
}

impl Login {
    pub fn new(username: impl Into<String>, password: &str) -> Self {
        Self {
            username: username.into(),
            password: Zeroizing::new(password.to_owned()),
        }
    }
}

/// Requests to one contacts server.
pub struct DavClient {
    login: Option<Login>,
    /// Where the login may go: the site of the address the person gave.
    site: String,
    /// Whether `start` was `https://`: then nothing is asked in the clear.
    secure: bool,
    options: TlsOptions,
    /// The Digest challenge answered, and how many requests answered it.
    digest: Mutex<Option<(DigestChallenge, u32)>>,
}

/// An answer, and the address that gave it (after redirects).
#[derive(Debug, Clone)]
pub struct DavAnswer {
    pub url: String,
    pub response: HttpsResponse,
}

impl DavClient {
    /// A client for the server at `start`. `login` goes only to `start`'s site.
    pub fn new(start: &str, login: Option<Login>, options: TlsOptions) -> Result<Self, NetError> {
        let host = host_of(start).ok_or_else(|| NetError::Connect(format!("not an address: {start}")))?;
        Ok(Self {
            login,
            site: site_of(&host),
            secure: start.starts_with("https://"),
            options,
            digest: Mutex::new(None),
        })
    }

    /// `method` on `url` with this XML `body` (empty for none), reading at
    /// most `limit` bytes of answer. Redirects are followed (at most 5). An
    /// `http://` address is refused, whether a redirect or something else the
    /// server said (where the books are) led there; a 401 that asks for Digest is answered once.
    pub async fn send(
        &self,
        method: &str,
        url: &str,
        depth: Option<&str>,
        body: &str,
        limit: usize,
    ) -> Result<DavAnswer, NetError> {
        let mut url = url.to_owned();
        if self.secure && !url.starts_with("https://") {
            return Err(NetError::Connect(
                "the server gave an address that is not secure (http://)".into(),
            ));
        }
        let (mut redirects, mut answered_digest) = (0, false);
        loop {
            let host = host_of(&url).ok_or_else(|| NetError::Connect(format!("not an address: {url}")))?;
            let login = self.login.as_ref().filter(|_| same_site(&host, &self.site));
            let mut headers: Vec<(&str, String)> = Vec::new();
            if let Some(depth) = depth {
                headers.push(("Depth", depth.to_owned()));
            }
            if !body.is_empty() {
                headers.push(("Content-Type", "application/xml; charset=utf-8".to_owned()));
            }
            if let Some(login) = login {
                // Digest signs the path as the request writes it.
                let path = https::encoded_path(path_of(&url));
                headers.push(("Authorization", self.authorization(login, method, &path)));
            }
            let pairs: Vec<(&str, &str)> = headers.iter().map(|(name, value)| (*name, value.as_str())).collect();
            let response = https::request(method, &url, &pairs, body.as_bytes(), limit, WAIT, &self.options).await?;

            if response.status == 401
                && login.is_some()
                && !answered_digest
                && let Some(challenge) = auth::digest_challenge(response.header_values("www-authenticate"))
            {
                let mut digest = self.digest.lock().expect("not poisoned");
                // A first Digest, or a nonce gone stale; a Digest refused
                // otherwise means the password is wrong.
                if digest.is_none() || challenge.stale {
                    *digest = Some((challenge, 0));
                    answered_digest = true;
                    continue;
                }
            }
            if matches!(response.status, 301 | 302 | 303 | 307 | 308)
                && let Some(location) = response.header("location")
            {
                redirects += 1;
                if redirects > MAX_REDIRECTS {
                    return Err(NetError::Connect(format!("{host} redirected too many times")));
                }
                let next = resolve(&url, location)
                    .ok_or_else(|| NetError::Connect(format!("{host} redirected to an address that is not one")))?;
                if !next.starts_with("https://") && url.starts_with("https://") {
                    return Err(NetError::Connect(format!(
                        "{host} redirected to an address that is not secure (http://)"
                    )));
                }
                url = next;
                continue;
            }
            return Ok(DavAnswer { url, response });
        }
    }

    fn authorization(&self, login: &Login, method: &str, path: &str) -> String {
        let mut digest = self.digest.lock().expect("not poisoned");
        match digest.as_mut() {
            Some((challenge, count)) => {
                *count += 1;
                challenge.answer(&login.username, &login.password, method, path, *count, &auth::cnonce())
            }
            None => auth::basic(&login.username, &login.password),
        }
    }
}

/// `https://host:port` of an address.
pub fn origin(url: &str) -> Option<&str> {
    let scheme_end = url.find("://")? + 3;
    let end = url[scheme_end..]
        .find(['/', '?', '#'])
        .map_or(url.len(), |at| scheme_end + at);
    (end > scheme_end).then(|| &url[..end])
}

/// The host of an address, in lower case, without its port.
pub fn host_of(url: &str) -> Option<String> {
    let authority = origin(url)?.split_once("://")?.1;
    let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let host = if authority.starts_with('[') {
        &authority[..=authority.find(']')?]
    } else {
        authority.split(':').next()?
    };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// The path (and query) of an address, `/` when it has none.
pub fn path_of(url: &str) -> &str {
    match origin(url) {
        Some(origin) if url.len() > origin.len() => &url[origin.len()..],
        _ => "/",
    }
}

/// `reference` (a full address, `//host/path`, `/path` or `relative`)
/// against the address `base`.
pub fn resolve(base: &str, reference: &str) -> Option<String> {
    let reference = reference.trim();
    if reference.starts_with("https://") || reference.starts_with("http://") {
        return origin(reference).map(|_| reference.to_owned());
    }
    let origin = origin(base)?;
    if let Some(rest) = reference.strip_prefix("//") {
        let scheme = &base[..base.find("://")?];
        return Some(format!("{scheme}://{rest}"));
    }
    if reference.starts_with('/') {
        return Some(format!("{origin}{reference}"));
    }
    let path = path_of(base);
    let path = path.split(['?', '#']).next().unwrap_or("/");
    let directory = &path[..=path.rfind('/').unwrap_or(0)];
    Some(format!("{origin}{directory}{reference}"))
}

/// The site a host belongs to, for where a password may go: its parent
/// domain (`contacts.icloud.com` → `icloud.com`), or the host itself when
/// it has only two labels, is an address, or its parent is a country's
/// public suffix (`example.co.uk` stays itself).
pub fn site_of(host: &str) -> String {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.starts_with('[') || host.parse::<IpAddr>().is_ok() {
        return host;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 3 {
        return host;
    }
    let (second, top) = (labels[labels.len() - 2], labels[labels.len() - 1]);
    let public_suffix = top.len() == 2
        && matches!(
            second,
            "co" | "com" | "net" | "org" | "ac" | "gov" | "edu" | "ne" | "or" | "go" | "gv" | "ltd" | "plc"
        );
    if labels.len() == 3 && public_suffix {
        return host;
    }
    labels[1..].join(".")
}

/// Whether `host` is `site` or under it.
pub fn same_site(host: &str, site: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host == site || host.ends_with(&format!(".{site}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_resolve_as_a_browser_would() {
        let base = "https://dav.example.org:8443/dav/addressbooks/lena/?x=1";
        assert_eq!(origin(base), Some("https://dav.example.org:8443"));
        assert_eq!(host_of(base).as_deref(), Some("dav.example.org"));
        assert_eq!(path_of(base), "/dav/addressbooks/lena/?x=1");
        assert_eq!(path_of("https://example.org"), "/");
        assert_eq!(
            resolve(base, "/dav/principals/lena/").as_deref(),
            Some("https://dav.example.org:8443/dav/principals/lena/")
        );
        assert_eq!(
            resolve(base, "contacts/").as_deref(),
            Some("https://dav.example.org:8443/dav/addressbooks/lena/contacts/")
        );
        assert_eq!(
            resolve(base, "https://p42-contacts.example.org/1/").as_deref(),
            Some("https://p42-contacts.example.org/1/")
        );
        assert_eq!(
            resolve(base, "//other.example.org/a").as_deref(),
            Some("https://other.example.org/a")
        );
        assert_eq!(host_of("https://[::1]:8443/x").as_deref(), Some("[::1]"));
        assert_eq!(host_of("https://user@Example.ORG/").as_deref(), Some("example.org"));
        assert_eq!(origin("not an address"), None);
    }

    #[test]
    fn a_password_stays_within_its_site() {
        assert_eq!(site_of("contacts.icloud.com"), "icloud.com");
        assert!(same_site("p42-contacts.icloud.com", &site_of("contacts.icloud.com")));
        assert!(same_site("sync.infomaniak.com", &site_of("sync.infomaniak.com")));
        assert!(same_site("d123.carddav.fastmail.com", &site_of("carddav.fastmail.com")));
        assert_eq!(site_of("posteo.de"), "posteo.de");
        assert!(!same_site("evil.de", &site_of("posteo.de")));
        assert!(!same_site("notposteo.de", &site_of("posteo.de")));
        assert_eq!(site_of("mail.co.uk"), "mail.co.uk", "a public suffix is no site");
        assert_eq!(site_of("dav.example.co.uk"), "example.co.uk");
        assert!(!same_site("evil.co.uk", &site_of("mail.co.uk")));
        assert_eq!(site_of("127.0.0.1"), "127.0.0.1");
        assert_eq!(site_of("localhost"), "localhost");
    }
}

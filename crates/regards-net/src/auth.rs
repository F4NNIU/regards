//! HTTP logins for contacts servers: Basic (RFC 7617), and Digest
//! (RFC 7616: MD5 or SHA-256, `auth` quality of protection) for servers
//! that ask for it, such as Baïkal by default.

/// A challenge from a `WWW-Authenticate: Digest …` header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigestChallenge {
    realm: String,
    nonce: String,
    opaque: Option<String>,
    algorithm: Algorithm,
    /// The server offered `qop=auth`; without it, the old RFC 2069 answer.
    qop_auth: bool,
    /// The nonce was known but has expired: answer again, the password is fine.
    pub stale: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Algorithm {
    Md5,
    Md5Sess,
    Sha256,
    Sha256Sess,
}

/// `Authorization: Basic …` for this login.
pub fn basic(username: &str, password: &str) -> String {
    format!("Basic {}", base64(format!("{username}:{password}").as_bytes()))
}

/// The best Digest challenge among a response's `WWW-Authenticate` values:
/// SHA-256 before MD5. `None` when the server asks for no Digest login, or
/// one Regards cannot answer (`auth-int` only, an unknown algorithm).
pub fn digest_challenge<'a>(values: impl IntoIterator<Item = &'a str>) -> Option<DigestChallenge> {
    let mut found: Vec<DigestChallenge> = values.into_iter().flat_map(challenges).collect();
    found.sort_by_key(|challenge| match challenge.algorithm {
        Algorithm::Sha256 | Algorithm::Sha256Sess => 0,
        Algorithm::Md5 | Algorithm::Md5Sess => 1,
    });
    found.into_iter().next()
}

/// The Digest challenges in one header value. A value may hold several
/// challenges (`Basic realm="a", Digest realm="a", nonce="…"`).
fn challenges(value: &str) -> Vec<DigestChallenge> {
    let mut found = Vec::new();
    let mut current: Option<Vec<(String, String)>> = None;
    for item in split_commas(value) {
        let item = item.trim();
        // A new challenge starts with its scheme: `Digest realm="x"`.
        let (scheme, rest) = match item.split_once(char::is_whitespace) {
            Some((scheme, rest)) if !scheme.contains('=') => (Some(scheme), rest.trim()),
            _ if !item.contains('=') && !item.is_empty() => (Some(item), ""),
            _ => (None, item),
        };
        if let Some(scheme) = scheme {
            if let Some(params) = current.take() {
                found.extend(challenge_of(&params));
            }
            current = scheme.eq_ignore_ascii_case("Digest").then(Vec::new);
        }
        if let (Some(params), Some((key, value))) = (current.as_mut(), rest.split_once('=')) {
            params.push((key.trim().to_ascii_lowercase(), unquote(value.trim())));
        }
    }
    if let Some(params) = current {
        found.extend(challenge_of(&params));
    }
    found
}

fn challenge_of(params: &[(String, String)]) -> Option<DigestChallenge> {
    let get = |name: &str| {
        params
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    };
    let algorithm = match get("algorithm")
        .unwrap_or_else(|| "MD5".into())
        .to_ascii_uppercase()
        .as_str()
    {
        "MD5" => Algorithm::Md5,
        "MD5-SESS" => Algorithm::Md5Sess,
        "SHA-256" => Algorithm::Sha256,
        "SHA-256-SESS" => Algorithm::Sha256Sess,
        _ => return None,
    };
    let qop = get("qop");
    let qop_auth = qop
        .as_deref()
        .is_some_and(|qop| qop.split(',').any(|kind| kind.trim().eq_ignore_ascii_case("auth")));
    if qop.is_some() && !qop_auth {
        return None;
    }
    Some(DigestChallenge {
        realm: get("realm").unwrap_or_default(),
        nonce: get("nonce")?,
        opaque: get("opaque"),
        algorithm,
        qop_auth,
        stale: get("stale").is_some_and(|stale| stale.eq_ignore_ascii_case("true")),
    })
}

/// Commas outside double quotes.
fn split_commas(text: &str) -> Vec<&str> {
    let (mut parts, mut quoted, mut escaped, mut start) = (Vec::new(), false, false, 0);
    for (at, c) in text.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ',' if !quoted => {
                parts.push(&text[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
}

fn unquote(value: &str) -> String {
    match value.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')) {
        Some(inner) => {
            let mut out = String::with_capacity(inner.len());
            let mut chars = inner.chars();
            while let Some(c) = chars.next() {
                if c == '\\' {
                    out.extend(chars.next());
                } else {
                    out.push(c);
                }
            }
            out
        }
        None => value.to_owned(),
    }
}

impl DigestChallenge {
    /// `Authorization: Digest …` for `method` on `uri` (the request's path),
    /// the `count`th request answering this nonce (from 1), with `cnonce`.
    pub fn answer(&self, username: &str, password: &str, method: &str, uri: &str, count: u32, cnonce: &str) -> String {
        let hash = |text: &str| match self.algorithm {
            Algorithm::Md5 | Algorithm::Md5Sess => md5_hex(text.as_bytes()),
            Algorithm::Sha256 | Algorithm::Sha256Sess => sha256_hex(text.as_bytes()),
        };
        let mut ha1 = hash(&format!("{username}:{}:{password}", self.realm));
        if matches!(self.algorithm, Algorithm::Md5Sess | Algorithm::Sha256Sess) {
            ha1 = hash(&format!("{ha1}:{}:{cnonce}", self.nonce));
        }
        let ha2 = hash(&format!("{method}:{uri}"));
        let nc = format!("{count:08x}");
        let response = if self.qop_auth {
            hash(&format!("{ha1}:{}:{nc}:{cnonce}:auth:{ha2}", self.nonce))
        } else {
            hash(&format!("{ha1}:{}:{ha2}", self.nonce))
        };
        let algorithm = match self.algorithm {
            Algorithm::Md5 => "MD5",
            Algorithm::Md5Sess => "MD5-sess",
            Algorithm::Sha256 => "SHA-256",
            Algorithm::Sha256Sess => "SHA-256-sess",
        };
        let quoted = |value: &str| value.replace('\\', "\\\\").replace('"', "\\\"");
        let mut header = format!(
            "Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{}\", algorithm={algorithm}, response=\"{response}\"",
            quoted(username),
            quoted(&self.realm),
            quoted(&self.nonce),
            quoted(uri)
        );
        if self.qop_auth {
            header.push_str(&format!(", qop=auth, nc={nc}, cnonce=\"{cnonce}\""));
        }
        if let Some(opaque) = &self.opaque {
            header.push_str(&format!(", opaque=\"{}\"", quoted(opaque)));
        }
        header
    }
}

/// A fresh client nonce: 16 random bytes in hex.
pub fn cnonce() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the system's random source works");
    hex(&bytes)
}

fn md5_hex(bytes: &[u8]) -> String {
    use md5::Digest;
    hex(&md5::Md5::digest(bytes))
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    hex(&sha2::Sha256::digest(bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Standard base64 with padding (RFC 4648 §4).
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for (index, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            out.push(if index <= chunk.len() {
                ALPHABET[(n >> shift) as usize & 63] as char
            } else {
                '='
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_is_the_login_in_base64() {
        // RFC 7617 §2's example.
        assert_eq!(basic("Aladdin", "open sesame"), "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ==");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
    }

    #[test]
    fn digest_answers_as_rfc_7616_says() {
        // RFC 7616 §3.9.1: the same request with MD5 and with SHA-256.
        let header = "Digest realm=\"http-auth@example.org\", qop=\"auth, auth-int\", algorithm=SHA-256, \
nonce=\"7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v\", opaque=\"FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS\", \
Digest realm=\"http-auth@example.org\", qop=\"auth, auth-int\", algorithm=MD5, \
nonce=\"7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v\", opaque=\"FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS\"";
        let sha256 = digest_challenge([header]).unwrap();
        assert_eq!(sha256.algorithm, Algorithm::Sha256, "SHA-256 is preferred");
        let answer = sha256.answer(
            "Mufasa",
            "Circle of Life",
            "GET",
            "/dir/index.html",
            1,
            "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ",
        );
        assert!(
            answer.contains("response=\"753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1\""),
            "{answer}"
        );
        assert!(answer.contains("qop=auth, nc=00000001, cnonce=\"f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ\""));
        assert!(answer.contains("opaque=\"FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS\""));

        let md5 = challenges(header)
            .into_iter()
            .find(|c| c.algorithm == Algorithm::Md5)
            .unwrap();
        let answer = md5.answer(
            "Mufasa",
            "Circle of Life",
            "GET",
            "/dir/index.html",
            1,
            "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ",
        );
        assert!(
            answer.contains("response=\"8ca523f5e9506fed4657c9700eebdbec\""),
            "{answer}"
        );
    }

    #[test]
    fn the_old_digest_without_quality_of_protection() {
        // RFC 2617 §3.5's server, answered as RFC 2069 did (no qop): what
        // some old servers still ask for.
        let challenge =
            digest_challenge(["Digest realm=\"testrealm@host.com\", nonce=\"dcd98b7102dd2f0e8b11d0f600bfb0c093\""])
                .unwrap();
        let answer = challenge.answer("Mufasa", "Circle Of Life", "GET", "/dir/index.html", 1, "x");
        assert!(
            answer.contains("response=\"670fd8c2df070c60b045671b8b24ff02\""),
            "{answer}"
        );
        assert!(!answer.contains("qop="));
    }

    #[test]
    fn challenges_regards_cannot_answer_and_other_schemes() {
        assert_eq!(digest_challenge(["Basic realm=\"x\""]), None);
        assert_eq!(
            digest_challenge(["Digest realm=\"x\", nonce=\"n\", qop=\"auth-int\""]),
            None
        );
        assert_eq!(
            digest_challenge(["Digest realm=\"x\", nonce=\"n\", algorithm=SHA-512-256"]),
            None
        );
        assert_eq!(digest_challenge(["Digest realm=\"x\""]), None, "no nonce");
        let mixed = digest_challenge(["Basic realm=\"a, b\"", "Digest realm=\"a\", nonce=\"n\", stale=TRUE"]).unwrap();
        assert!(mixed.stale);
        assert_eq!(mixed.realm, "a");
        assert_eq!(cnonce().len(), 32);
        assert_ne!(cnonce(), cnonce());
    }
}

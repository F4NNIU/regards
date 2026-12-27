//! A fake TLS IMAP server with a throwaway CA, shared by the `regards-imap`
//! and `regards-daemon` tests (included with `#[path]`).
#![allow(dead_code)]

use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose,
};
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::{Arc, Mutex, OnceLock};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::crypto::ring;
use tokio_rustls::rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};

/// The password the fake server accepts unless a test says otherwise: made up
/// anew on each run, with a space in it so that it has to be quoted.
pub fn right_password() -> &'static str {
    static MADE_UP: OnceLock<String> = OnceLock::new();
    MADE_UP.get_or_init(|| {
        let part = || RandomState::new().hash_one(());
        format!("{:016x} {:016x}", part(), part())
    })
}

/// A CA and a server certificate it issued.
pub struct Pki {
    pub ca_pem: String,
    server: Arc<ServerConfig>,
}

/// A fresh CA and a server certificate for `names`.
pub fn pki(names: &[&str]) -> Pki {
    let ca_key = KeyPair::generate().unwrap();
    let mut ca = CertificateParams::new(Vec::<String>::new()).unwrap();
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    ca.distinguished_name.push(DnType::CommonName, "Regards Test CA");
    let ca_cert = ca.self_signed(&ca_key).unwrap();
    let issuer = Issuer::from_params(&ca, &ca_key);

    let leaf_key = KeyPair::generate().unwrap();
    let mut leaf = CertificateParams::new(names.iter().map(|n| n.to_string()).collect::<Vec<_>>()).unwrap();
    leaf.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let leaf_cert = leaf.signed_by(&leaf_key, &issuer).unwrap();

    let server = ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![leaf_cert.der().clone()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der())),
        )
        .unwrap();
    Pki {
        ca_pem: ca_cert.pem(),
        server: Arc::new(server),
    }
}

/// A Dovecot-like folder list: SPECIAL-USE on some folders, a non-ASCII name in
/// modified UTF-7, and an unselectable parent.
pub const DEFAULT_LIST: &str = concat!(
    r#"* LIST (\HasNoChildren) "/" INBOX"#,
    "\r\n",
    r#"* LIST (\HasNoChildren \Sent) "/" Sent"#,
    "\r\n",
    r#"* LIST (\HasNoChildren \Drafts) "/" Drafts"#,
    "\r\n",
    r#"* LIST (\HasNoChildren \Trash) "/" Trash"#,
    "\r\n",
    r#"* LIST (\HasNoChildren) "/" Spam"#,
    "\r\n",
    r#"* LIST (\Noselect \HasChildren) "/" Projects"#,
    "\r\n",
    r#"* LIST (\HasNoChildren) "/" "Projects/R&AOk-sum&AOk-""#,
    "\r\n",
);

/// How the fake server behaves.
#[derive(Clone, Copy)]
pub struct Script {
    pub greeting: &'static str,
    /// The only password LOGIN accepts.
    pub password: &'static str,
    /// The only user name LOGIN accepts; any, when `None`.
    pub username: Option<&'static str>,
    /// Untagged lines sent in reply to LIST.
    pub list: &'static str,
    /// Answer the first command with this verb ("LIST", "SELECT", "UID", ...) with
    /// these bytes instead, `{tag}` replaced by its tag, then hang up.
    pub hostile: Option<(&'static str, &'static [u8])>,
    /// Untagged lines sent before the tagged OK of UID and FETCH commands:
    /// for example `* 1 EXISTS`, mail that comes in while the client works.
    pub meanwhile: &'static str,
    /// Untagged lines sent in reply to IDLE before `+ idling`.
    pub before_idling: &'static str,
    /// Folders that change: LIST answers from them instead of `list`, and
    /// CREATE, SUBSCRIBE and APPEND are taken.
    pub folders: Option<&'static Folders>,
}

impl Script {
    pub const fn new(password: &'static str) -> Self {
        Self {
            greeting: "* OK ready\r\n",
            password,
            username: None,
            list: DEFAULT_LIST,
            hostile: None,
            meanwhile: "",
            before_idling: "",
            folders: None,
        }
    }
}

/// What each finished connection sent as its password (`None`: no LOGIN, for
/// example after a TLS failure), in order.
pub struct Logins(mpsc::UnboundedReceiver<Option<String>>);

impl Logins {
    pub async fn next(&mut self) -> Option<String> {
        self.0.recv().await.expect("the fake server is gone")
    }
}

/// [`serve`] with the default folders.
pub async fn fake_server(pki: &Pki, greeting: &'static str, password: &'static str) -> (u16, Logins) {
    serve(
        pki,
        Script {
            greeting,
            ..Script::new(password)
        },
    )
    .await
}

/// Serve connections on 127.0.0.1 following `script`, until the test ends.
pub async fn serve(pki: &Pki, script: Script) -> (u16, Logins) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let acceptor = TlsAcceptor::from(Arc::clone(&pki.server));
    let (sent, received) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            let sent = sent.clone();
            tokio::spawn(async move {
                let given = match acceptor.accept(tcp).await {
                    Ok(tls) => session(tls, script).await,
                    Err(_) => None,
                };
                let _ = sent.send(given);
            });
        }
    });
    (port, Logins(received))
}

async fn session<S>(tls: S, script: Script) -> Option<String>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let (read, mut write) = tokio::io::split(tls);
    let mut read = BufReader::new(read);
    let mut given = None;
    if write.write_all(script.greeting.as_bytes()).await.is_err() {
        return given;
    }
    while let Some(command) = read_command(&mut read, &mut write).await {
        let args = parse_words(&command);
        let tag = args[0].clone();
        let verb = args.get(1).map(|v| v.to_ascii_uppercase());
        if let Some((_, bytes)) = script.hostile.filter(|(on, _)| verb.as_deref() == Some(*on)) {
            let reply = replace_tag(bytes, tag.as_bytes());
            let _ = write.write_all(&reply).await;
            break;
        }
        let reply = match verb.as_deref() {
            Some("CAPABILITY") => {
                format!("* CAPABILITY IMAP4rev1 AUTH=PLAIN AUTH=XOAUTH2 SASL-IR\r\n{tag} OK done\r\n")
            }
            // OAuth: the token is the script's password.
            Some("AUTHENTICATE") if args.get(2).is_some_and(|m| m.eq_ignore_ascii_case("XOAUTH2")) => {
                let initial = match args.get(3) {
                    Some(initial) => initial.clone(),
                    None => {
                        if write.write_all(b"+ \r\n").await.is_err() {
                            break;
                        }
                        match read_command(&mut read, &mut write).await {
                            Some(line) => String::from_utf8_lossy(&line).trim().to_owned(),
                            None => break,
                        }
                    }
                };
                let sasl = regards_core::encoding::base64_decode(&initial).unwrap_or_default();
                let sasl = String::from_utf8_lossy(&sasl).into_owned();
                let token = sasl
                    .split('\u{1}')
                    .find_map(|part| part.strip_prefix("auth=Bearer "))
                    .unwrap_or_default()
                    .to_owned();
                given = Some(token.clone());
                if token == script.password && sasl.starts_with("user=") {
                    format!("{tag} OK [CAPABILITY IMAP4rev1 IDLE MOVE UIDPLUS SPECIAL-USE] Logged in\r\n")
                } else {
                    // XOAUTH2 errors come as a challenge the client answers with an empty line.
                    let error = regards_core::encoding::base64(br#"{"status":"401","schemes":"Bearer"}"#);
                    if write.write_all(format!("+ {error}\r\n").as_bytes()).await.is_err() {
                        break;
                    }
                    if read_command(&mut read, &mut write).await.is_none() {
                        break;
                    }
                    format!("{tag} NO [AUTHENTICATIONFAILED] Invalid credentials\r\n")
                }
            }
            Some("LOGIN") => {
                let attempt = args.get(3).cloned().unwrap_or_default();
                let ok = attempt == script.password
                    && script
                        .username
                        .is_none_or(|name| args.get(2).is_some_and(|given| given == name));
                given = Some(attempt);
                if ok {
                    format!("{tag} OK [CAPABILITY IMAP4rev1 IDLE MOVE UIDPLUS SPECIAL-USE] Logged in\r\n")
                } else {
                    format!("{tag} NO [AUTHENTICATIONFAILED] Authentication failed.\r\n")
                }
            }
            Some("LIST") => match script.folders {
                Some(folders) => format!("{}{tag} OK List completed\r\n", folders.list()),
                None => format!("{}{tag} OK List completed\r\n", script.list),
            },
            Some(verb @ ("CREATE" | "SUBSCRIBE" | "APPEND")) if script.folders.is_some() => {
                let folder = args.get(2).cloned().unwrap_or_default();
                script.folders.unwrap().answer(&tag, verb, &folder)
            }
            Some("SELECT")
                if script
                    .folders
                    .is_some_and(|folders| args.get(2).is_some_and(|name| folders.is_closed(name))) =>
            {
                format!("{tag} NO [NOPERM] Permission denied\r\n")
            }
            // Every mailbox is empty: enough for a sync to run its course.
            Some("SELECT" | "EXAMINE") => format!(
                "* 0 EXISTS\r\n* OK [UIDVALIDITY 1] UIDs valid\r\n* OK [UIDNEXT 1] Predicted next UID\r\n\
                 {tag} OK [READ-WRITE] Select completed\r\n"
            ),
            Some("UID") => match args.get(2).map(|v| v.to_ascii_uppercase()).as_deref() {
                Some("SEARCH") => format!("* SEARCH\r\n{}{tag} OK Search completed\r\n", script.meanwhile),
                _ => format!("{}{tag} OK Done\r\n", script.meanwhile),
            },
            Some("FETCH") => format!("{}{tag} OK Fetch completed\r\n", script.meanwhile),
            // Nothing ever changes here: wait for DONE, then complete.
            Some("IDLE") => {
                let accepted = format!("{}+ idling\r\n", script.before_idling);
                if write.write_all(accepted.as_bytes()).await.is_err() {
                    break;
                }
                if read_command(&mut read, &mut write).await.is_none() {
                    break;
                }
                format!("{tag} OK Idle completed\r\n")
            }
            Some("LOGOUT") => {
                let _ = write
                    .write_all(format!("* BYE Logging out\r\n{tag} OK Logout completed\r\n").as_bytes())
                    .await;
                break;
            }
            _ => format!("{tag} BAD unexpected\r\n"),
        };
        if write.write_all(reply.as_bytes()).await.is_err() {
            break;
        }
    }
    given
}

/// `bytes` with every `{tag}` replaced by `tag`.
fn replace_tag(bytes: &[u8], tag: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(b"{tag}") {
            out.extend_from_slice(tag);
            i += 5;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

/// Read one command line, following `{n}` literals (sending a continuation for synchronising ones).
async fn read_command<R, W>(read: &mut BufReader<R>, write: &mut W) -> Option<Vec<u8>>
where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    let mut command = Vec::new();
    loop {
        let mut line = Vec::new();
        if read.read_until(b'\n', &mut line).await.ok()? == 0 {
            return None;
        }
        command.extend_from_slice(&line);
        let trimmed = line.strip_suffix(b"\r\n").unwrap_or(&line);
        let Some(open) = trimmed
            .ends_with(b"}")
            .then(|| trimmed.iter().rposition(|&b| b == b'{'))
            .flatten()
        else {
            return Some(command);
        };
        let spec = std::str::from_utf8(&trimmed[open + 1..trimmed.len() - 1]).ok()?;
        let (count, sync) = match spec.strip_suffix('+') {
            Some(count) => (count, false),
            None => (spec, true),
        };
        if sync {
            write.write_all(b"+ go ahead\r\n").await.ok()?;
        }
        let mut literal = vec![0; count.parse().ok()?];
        read.read_exact(&mut literal).await.ok()?;
        command.extend_from_slice(&literal);
    }
}

/// Split an IMAP command into atoms, quoted strings and literals, unescaped.
fn parse_words(command: &[u8]) -> Vec<String> {
    let mut words = Vec::new();
    let mut i = 0;
    while i < command.len() {
        match command[i] {
            b' ' | b'\r' | b'\n' => i += 1,
            b'"' => {
                let mut word = Vec::new();
                i += 1;
                while i < command.len() && command[i] != b'"' {
                    if command[i] == b'\\' {
                        i += 1;
                    }
                    word.push(command[i]);
                    i += 1;
                }
                i += 1;
                words.push(String::from_utf8_lossy(&word).into_owned());
            }
            b'{' => {
                let close = i + command[i..].iter().position(|&b| b == b'}').unwrap();
                let count: usize = std::str::from_utf8(&command[i + 1..close])
                    .unwrap()
                    .trim_end_matches('+')
                    .parse()
                    .unwrap();
                let start = close + 3; // "}\r\n"
                words.push(String::from_utf8_lossy(&command[start..start + count]).into_owned());
                i = start + count;
            }
            _ => {
                let end = i + command[i..]
                    .iter()
                    .position(|&b| b == b' ' || b == b'\r')
                    .unwrap_or(command.len() - i);
                words.push(String::from_utf8_lossy(&command[i..end]).into_owned());
                i = end;
            }
        }
    }
    words
}

/// A server's folders as a test changes them: each listed with its LIST
/// attributes (`(\HasNoChildren \Sent) "/" Sent`). CREATE adds one unless its
/// name is refused; APPEND is taken unless appends are refused; every CREATE,
/// SUBSCRIBE and APPEND is noted with its folder.
pub struct Folders {
    listed: Mutex<Vec<String>>,
    refused: Mutex<Vec<String>>,
    refused_appends: Mutex<Option<&'static str>>,
    closed: Mutex<Vec<String>>,
    noted: Mutex<Vec<String>>,
}

impl Folders {
    /// Folders for the length of the test, with these LIST lines (without `* LIST `).
    pub fn leak(listed: &[&str]) -> &'static Self {
        Box::leak(Box::new(Self {
            listed: Mutex::new(listed.iter().map(|line| (*line).to_owned()).collect()),
            refused: Mutex::new(Vec::new()),
            refused_appends: Mutex::new(None),
            closed: Mutex::new(Vec::new()),
            noted: Mutex::new(Vec::new()),
        }))
    }

    /// CREATE of these names answers NO from now on; the others are made.
    pub fn refuse(&self, names: &[&str]) {
        *self.refused.lock().unwrap() = names.iter().map(|name| (*name).to_owned()).collect();
    }

    /// Every APPEND answers this from now on (`"NO [OVERQUOTA] Full"`), or is
    /// taken again (`None`).
    pub fn refuse_appends(&self, answer: Option<&'static str>) {
        *self.refused_appends.lock().unwrap() = answer;
    }

    /// SELECT of these names answers NO from now on.
    pub fn close(&self, names: &[&str]) {
        *self.closed.lock().unwrap() = names.iter().map(|name| (*name).to_owned()).collect();
    }

    fn is_closed(&self, name: &str) -> bool {
        self.closed.lock().unwrap().iter().any(|closed| closed == name)
    }

    /// Every CREATE, SUBSCRIBE and APPEND so far, as `"CREATE Sent"`.
    pub fn noted(&self) -> Vec<String> {
        self.noted.lock().unwrap().clone()
    }

    fn list(&self) -> String {
        self.listed
            .lock()
            .unwrap()
            .iter()
            .map(|line| format!("* LIST {line}\r\n"))
            .collect()
    }

    /// The tagged answer to `verb` on `folder`.
    fn answer(&self, tag: &str, verb: &str, folder: &str) -> String {
        self.noted.lock().unwrap().push(format!("{verb} {folder}"));
        match verb {
            "CREATE" if self.refused.lock().unwrap().iter().any(|name| name == folder) => {
                format!("{tag} NO [NOPERM] Permission denied\r\n")
            }
            "CREATE" => {
                self.listed
                    .lock()
                    .unwrap()
                    .push(format!(r#"(\HasNoChildren) "/" "{folder}""#));
                format!("{tag} OK Create completed\r\n")
            }
            "APPEND" if self.refused_appends.lock().unwrap().is_some() => {
                format!("{tag} {}\r\n", self.refused_appends.lock().unwrap().unwrap())
            }
            _ => format!("{tag} OK {verb} completed\r\n"),
        }
    }
}

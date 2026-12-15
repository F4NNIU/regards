//! A small command/response layer over imap-next's client state machine.

use crate::ImapError;
use crate::quirks::{NormalizedClient, ServerQuirks};
use imap_next::client::{Client, Event, Options};
use imap_next::stream::{Error as StreamError, Stream};
use imap_types::auth::{AuthMechanism, AuthenticateData};
use imap_types::command::{Command, CommandBody};
use imap_types::core::{Tag, TagGenerator};
use imap_types::response::{Data, Greeting, Status, StatusBody, StatusKind, Tagged};
use imap_types::secret::Secret;
use regards_net::connlog::Conversation;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::future::Future;
use std::time::Duration;

/// How long the server may stay silent before the connection is considered
/// stuck: waiting for its greeting or a sign-in, and between two responses
/// to a command. A long answer that keeps coming is not cut off by it, such
/// as the headers of a large folder's first sync on a slow server (#387).
const COMMAND_TIMEOUT: Duration = Duration::from_secs(120);

/// How long one command may take in all, however steadily its answer comes.
const COMMAND_LIMIT: Duration = Duration::from_secs(30 * 60);

/// Everything the server sent for one command.
pub(crate) struct Reply {
    pub data: Vec<Data<'static>>,
    /// Untagged `OK`/`NO` lines, which carry codes such as UIDVALIDITY.
    pub untagged: Vec<StatusBody<'static>>,
    pub done: StatusBody<'static>,
    /// Responses that could not be parsed and were skipped (see [`Conn::run_skipping`]).
    pub skipped: usize,
}

pub(crate) struct Conn {
    stream: Stream,
    client: NormalizedClient,
    tags: TagGenerator,
    /// The connection log: command names and statuses, never data (mail,
    /// folder names, searches) nor what a sign-in sends.
    log: Conversation,
    /// How many messages the selected mailbox holds, as the server last said.
    exists: Option<u32>,
    /// The server reported a change to the selected mailbox in reply to some
    /// other command, for example mail that came in during a sync. IDLE only
    /// reports what changes after it starts, so the next IDLE ends at once.
    changed: bool,
    /// How long the server may stay silent within a command's answer
    /// ([`COMMAND_TIMEOUT`]; shorter in tests).
    quiet: Duration,
}

impl Conn {
    /// Wrap a stream connected to `host` and wait for the server greeting.
    pub(crate) async fn open(mut stream: Stream, host: &str) -> Result<(Self, Greeting<'static>), ImapError> {
        let log = Conversation::new("imap", host);
        let mut client = NormalizedClient::new(Client::new(Options::default()), ServerQuirks::for_host(host));
        let greeting = tokio::time::timeout(COMMAND_TIMEOUT, async {
            loop {
                match stream.next(&mut client).await {
                    Ok(Event::GreetingReceived { greeting }) => return Ok(greeting),
                    Ok(_) => {}
                    // Something other than an IMAP greeting: probably the wrong port or service.
                    Err(StreamError::State(_)) => return Err(ImapError::NotImap("unexpected greeting".into())),
                    Err(error) => return Err(stream_error(error)),
                }
            }
        })
        .await
        .map_err(|_| ImapError::Timeout("waiting for the server greeting"))??;
        let kind = match greeting.kind {
            imap_types::response::GreetingKind::Ok => "OK",
            imap_types::response::GreetingKind::PreAuth => "PREAUTH",
            imap_types::response::GreetingKind::Bye => "BYE",
        };
        log.server(&format!(
            "* {kind}{} {}",
            code_of(greeting.code.as_ref()),
            greeting.text.inner()
        ));
        Ok((
            Self {
                stream,
                client,
                tags: TagGenerator::new(),
                log,
                exists: None,
                changed: false,
                quiet: COMMAND_TIMEOUT,
            },
            greeting,
        ))
    }

    /// Send one command and collect everything up to its tagged completion.
    /// A malformed response fails the command.
    pub(crate) async fn run(&mut self, body: CommandBody<'static>) -> Result<Reply, ImapError> {
        self.run_with(body, false).await
    }

    /// Like [`Conn::run`], but a malformed response is skipped and counted
    /// instead of failing the command, so one unreadable message does not stop
    /// a sync (spike 07 §7).
    pub(crate) async fn run_skipping(&mut self, body: CommandBody<'static>) -> Result<Reply, ImapError> {
        self.run_with(body, true).await
    }

    /// AUTHENTICATE XOAUTH2 with `sasl` (sent at once with SASL-IR, else
    /// when asked). A failed sign-in comes as a challenge carrying the
    /// error, answered with nothing to end it (RFC 7628 §3.2.3).
    pub(crate) async fn authenticate_xoauth2(
        &mut self,
        sasl: Vec<u8>,
        initial: bool,
    ) -> Result<StatusBody<'static>, ImapError> {
        let tag = self.tags.generate();
        self.log
            .client(&format!("{} AUTHENTICATE XOAUTH2 [redacted]", tag.inner()));
        let initial_response = initial.then(|| Secret::new(Cow::Owned(sasl.clone())));
        self.client.inner_mut().enqueue_command(Command {
            tag: tag.clone(),
            body: CommandBody::Authenticate {
                mechanism: AuthMechanism::XOAuth2,
                initial_response,
            },
        });
        let mut sent = initial;
        let exchange = async {
            loop {
                match self.stream.next(&mut self.client).await.map_err(stream_error)? {
                    Event::AuthenticateContinuationRequestReceived { .. } => {
                        self.log.server("+ [redacted]");
                        self.log.client("[redacted]");
                        let data = if sent { Vec::new() } else { sasl.clone() };
                        sent = true;
                        let _ = self
                            .client
                            .inner_mut()
                            .set_authenticate_data(AuthenticateData::Continue(Secret::new(Cow::Owned(data))));
                    }
                    Event::AuthenticateStatusReceived {
                        status: Status::Tagged(Tagged { tag: done_tag, body }),
                        ..
                    } if done_tag == tag => {
                        self.log.server(&format!("{} {}", done_tag.inner(), described(&body)));
                        return Ok(body);
                    }
                    Event::AuthenticateStatusReceived { status, .. } => {
                        return Err(ImapError::Protocol(format!("unexpected answer to sign-in: {status:?}")));
                    }
                    _ => {}
                }
            }
        };
        tokio::time::timeout(COMMAND_TIMEOUT, exchange)
            .await
            .map_err(|_| ImapError::Timeout("AUTHENTICATE"))?
    }

    async fn run_with(&mut self, body: CommandBody<'static>, skip_malformed: bool) -> Result<Reply, ImapError> {
        let tag = self.tags.generate();
        let name = body.name();
        // The name only: no folder, search, flag or password.
        self.log.client(&format!(
            "{} {name}{}",
            tag.inner(),
            if name == "LOGIN" { " [redacted]" } else { "" }
        ));
        // A (re)selected mailbox starts afresh: its reply says what it holds.
        let selecting = matches!(name, "SELECT" | "EXAMINE");
        if selecting {
            self.exists = None;
            self.changed = false;
        }
        self.client
            .inner_mut()
            .enqueue_command(Command { tag: tag.clone(), body });
        let reply = tokio::time::timeout(COMMAND_LIMIT, self.finish(&tag, skip_malformed, selecting, name))
            .await
            .map_err(|_| ImapError::Timeout(name))
            .and_then(|done| done);
        if let Err(error) = &reply {
            self.log.note(&error.to_string());
        }
        reply
    }

    /// `selecting`: the command is SELECT or EXAMINE, whose reply describes
    /// the mailbox rather than changes to it. `what` names it in a timeout.
    async fn finish(
        &mut self,
        tag: &Tag<'static>,
        skip_malformed: bool,
        selecting: bool,
        what: &'static str,
    ) -> Result<Reply, ImapError> {
        let (mut data, mut untagged, mut skipped) = (Vec::new(), Vec::new(), 0);
        // What came, counted by kind: never its content.
        let mut kinds: BTreeMap<&'static str, usize> = BTreeMap::new();
        let quiet = self.quiet;
        loop {
            // Each response starts the wait again: an answer still coming is
            // slow, not stuck. Dropping an unfinished `next()` is safe (see `idle`).
            let next = tokio::time::timeout(quiet, self.stream.next(&mut self.client))
                .await
                .map_err(|_| ImapError::Timeout(what))?;
            let event = match next {
                Ok(event) => event,
                Err(StreamError::State(_)) if skip_malformed => {
                    skipped += 1;
                    continue;
                }
                Err(error) => return Err(stream_error(error)),
            };
            match event {
                Event::DataReceived { data: item } => {
                    *kinds.entry(data_kind(&item)).or_default() += 1;
                    self.track(&item, selecting);
                    data.push(item);
                }
                Event::StatusReceived {
                    status: Status::Untagged(body),
                } => {
                    self.log.server(&format!("* {}", described(&body)));
                    untagged.push(body);
                }
                Event::StatusReceived {
                    status: Status::Tagged(Tagged { tag: done_tag, body }),
                } if &done_tag == tag => {
                    if !kinds.is_empty() {
                        let counted: Vec<String> = kinds.iter().map(|(kind, n)| format!("{n} {kind}")).collect();
                        self.log.server(&format!("* {}", counted.join(", ")));
                    }
                    if skipped > 0 {
                        self.log
                            .note(&format!("{skipped} responses could not be read and were skipped"));
                    }
                    self.log.server(&format!("{} {}", done_tag.inner(), described(&body)));
                    return Ok(Reply {
                        data,
                        untagged,
                        done: body,
                        skipped,
                    });
                }
                // BYE precedes the tagged OK of LOGOUT; otherwise the stream closes next.
                Event::StatusReceived {
                    status: Status::Bye(bye),
                } => {
                    self.log.server(&format!("* BYE {}", bye.text.inner()));
                }
                Event::CommandRejected { command, status, .. } if &command.tag == tag => {
                    return Err(ImapError::Protocol(format!(
                        "the server rejected the command: {status:?}"
                    )));
                }
                _ => {}
            }
        }
    }

    /// Follow what the server says about the selected mailbox. In reply to
    /// SELECT or EXAMINE it describes the mailbox; anywhere else it is news.
    fn track(&mut self, data: &Data<'_>, selecting: bool) {
        match data {
            Data::Exists(count) => {
                // Some servers repeat the count unasked: only a new one is news.
                if !selecting && self.exists != Some(*count) {
                    self.changed = true;
                }
                self.exists = Some(*count);
            }
            Data::Expunge(_) if !selecting => {
                self.exists = self.exists.map(|count| count.saturating_sub(1));
                self.changed = true;
            }
            Data::Vanished { earlier: false, .. } if !selecting => {
                self.exists = None;
                self.changed = true;
            }
            _ => {}
        }
    }
}

/// Why an IDLE ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdleEnd {
    /// The server reported new, changed or removed messages.
    Changed,
    /// The time limit passed without changes; IDLE again to keep the session alive.
    Timeout,
    /// The caller asked to stop.
    Stopped,
}

impl Conn {
    /// Wait in IDLE (RFC 2177) until the server reports a change, `max`
    /// passes, or `stop` completes; then end IDLE cleanly. A change reported
    /// in reply to an earlier command ends it at once, without idling.
    pub(crate) async fn idle(&mut self, max: Duration, stop: impl Future<Output = ()>) -> Result<IdleEnd, ImapError> {
        if std::mem::take(&mut self.changed) {
            self.log.note("changes came in meanwhile: no IDLE");
            return Ok(IdleEnd::Changed);
        }
        let tag = self.tags.generate();
        self.log.client(&format!("{} IDLE", tag.inner()));
        self.client.inner_mut().enqueue_command(Command {
            tag: tag.clone(),
            body: CommandBody::Idle,
        });
        let early = tokio::time::timeout(COMMAND_TIMEOUT, async {
            let mut early = false;
            loop {
                match self.stream.next(&mut self.client).await.map_err(stream_error)? {
                    Event::IdleAccepted { .. } => {
                        self.log.server("+ idling");
                        return Ok(early);
                    }
                    Event::IdleRejected { status, .. } => {
                        return Err(ImapError::Protocol(format!("the server refused IDLE: {status:?}")));
                    }
                    // A server may first send what changed since the last command.
                    Event::DataReceived { data } if is_change(&data) => {
                        self.log.server(&format!("* {}", data_kind(&data)));
                        self.track(&data, false);
                        early = true;
                    }
                    _ => {}
                }
            }
        })
        .await
        .map_err(|_| ImapError::Timeout("starting IDLE"))??;

        tokio::pin!(stop);
        let deadline = tokio::time::sleep(max);
        tokio::pin!(deadline);
        let end = if early {
            IdleEnd::Changed
        } else {
            loop {
                // Dropping an in-flight `next()` is safe: imap-next keeps its state
                // in `client` (verified in spike 07, "IDLE cancel").
                tokio::select! {
                    event = self.stream.next(&mut self.client) => match event.map_err(stream_error)? {
                        Event::DataReceived { data } if is_change(&data) => {
                            self.log.server(&format!("* {}", data_kind(&data)));
                            self.track(&data, false);
                            break IdleEnd::Changed;
                        }
                        Event::StatusReceived { status: Status::Bye(_) } => {
                            return Err(ImapError::Protocol("the server ended the connection".into()));
                        }
                        _ => {}
                    },
                    () = &mut deadline => break IdleEnd::Timeout,
                    () = &mut stop => break IdleEnd::Stopped,
                }
            }
        };
        // What ended this IDLE is reported now; what comes with its end is news.
        self.changed = false;
        self.log.client("DONE");
        self.client.inner_mut().set_idle_done();
        let reply = tokio::time::timeout(COMMAND_LIMIT, self.finish(&tag, false, false, "ending IDLE"))
            .await
            .map_err(|_| ImapError::Timeout("ending IDLE"))??;
        if reply.done.kind != StatusKind::Ok {
            return Err(ImapError::Protocol("IDLE did not end cleanly".into()));
        }
        Ok(end)
    }
}

/// "OK [UidValidity] Completed": the status, its code's name and the
/// server's text (masked by the log).
fn described(body: &StatusBody<'_>) -> String {
    let kind = match body.kind {
        StatusKind::Ok => "OK",
        StatusKind::No => "NO",
        StatusKind::Bad => "BAD",
    };
    format!("{kind}{} {}", code_of(body.code.as_ref()), body.text.inner())
}

/// " [Name]", the response code's name only: its data can be long.
fn code_of(code: Option<&imap_types::response::Code<'_>>) -> String {
    let Some(code) = code else { return String::new() };
    let debug = format!("{code:?}");
    let name: String = debug.chars().take_while(|c| c.is_alphanumeric()).collect();
    format!(" [{name}]")
}

/// What a response is, for the connection log, without looking inside it.
fn data_kind(data: &Data<'_>) -> &'static str {
    match data {
        Data::Capability(..) => "CAPABILITY",
        Data::List { .. } => "LIST",
        Data::Lsub { .. } => "LSUB",
        Data::Status { .. } => "STATUS",
        Data::Search(..) => "SEARCH",
        Data::Sort(..) => "SORT",
        Data::Thread(..) => "THREAD",
        Data::Flags(..) => "FLAGS",
        Data::Exists(..) => "EXISTS",
        Data::Recent(..) => "RECENT",
        Data::Expunge(..) => "EXPUNGE",
        Data::Fetch { .. } => "FETCH",
        Data::Enabled { .. } => "ENABLED",
        Data::Vanished { .. } => "VANISHED",
        _ => "other",
    }
}

fn is_change(data: &Data<'_>) -> bool {
    matches!(
        data,
        Data::Exists(_) | Data::Expunge(_) | Data::Fetch { .. } | Data::Vanished { .. }
    )
}

fn stream_error(error: StreamError<imap_next::client::Error>) -> ImapError {
    match error {
        StreamError::Closed => ImapError::Protocol("the server closed the connection".into()),
        StreamError::Io(error) => ImapError::Connect(format!("connection lost: {error}")),
        StreamError::Tls(error) => ImapError::Tls(error.to_string()),
        // Never include the discarded bytes: they may contain mail.
        StreamError::State(error) => ImapError::Protocol(format!("malformed server response: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::{TcpListener, TcpStream};

    /// A plain server that greets, then answers the first command with
    /// `lines` untagged responses, one every `gap`, and its tagged OK.
    async fn slow_server(lines: u32, gap: Duration) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let (read, mut write) = tcp.into_split();
            let mut read = BufReader::new(read);
            let _ = write.write_all(b"* OK ready\r\n").await;
            let mut command = String::new();
            if read.read_line(&mut command).await.is_err() {
                return;
            }
            let tag = command.split(' ').next().unwrap_or_default().to_owned();
            for n in 1..=lines {
                tokio::time::sleep(gap).await;
                let line = format!("* {n} FETCH (UID {n} FLAGS (\\Seen))\r\n");
                if write.write_all(line.as_bytes()).await.is_err() {
                    return;
                }
            }
            let _ = write
                .write_all(format!("{tag} OK Fetch completed\r\n").as_bytes())
                .await;
            // Stay connected until the client is done.
            let _ = read.read_line(&mut command).await;
        });
        port
    }

    async fn connect(port: u16, quiet: Duration) -> Conn {
        let tcp = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let (mut conn, _) = Conn::open(Stream::insecure(tcp), "127.0.0.1").await.unwrap();
        conn.quiet = quiet;
        conn
    }

    #[tokio::test]
    async fn an_answer_that_keeps_coming_is_not_cut_off() {
        // Eight responses 200 ms apart: longer in all than the second of
        // silence allowed, but never that long without a word (#387).
        let port = slow_server(8, Duration::from_millis(200)).await;
        let mut conn = connect(port, Duration::from_secs(1)).await;
        let reply = conn.run(CommandBody::Noop).await.unwrap();
        assert_eq!(reply.data.len(), 8);
        assert_eq!(reply.done.kind, StatusKind::Ok);
    }

    #[tokio::test]
    async fn a_server_that_goes_silent_is_given_up_on() {
        let port = slow_server(1, Duration::from_secs(5)).await;
        let mut conn = connect(port, Duration::from_millis(300)).await;
        let started = std::time::Instant::now();
        let error = conn.run(CommandBody::Noop).await.err().expect("no answer in time");
        assert!(matches!(error, ImapError::Timeout("NOOP")), "{error:?}");
        assert!(
            started.elapsed() < Duration::from_secs(4),
            "it did not wait for the answer"
        );
    }
}

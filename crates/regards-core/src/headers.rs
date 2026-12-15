//! The message headers Regards shows in lists and uses for threading.
//!
//! Parsed with `mail-parser`, which decodes RFC 2047 encoded words and
//! legacy charsets and never panics on malformed input.

use mail_parser::{Address, HeaderValue, MessageParser};
use serde::{Deserialize, Serialize};

/// A sender or recipient.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub name: Option<String>,
    pub address: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Headers {
    pub subject: String,
    pub from: Option<Person>,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    /// The Date header, Unix time in milliseconds.
    pub date: Option<i64>,
    /// Message-ID without angle brackets.
    pub message_id: Option<String>,
    pub in_reply_to: Vec<String>,
    pub references: Vec<String>,
    /// Where replies should go, when the sender asked for somewhere else.
    #[serde(default)]
    pub reply_to: Vec<Person>,
    /// Only in drafts' copies: mail as sent carries no Bcc.
    #[serde(default)]
    pub bcc: Vec<Person>,
    /// The delivery headers' addresses: where a forwarder says the mail
    /// went, which it may keep out of `To`.
    #[serde(default)]
    pub delivered_to: Vec<String>,
    /// How it was sent, for the Smart Inbox ([`crate::smart::traits`]).
    #[serde(default)]
    pub traits: u32,
}

/// Parse a header block (for example `BODY[HEADER.FIELDS (…)]`). Never fails:
/// anything unreadable is left empty.
pub fn parse(raw: &[u8]) -> Headers {
    let Some(message) = MessageParser::default().parse_headers(raw) else {
        return Headers::default();
    };
    Headers {
        subject: message.subject().map(clean).unwrap_or_default(),
        from: message.from().and_then(Address::first).map(person),
        to: people(message.to()),
        cc: people(message.cc()),
        date: message.date().map(|date| date.to_timestamp().saturating_mul(1000)),
        message_id: message.message_id().filter(|id| is_message_id(id)).map(str::to_owned),
        in_reply_to: ids(message.in_reply_to()),
        references: ids(message.references()),
        reply_to: people(message.reply_to()),
        bcc: people(message.bcc()),
        delivered_to: delivered_to(&message),
        traits: crate::smart::traits_of(&crate::smart::HeaderValues {
            from: message.from().and_then(Address::first).and_then(|addr| addr.address()),
            list_id: message.header_raw("List-Id"),
            list_unsubscribe: message.header_raw("List-Unsubscribe"),
            list_post: message.header_raw("List-Post"),
            precedence: message.header_raw("Precedence"),
            auto_submitted: message.header_raw("Auto-Submitted"),
            auto_response_suppress: message.header_raw("X-Auto-Response-Suppress"),
            autoreply: message.header_raw("X-Autoreply"),
            content_type: message.header_raw("Content-Type"),
            feedback_id: message.header_raw("Feedback-ID"),
        }),
    }
}

fn person(addr: &mail_parser::Addr<'_>) -> Person {
    Person {
        name: addr.name().map(clean).filter(|name| !name.is_empty()),
        address: addr.address().map(|address| address.trim().to_owned()),
    }
}

fn people(address: Option<&Address<'_>>) -> Vec<Person> {
    address.map(|a| a.iter().map(person).collect()).unwrap_or_default()
}

fn ids(value: &HeaderValue<'_>) -> Vec<String> {
    let ids: Vec<String> = match value.as_text_list() {
        Some(list) => list.iter().map(|id| id.to_string()).collect(),
        None => value.as_text().map(|id| vec![id.to_owned()]).unwrap_or_default(),
    };
    ids.into_iter().filter(|id| is_message_id(id)).collect()
}

/// The delivery headers' addresses, each once. A forwarder names the address
/// the mail went to in `Delivered-To`, `X-Original-To` or `X-Forwarded-To`,
/// which it may keep out of `To`.
///
/// Only the *first* occurrence of a delivery header counts: the receiving
/// server prepends its own, so the first one in the message is the trace
/// header and any later one the sender wrote.
fn delivered_to(message: &mail_parser::Message<'_>) -> Vec<String> {
    const NAMES: [&str; 3] = ["Delivered-To", "X-Original-To", "X-Forwarded-To"];
    let mut found: Vec<String> = Vec::new();
    for name in NAMES {
        let Some(value) = message.header_values(name).next().and_then(|value| value.as_text()) else {
            continue;
        };
        for address in value.split(',') {
            let address = address.trim();
            if address.contains('@') && !found.iter().any(|other| other.eq_ignore_ascii_case(address)) {
                found.push(address.to_owned());
            }
        }
    }
    found
}

/// Where a mail was written to, each address once, in the order written,
/// told apart: what its sender wrote, and what only the servers added.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WrittenTo {
    /// The addresses of `To`, then `Cc`.
    pub sender: Vec<String>,
    /// The delivery headers' ([`Headers::delivered_to`]) that the sender did
    /// not write: where a forwarder or the receiving server says it went.
    pub delivered: Vec<String>,
}

impl WrittenTo {
    /// All of them: the sender's, then the delivery headers'.
    pub fn all(&self) -> impl Iterator<Item = &str> {
        self.sender.iter().chain(&self.delivered).map(String::as_str)
    }

    /// `address`, trimmed, if it is one and not among these yet.
    fn new_address(&self, address: &str) -> Option<String> {
        let address = address.trim();
        (address.contains('@') && !self.all().any(|other| other.eq_ignore_ascii_case(address)))
            .then(|| address.to_owned())
    }
}

impl Headers {
    /// Where the mail was written to ([`WrittenTo`]). An address both
    /// written and in a delivery header counts as written.
    pub fn written_to(&self) -> WrittenTo {
        let mut written = WrittenTo::default();
        for address in self.to.iter().chain(&self.cc).filter_map(|who| who.address.as_deref()) {
            if let Some(address) = written.new_address(address) {
                written.sender.push(address);
            }
        }
        for address in &self.delivered_to {
            if let Some(address) = written.new_address(address) {
                written.delivered.push(address);
            }
        }
        written
    }
}

/// The longest Message-ID kept: far beyond any real one, short enough for a header line.
pub const MAX_MESSAGE_ID: usize = 500;

/// Whether `id` (a Message-ID without its angle brackets) can go back into
/// a header as it is: one run of visible characters. Replies and forwards
/// copy the IDs of the mail they answer into In-Reply-To and References;
/// one with a line break or another control character, a space or an angle
/// bracket could start a header of its own there (a Reply-To, say), so it
/// is dropped, as is one too long for a line.
pub fn is_message_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_MESSAGE_ID
        && !id
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '<' || c == '>')
}

/// Single line, no control characters.
fn clean(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_ids_that_could_start_a_header_of_their_own_are_dropped() {
        let raw = b"From: a@example.test\r\nSubject: s\r\n\
            Message-ID: <x@y\rReply-To: attacker@evil.test\rX: z>\r\n\
            In-Reply-To: <parent@example.test>\r\n\
            References: <root@example.test> <r1@y\rBcc: leak@evil.test> <last@example.test>\r\n\r\n";
        let headers = parse(raw);
        assert_eq!(headers.message_id, None);
        assert_eq!(headers.in_reply_to, ["parent@example.test"]);
        assert_eq!(headers.references, ["root@example.test", "last@example.test"]);

        assert!(is_message_id("CAF=x+y_z.1@mail.gmail.com"));
        assert!(is_message_id("élodie.1@exemple.test"));
        for bad in ["", "a b@c", "a\r@c", "a\n@c", "a\t@c", "a\0@c", "a<b@c", "a>b@c"] {
            assert!(!is_message_id(bad), "{bad:?}");
        }
        assert!(!is_message_id(&"x".repeat(MAX_MESSAGE_ID + 1)));
    }

    #[test]
    fn decodes_encoded_words_charsets_and_addresses() {
        let raw = b"From: =?UTF-8?Q?Ren=C3=A9e_Dupont?= <renee@example.test>\r\n\
            To: Ada <ada@example.test>, bob@example.test\r\n\
            Subject: =?ISO-8859-1?Q?R=E9union_demain?=\r\n\
            Date: Sun, 18 Oct 2026 10:00:00 +0200\r\n\
            Message-ID: <abc@example.test>\r\n\
            In-Reply-To: <parent@example.test>\r\n\
            References: <root@example.test> <parent@example.test>\r\n\r\n";
        let headers = parse(raw);
        assert_eq!(headers.subject, "Réunion demain");
        let from = headers.from.unwrap();
        assert_eq!(from.name.as_deref(), Some("Renée Dupont"));
        assert_eq!(from.address.as_deref(), Some("renee@example.test"));
        assert_eq!(headers.to.len(), 2);
        assert_eq!(headers.to[1].address.as_deref(), Some("bob@example.test"));
        assert_eq!(headers.date, Some(1_792_310_400_000));
        assert_eq!(headers.message_id.as_deref(), Some("abc@example.test"));
        assert_eq!(headers.in_reply_to, ["parent@example.test"]);
        assert_eq!(headers.references, ["root@example.test", "parent@example.test"]);
    }

    #[test]
    fn missing_or_garbage_headers_leave_fields_empty() {
        assert_eq!(parse(b""), Headers::default());
        let headers = parse(b"Subject: folded\r\n   over lines\r\nX-Junk: \xff\xfe\r\n\r\n");
        assert_eq!(headers.subject, "folded over lines");
        assert!(headers.from.is_none());
        assert!(headers.date.is_none());
    }

    #[test]
    fn shift_jis_subject_is_decoded() {
        let headers = parse(b"Subject: =?Shift_JIS?B?k/qWe4zq?=\r\n\r\n");
        assert_eq!(headers.subject, "日本語");
    }

    #[test]
    fn written_to_is_the_people_then_the_delivery_headers_each_once() {
        let raw = b"From: bob@example.test\r\n\
            To: Ada <ada@example.test>, me@qq.test\r\n\
            Cc: me@QQ.test\r\n\
            Delivered-To: me@qq.test\r\n\
            X-Forwarded-To: forwarded@qq.test\r\n\r\n";
        let written = parse(raw).written_to();
        assert_eq!(
            written.sender,
            ["ada@example.test", "me@qq.test"],
            "To, then Cc, each once"
        );
        assert_eq!(
            written.delivered,
            ["forwarded@qq.test"],
            "only what the sender did not write"
        );
        assert_eq!(
            written.all().collect::<Vec<_>>(),
            ["ada@example.test", "me@qq.test", "forwarded@qq.test"],
            "in order written, To and Cc before the delivery headers"
        );
        assert_eq!(parse(b"Subject: nothing\r\n\r\n").written_to(), WrittenTo::default());
    }

    #[test]
    fn the_first_delivery_header_is_the_receiving_servers_one() {
        // The receiving server prepends its trace header; a later one is the
        // sender's, and must not win — whoever sends the mail can write one.
        let raw = b"Delivered-To: me@qq.test\r\nFrom: bob@example.test\r\n\
            To: someone@example.test\r\n\
            Delivered-To: forged@evil.test\r\n\
            delivered-to: also@evil.test\r\n\r\n";
        assert_eq!(parse(raw).delivered_to, ["me@qq.test"]);

        // No trace header: the sender's only one is all there is, and the
        // caller must treat it as unproven.
        let raw = b"From: bob@example.test\r\nX-Original-To: me@qq.test\r\n\r\n";
        assert_eq!(parse(raw).delivered_to, ["me@qq.test"]);
    }
}

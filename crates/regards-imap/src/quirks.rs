//! Server-specific IMAP protocol normalization.
//!
//! Some mail providers deviate from RFC 3501/9051 in predictable ways (for
//! example, QQ Mail omits the leading space/zero on single-digit days in
//! `INTERNALDATE` on days 1–9 of each month). Rather than retrying commands
//! or dropping metadata, this module normalizes known provider quirks on
//! protocol lines before `imap-codec` parses them, while leaving IMAP literal
//! bodies (`{N}\r\n<N bytes>`) completely untouched.

use imap_next::client::Client;
use imap_next::{Interrupt, State};

/// Known server deviations to normalize into standard IMAP wire syntax.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ServerQuirks {
    /// Pad single-digit days in `INTERNALDATE "D-Mon-YYYY ..."` to RFC 3501's
    /// 2-character `date-day-fixed` (`" D-Mon-YYYY ..."`).
    ///
    /// QQ Mail (`imap.qq.com`, `imap.exmail.qq.com`) emits `"1-Dec-2026 ..."`
    /// on days 1–9 of the month, which strict RFC 3501 parsers reject.
    pub pad_internal_date_day: bool,
}

impl ServerQuirks {
    /// Detect known protocol quirks for an IMAP server host name.
    pub(crate) fn for_host(host: &str) -> Self {
        let host = host.trim().to_ascii_lowercase();
        let is_qq = host == "imap.qq.com" || host.ends_with(".qq.com");
        Self {
            pad_internal_date_day: is_qq,
        }
    }

    pub(crate) fn any(self) -> bool {
        self.pad_internal_date_day
    }
}

/// Wraps [`Client`] as an [`imap_next::State`] that normalizes incoming server
/// lines according to [`ServerQuirks`] before handing bytes to `imap-codec`.
pub(crate) struct NormalizedClient {
    client: Client,
    quirks: ServerQuirks,
    normalizer: LineNormalizer,
}

impl NormalizedClient {
    pub(crate) fn new(client: Client, quirks: ServerQuirks) -> Self {
        Self {
            client,
            quirks,
            normalizer: LineNormalizer::default(),
        }
    }

    pub(crate) fn inner_mut(&mut self) -> &mut Client {
        &mut self.client
    }
}

impl State for NormalizedClient {
    type Event = <Client as State>::Event;
    type Error = <Client as State>::Error;

    fn enqueue_input(&mut self, bytes: &[u8]) {
        if !self.quirks.any() {
            self.client.enqueue_input(bytes);
            return;
        }
        let quirks = self.quirks;
        let client = &mut self.client;
        self.normalizer.feed(bytes, quirks, |chunk| client.enqueue_input(chunk));
    }

    fn next(&mut self) -> Result<Self::Event, Interrupt<Self::Error>> {
        self.client.next()
    }
}

/// Streaming IMAP wire normalizer that buffers protocol lines until `\n`,
/// applies [`ServerQuirks`] only to protocol lines, and streams literal bodies
/// (`{N}\r\n<N bytes>`) through verbatim.
#[derive(Default)]
struct LineNormalizer {
    line: Vec<u8>,
    literal_remaining: usize,
}

impl LineNormalizer {
    fn feed(&mut self, mut bytes: &[u8], quirks: ServerQuirks, mut emit: impl FnMut(&[u8])) {
        while !bytes.is_empty() {
            if self.literal_remaining > 0 {
                let take = bytes.len().min(self.literal_remaining);
                emit(&bytes[..take]);
                self.literal_remaining -= take;
                bytes = &bytes[take..];
                continue;
            }

            if let Some(pos) = bytes.iter().position(|&b| b == b'\n') {
                self.line.extend_from_slice(&bytes[..=pos]);
                bytes = &bytes[pos + 1..];

                if let Some(size) = trailing_literal_size(&self.line) {
                    self.literal_remaining = size;
                }
                if quirks.pad_internal_date_day
                    && let Some(fixed) = pad_internal_date_line(&self.line)
                {
                    emit(&fixed);
                } else {
                    emit(&self.line);
                }
                self.line.clear();
            } else {
                self.line.extend_from_slice(bytes);
                break;
            }
        }
    }
}

/// If an IMAP response line ends with a literal length marker `{N}\r\n` (or
/// `{N}\n`), return `N`.
fn trailing_literal_size(line: &[u8]) -> Option<usize> {
    let trimmed = line.strip_suffix(b"\n")?;
    let trimmed = trimmed.strip_suffix(b"\r").unwrap_or(trimmed);
    let before_close = trimmed.strip_suffix(b"}")?;
    let open = before_close.iter().rposition(|&b| b == b'{')?;
    let digits = &before_close[open + 1..];
    // Reject empty or non-digit markers (server literals never carry `+`).
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

/// Rewrite `INTERNALDATE "<1-9>-<Mon>-<YYYY> ` into `INTERNALDATE " <1-9>-<Mon>-<YYYY> `
/// on a single protocol line. Returns `None` when no rewrite is needed.
fn pad_internal_date_line(line: &[u8]) -> Option<Vec<u8>> {
    const NEEDLE: &[u8] = b"INTERNALDATE \"";
    if line.len() < NEEDLE.len() + 11 {
        return None;
    }
    let mut out: Option<Vec<u8>> = None;
    let mut cursor = 0;
    let mut i = 0;
    while i + NEEDLE.len() + 11 <= line.len() {
        if line[i..i + NEEDLE.len()].eq_ignore_ascii_case(NEEDLE) {
            let date_start = i + NEEDLE.len();
            if is_unpadded_day_date(&line[date_start..]) {
                let buf = out.get_or_insert_with(|| Vec::with_capacity(line.len() + 4));
                buf.extend_from_slice(&line[cursor..date_start]);
                buf.push(b' ');
                cursor = date_start;
                i = date_start + 11;
                continue;
            }
        }
        i += 1;
    }
    if let Some(mut buf) = out {
        buf.extend_from_slice(&line[cursor..]);
        Some(buf)
    } else {
        None
    }
}

/// Matches `<1-9>-<3 ASCII letters>-<4 ASCII digits> ` at the start of `slice`.
fn is_unpadded_day_date(slice: &[u8]) -> bool {
    slice.len() >= 11
        && matches!(slice[0], b'1'..=b'9')
        && slice[1] == b'-'
        && slice[2..5].iter().all(u8::is_ascii_alphabetic)
        && slice[5] == b'-'
        && slice[6..10].iter().all(u8::is_ascii_digit)
        && slice[10] == b' '
}

#[cfg(test)]
mod tests {
    use super::*;
    use imap_codec::ResponseCodec;
    use imap_codec::decode::Decoder;

    #[test]
    fn detects_qq_mail_hosts() {
        assert!(ServerQuirks::for_host("imap.qq.com").pad_internal_date_day);
        assert!(ServerQuirks::for_host("IMAP.EXMAIL.QQ.COM").pad_internal_date_day);
        assert!(!ServerQuirks::for_host("imap.gmail.com").any());
    }

    #[test]
    fn pads_single_digit_internaldate_and_decodes_with_imap_codec() {
        let raw =
            b"* 1 FETCH (UID 60401 FLAGS (\\Seen) INTERNALDATE \"1-Dec-2026 08:30:00 +0800\" RFC822.SIZE 123)\r\n";
        // Confirm imap-codec rejects the unpadded QQ Mail line as-is.
        assert!(ResponseCodec::default().decode(raw).is_err());

        let quirks = ServerQuirks::for_host("imap.qq.com");
        let mut normalizer = LineNormalizer::default();
        let mut out = Vec::new();
        // Feed in tiny 3-byte chunks to verify arbitrary TCP/TLS split safety.
        for chunk in raw.chunks(3) {
            normalizer.feed(chunk, quirks, |emitted| out.extend_from_slice(emitted));
        }

        let expected =
            b"* 1 FETCH (UID 60401 FLAGS (\\Seen) INTERNALDATE \" 1-Dec-2026 08:30:00 +0800\" RFC822.SIZE 123)\r\n";
        assert_eq!(out, expected);
        assert!(ResponseCodec::default().decode(&out).is_ok());
    }

    #[test]
    fn leaves_rfc_dates_and_literal_bodies_untouched() {
        let body = b"Subject: INTERNALDATE \"1-Dec-2026 08:30:00 +0800\"\r\n\r\n";
        let mut wire = Vec::new();
        wire.extend_from_slice(
            format!(
                "* 1 FETCH (UID 10 INTERNALDATE \"01-Dec-2026 08:30:00 +0800\" BODY[HEADER] {{{}}}\r\n",
                body.len()
            )
            .as_bytes(),
        );
        wire.extend_from_slice(body);
        wire.extend_from_slice(b")\r\n");

        let quirks = ServerQuirks::for_host("imap.qq.com");
        let mut normalizer = LineNormalizer::default();
        let mut out = Vec::new();
        for chunk in wire.chunks(5) {
            normalizer.feed(chunk, quirks, |emitted| out.extend_from_slice(emitted));
        }
        assert_eq!(out, wire, "valid dates and literal payloads must stay verbatim");
    }

    #[test]
    fn fixes_header_line_before_literal_without_touching_literal_payload() {
        let body = b"From: a@b.test\r\nSubject: INTERNALDATE \"2-Dec-2026 01:02:03 +0800\"\r\n\r\n";
        let mut wire = Vec::new();
        wire.extend_from_slice(
            format!(
                "* 2 FETCH (UID 60402 INTERNALDATE \"2-Dec-2026 01:02:03 +0800\" BODY[HEADER] {{{}}}\r\n",
                body.len()
            )
            .as_bytes(),
        );
        wire.extend_from_slice(body);
        wire.extend_from_slice(b")\r\n");

        let quirks = ServerQuirks::for_host("imap.qq.com");
        let mut normalizer = LineNormalizer::default();
        let mut out = Vec::new();
        for chunk in wire.chunks(7) {
            normalizer.feed(chunk, quirks, |emitted| out.extend_from_slice(emitted));
        }
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("UID 60402 INTERNALDATE \" 2-Dec-2026 01:02:03 +0800\""));
        assert!(
            text.contains("Subject: INTERNALDATE \"2-Dec-2026 01:02:03 +0800\""),
            "literal payload must remain unchanged"
        );
    }
}

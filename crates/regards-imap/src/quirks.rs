//! Server lines imap-codec would reject, fixed before it reads them.
//!
//! QQ Mail (imap.qq.com, and Exmail on its own or a customer's domain) writes
//! INTERNALDATE with an unpadded day on the 1st to the 9th of the month,
//! `"1-Dec-2026 08:30:00 +0800"`, where RFC 3501's `date-day-fixed` wants
//! `" 1-Dec-2026 …"`. imap-codec rejects the whole FETCH response, so that
//! mail was skipped as unreadable. The day is padded here, on protocol lines
//! only: literals (`{N}` then N bytes) pass through as they are. The fix only
//! changes bytes imap-codec would reject anyway, so it runs for every server.

use imap_next::client::Client;
use imap_next::{Interrupt, State};

/// The most of a line held back to be fixed. A longer one passes through
/// unchanged up to its line feed, so a server sending no line feed (nothing
/// else limits it during IDLE) cannot make the buffer grow without bound.
const MAX_LINE: usize = 64 * 1024;

/// imap-next's client, reading what [`LineNormalizer`] fixed.
pub(crate) struct NormalizedClient {
    client: Client,
    normalizer: LineNormalizer,
}

impl NormalizedClient {
    pub(crate) fn new(client: Client) -> Self {
        Self {
            client,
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
        let client = &mut self.client;
        self.normalizer.feed(bytes, |chunk| client.enqueue_input(chunk));
    }

    fn next(&mut self) -> Result<Self::Event, Interrupt<Self::Error>> {
        self.client.next()
    }
}

/// Holds each protocol line until its line feed, fixes it, and passes
/// literals through as they come.
#[derive(Default)]
struct LineNormalizer {
    /// The line so far.
    line: Vec<u8>,
    /// The line passed [`MAX_LINE`]: the rest of it goes through as it comes.
    passing: bool,
    /// Where the line is in a literal's announcement.
    marker: Marker,
    /// Bytes of a literal still to pass through.
    literal: u32,
}

impl LineNormalizer {
    fn feed(&mut self, mut bytes: &[u8], mut emit: impl FnMut(&[u8])) {
        while !bytes.is_empty() {
            if self.literal > 0 {
                let take = bytes.len().min(self.literal as usize);
                emit(&bytes[..take]);
                self.literal -= take as u32;
                bytes = &bytes[take..];
                continue;
            }
            // Up to the line's end, if it ends in these bytes.
            let mut ended = None;
            let mut used = bytes.len();
            for (i, &byte) in bytes.iter().enumerate() {
                if let Some(announced) = self.marker.step(byte) {
                    ended = Some(announced);
                    used = i + 1;
                    break;
                }
            }
            let (part, rest) = bytes.split_at(used);
            bytes = rest;
            if self.passing {
                emit(part);
            } else {
                self.line.extend_from_slice(part);
                if ended.is_none() && self.line.len() > MAX_LINE {
                    emit(&self.line);
                    self.line.clear();
                    self.passing = true;
                }
            }
            if let Some(announced) = ended {
                if !self.passing {
                    match pad_internal_date_line(&self.line) {
                        Some(fixed) => emit(&fixed),
                        None => emit(&self.line),
                    }
                }
                self.line.clear();
                self.passing = false;
                self.literal = announced.unwrap_or(0);
            }
        }
    }
}

/// A line's end as imap-codec's Fragmentizer reads it: `{`, digits, an
/// optional `+`, `}`, right before the line ending, announce a literal of that
/// many bytes (a u32; a longer number announces none). Followed byte by byte,
/// so a line passed through unheld is still read the same way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Marker {
    #[default]
    Other,
    Open,
    Digits(u32),
    Plus(u32),
    Close(u32),
    Cr(Option<u32>),
}

impl Marker {
    /// Take one byte; at a line feed, the line ended, with the literal it
    /// announces, if any.
    fn step(&mut self, byte: u8) -> Option<Option<u32>> {
        use Marker::*;
        let (next, ended) = match (*self, byte) {
            (Cr(announced), b'\n') => (Other, Some(announced)),
            (Close(length), b'\n') => (Other, Some(Some(length))),
            (_, b'\n') => (Other, Some(None)),
            (Close(length), b'\r') => (Cr(Some(length)), None),
            (_, b'\r') => (Cr(None), None),
            (_, b'{') => (Open, None),
            (Open, b'0'..=b'9') => (Digits(u32::from(byte - b'0')), None),
            (Digits(length), b'0'..=b'9') => (
                length
                    .checked_mul(10)
                    .and_then(|n| n.checked_add(u32::from(byte - b'0')))
                    .map_or(Other, Digits),
                None,
            ),
            (Digits(length), b'+') => (Plus(length), None),
            (Digits(length) | Plus(length), b'}') => (Close(length), None),
            _ => (Other, None),
        };
        *self = next;
        ended
    }
}

/// Rewrite `INTERNALDATE "<1-9>-<Mon>-<YYYY> ` into `INTERNALDATE " <1-9>-<Mon>-<YYYY> `
/// on a single protocol line. Returns `None` when no rewrite is needed.
/// Inside a quoted string a `"` is escaped (`\"`), so text there never matches.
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

    /// What comes out of `wire` fed in chunks of `size` bytes.
    fn normalized(wire: &[u8], size: usize) -> Vec<u8> {
        let mut normalizer = LineNormalizer::default();
        let mut out = Vec::new();
        for chunk in wire.chunks(size) {
            normalizer.feed(chunk, |emitted| out.extend_from_slice(emitted));
        }
        out
    }

    /// A FETCH whose header literal is `body`, announced as `{N}` (or `{N+}`, with `plus`).
    fn fetch_with_literal(uid: u32, date: &str, body: &[u8], plus: bool) -> Vec<u8> {
        let plus = if plus { "+" } else { "" };
        let mut wire = format!(
            "* {uid} FETCH (UID {uid} INTERNALDATE \"{date}\" BODY[HEADER] {{{}{plus}}}\r\n",
            body.len()
        )
        .into_bytes();
        wire.extend_from_slice(body);
        wire.extend_from_slice(b")\r\n");
        wire
    }

    #[test]
    fn pads_single_digit_internaldate_and_decodes_with_imap_codec() {
        let raw =
            b"* 1 FETCH (UID 60401 FLAGS (\\Seen) INTERNALDATE \"1-Dec-2026 08:30:00 +0800\" RFC822.SIZE 123)\r\n";
        // Confirm imap-codec rejects the unpadded QQ Mail line as-is.
        assert!(ResponseCodec::default().decode(raw).is_err());

        // Fed in tiny 3-byte chunks: any TCP/TLS split works.
        let out = normalized(raw, 3);
        let expected =
            b"* 1 FETCH (UID 60401 FLAGS (\\Seen) INTERNALDATE \" 1-Dec-2026 08:30:00 +0800\" RFC822.SIZE 123)\r\n";
        assert_eq!(out, expected);
        assert!(ResponseCodec::default().decode(&out).is_ok());
    }

    #[test]
    fn leaves_rfc_dates_and_literal_bodies_untouched() {
        let body = b"Subject: INTERNALDATE \"1-Dec-2026 08:30:00 +0800\"\r\n\r\n";
        let wire = fetch_with_literal(10, "01-Dec-2026 08:30:00 +0800", body, false);
        assert_eq!(
            normalized(&wire, 5),
            wire,
            "valid dates and literal payloads must stay verbatim"
        );
    }

    #[test]
    fn fixes_header_line_before_literal_without_touching_literal_payload() {
        for plus in [false, true] {
            let body = b"From: a@b.test\r\nSubject: INTERNALDATE \"2-Dec-2026 01:02:03 +0800\"\r\n\r\n";
            let wire = fetch_with_literal(60402, "2-Dec-2026 01:02:03 +0800", body, plus);
            let text = String::from_utf8(normalized(&wire, 7)).unwrap();
            assert!(text.contains("UID 60402 INTERNALDATE \" 2-Dec-2026 01:02:03 +0800\""));
            assert!(
                text.contains("Subject: INTERNALDATE \"2-Dec-2026 01:02:03 +0800\""),
                "literal payload must remain unchanged ({{N{}}})",
                if plus { "+" } else { "" }
            );
        }
    }

    #[test]
    fn reads_a_literals_announcement_as_imap_codec_does() {
        let end = |line: &[u8]| {
            let mut marker = Marker::default();
            line.iter().find_map(|&b| marker.step(b))
        };
        assert_eq!(end(b"* 1 FETCH (BODY[] {12}\r\n"), Some(Some(12)));
        assert_eq!(end(b"* 1 FETCH (BODY[] {12+}\n"), Some(Some(12)));
        assert_eq!(end(b"* 1 FETCH (BINARY[] ~{3}\r\n"), Some(Some(3)));
        assert_eq!(end(b"* OK {12} said\r\n"), Some(None), "not at the end");
        assert_eq!(end(b"* OK {}\r\n"), Some(None));
        assert_eq!(end(b"* OK {+}\r\n"), Some(None));
        assert_eq!(end(b"* OK {12}\r\r\n"), Some(None));
        assert_eq!(end(b"* OK {4294967296}\r\n"), Some(None), "past u32");
        assert_eq!(end(b"* OK {{7}\r\n"), Some(Some(7)));
        assert_eq!(end(b"* OK {7"), None, "no line feed yet");
    }

    #[test]
    fn frames_lines_and_literals_as_imap_codecs_fragmentizer_does() {
        use imap_codec::fragmentizer::{FragmentInfo, Fragmentizer};
        #[derive(Debug, PartialEq)]
        enum Piece {
            Line(usize, Option<u32>),
            Literal(usize),
        }
        const BYTES: &[u8] = b"{}+0129\r\nx~";
        let mut seed: u64 = 0x5eed;
        for _ in 0..20_000 {
            let len = (seed >> 33) as usize % 48;
            let wire: Vec<u8> = (0..len)
                .map(|_| {
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    BYTES[(seed >> 33) as usize % BYTES.len()]
                })
                .collect();
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);

            let mut fragmentizer = Fragmentizer::without_max_message_size();
            fragmentizer.enqueue_bytes(&wire);
            let mut theirs = Vec::new();
            while let Some(fragment) = fragmentizer.progress() {
                match fragment {
                    FragmentInfo::Line {
                        start,
                        end,
                        announcement,
                        ..
                    } => theirs.push(Piece::Line(end - start, announcement.map(|a| a.length))),
                    FragmentInfo::Literal { start, end } if end > start => theirs.push(Piece::Literal(end - start)),
                    FragmentInfo::Literal { .. } => {}
                }
            }

            // The same bytes, read as LineNormalizer::feed reads them.
            let (mut ours, mut marker, mut line, mut literal) = (Vec::new(), Marker::default(), 0, 0u32);
            let mut rest = &wire[..];
            while !rest.is_empty() {
                if literal > 0 {
                    let take = rest.len().min(literal as usize);
                    if take == literal as usize {
                        ours.push(Piece::Literal(take));
                    }
                    literal -= take as u32;
                    rest = &rest[take..];
                    continue;
                }
                line += 1;
                if let Some(announced) = marker.step(rest[0]) {
                    ours.push(Piece::Line(line, announced));
                    line = 0;
                    literal = announced.unwrap_or(0);
                }
                rest = &rest[1..];
            }
            assert_eq!(ours, theirs, "framing differs on {:?}", String::from_utf8_lossy(&wire));
        }
    }

    #[test]
    fn a_line_with_no_end_in_sight_passes_through_and_the_buffer_stays_small() {
        let mut normalizer = LineNormalizer::default();
        let mut out = Vec::new();
        // An endless line, then a literal announced at its end.
        let mut wire = b"* OK ".to_vec();
        wire.extend(std::iter::repeat_n(b'x', 3 * MAX_LINE));
        let body = b"INTERNALDATE \"3-Dec-2026 01:02:03 +0800\" ";
        wire.extend_from_slice(format!("{{{}}}\r\n", body.len()).as_bytes());
        wire.extend_from_slice(body);
        wire.extend_from_slice(b"\r\n");
        for chunk in wire.chunks(4096) {
            normalizer.feed(chunk, |emitted| out.extend_from_slice(emitted));
            assert!(normalizer.line.len() <= MAX_LINE + 4096);
        }
        assert_eq!(out, wire, "passed through unchanged, literal included");

        // The next line is held and fixed again.
        let next = b"* 2 FETCH (UID 2 INTERNALDATE \"4-Dec-2026 01:02:03 +0800\")\r\n";
        out.clear();
        normalizer.feed(next, |emitted| out.extend_from_slice(emitted));
        assert!(out.windows(13).any(|w| w == b"\" 4-Dec-2026 "));
    }
}

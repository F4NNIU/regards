//! Address book cards: vCard 2.1, 3.0 (RFC 2426) and 4.0 (RFC 6350), as
//! CardDAV servers and `.vcf` files hold them. Only what Regards shows of a
//! contact is read: its name, addresses, phones, organization, photo and
//! the groups it is in.
//!
//! Lenient, because real cards are: lines folded in the middle of a
//! character, bare line feeds, vCard 2.1's quoted-printable and charsets,
//! Apple's labels (`item1.X-ABLabel`) and groups
//! (`X-ADDRESSBOOKSERVER-KIND`), several cards in one text, a card cut short.

use crate::encoding::base64_decode;
use mail_parser::decoders::charsets::map::charset_decoder;
use mail_parser::decoders::quoted_printable::quoted_printable_decode;

/// The largest photo kept, decoded. A contact's photo is a small picture;
/// a bigger one is left out rather than stored.
pub const MAX_PHOTO: usize = 512 * 1024;

/// One card: a person, or a group of people, or an organization.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Card {
    /// Its `UID`, without a `urn:uuid:` before it: what groups name it by.
    pub uid: Option<String>,
    pub kind: Kind,
    /// What to call it: its `FN`, else its `N`, else its organization.
    pub name: Option<String>,
    pub nickname: Option<String>,
    pub organization: Option<String>,
    /// The job title.
    pub title: Option<String>,
    /// The preferred one first, each address once.
    pub emails: Vec<Email>,
    pub phones: Vec<Phone>,
    /// Postal addresses (`ADR`), the preferred one first.
    pub addresses: Vec<Address>,
    pub photo: Option<Photo>,
    /// The groups it is filed under (`CATEGORIES`).
    pub categories: Vec<String>,
    /// A group's members: their `UID`s, or `mailto:` addresses.
    pub members: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Individual,
    Group,
    Organization,
    Location,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Email {
    pub address: String,
    /// `work`, `home`, `other`… in lower case, or the card's own words.
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Phone {
    pub number: String,
    /// `cell`, `work`, `home`, `fax`… in lower case, or the card's own words.
    pub label: Option<String>,
}

/// A postal address, as one line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    /// Street, postal code and town, region, country: those given, with
    /// commas between.
    pub text: String,
    /// `home`, `work`… in lower case, or the card's own words.
    pub label: Option<String>,
}

/// A contact's picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Photo {
    /// In the card: JPEG, PNG, GIF or WebP, checked by its first bytes
    /// (never SVG, which can hold scripts).
    Inline { media_type: &'static str, bytes: Vec<u8> },
    /// Elsewhere: an `https://` address. Regards does not fetch these
    /// (a picture from a third party tells it when the card is looked at).
    Link(String),
}

/// A `.vcf` file's text as UTF-8: a file saved as UTF-16 (with its byte
/// order mark, as some Windows exports are) is converted; any other is left
/// as it is, its charsets read card by card.
pub fn file_text(bytes: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    let units = |rest: &[u8], big_endian: bool| -> Vec<u16> {
        rest.as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| {
                if big_endian {
                    u16::from_be_bytes(pair)
                } else {
                    u16::from_le_bytes(pair)
                }
            })
            .collect()
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => String::from_utf16_lossy(&units(rest, false)).into_bytes().into(),
        [0xFE, 0xFF, rest @ ..] => String::from_utf16_lossy(&units(rest, true)).into_bytes().into(),
        _ => bytes.into(),
    }
}

/// Each card of a `.vcf` file, as its own text from its `BEGIN:VCARD` to its
/// `END:VCARD`: what [`parse`] reads one at a time, and what is kept of it.
/// A card inside another (vCard 2.1's `AGENT`) stays in it; a last card cut
/// short is what there is of it.
pub fn split(source: &[u8]) -> Vec<&[u8]> {
    let mut cards = Vec::new();
    let (mut depth, mut start, mut at) = (0usize, 0usize, 0usize);
    for line in source.split_inclusive(|&byte| byte == b'\n') {
        let text = line.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(line).trim_ascii();
        if text.eq_ignore_ascii_case(b"BEGIN:VCARD") {
            if depth == 0 {
                start = at;
            }
            depth += 1;
        } else if text.eq_ignore_ascii_case(b"END:VCARD") && depth > 0 {
            depth -= 1;
            if depth == 0 {
                cards.push(&source[start..at + line.len()]);
            }
        }
        at += line.len();
    }
    if depth > 0 {
        cards.push(&source[start..]);
    }
    cards
}

/// Every card in `source`, in order. Text that is not a card is skipped.
pub fn parse(source: &[u8]) -> Vec<Card> {
    let source = source.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(source);
    let mut cards = Vec::new();
    let mut current: Option<Builder> = None;
    // A card inside a card (a vCard 2.1 AGENT) belongs to neither.
    let mut nested = 0usize;
    for line in logical_lines(source) {
        let Some(property) = Property::parse(&line) else {
            continue;
        };
        let is_vcard = || property.text().trim().eq_ignore_ascii_case("VCARD");
        match property.name.as_str() {
            "BEGIN" if is_vcard() => match current {
                Some(_) => nested += 1,
                None => current = Some(Builder::default()),
            },
            "END" if is_vcard() => match nested {
                0 => cards.extend(current.take().map(Builder::finish)),
                _ => nested -= 1,
            },
            _ if nested == 0 => {
                if let Some(card) = current.as_mut() {
                    card.add(property);
                }
            }
            _ => {}
        }
    }
    // A card cut short still says what it said.
    cards.extend(current.map(Builder::finish));
    cards
}

/// The physical lines joined again: a fold (a line break and then one
/// space or tab), a quoted-printable soft break (`=` at the end), and the
/// unindented base64 of vCard 2.1. Joined as bytes, so that a character
/// cut by a fold comes back whole.
fn logical_lines(source: &[u8]) -> Vec<Vec<u8>> {
    let mut lines: Vec<Vec<u8>> = Vec::new();
    let mut soft_break = false;
    for raw in source.split(|&byte| byte == b'\n') {
        let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
        let folded = matches!(raw.first(), Some(b' ' | b'\t'));
        match lines.last_mut() {
            Some(last) if soft_break => {
                last.pop();
                last.extend_from_slice(if folded { &raw[1..] } else { raw });
            }
            Some(last) if folded => last.extend_from_slice(&raw[1..]),
            Some(last)
                if !raw.is_empty()
                    && encoded(last, &["BASE64", "ENCODING=B"])
                    && raw.iter().all(|&b| b.is_ascii_alphanumeric() || b"+/= \t".contains(&b)) =>
            {
                last.extend_from_slice(raw);
            }
            _ => lines.push(raw.to_vec()),
        }
        soft_break = lines
            .last()
            .is_some_and(|line| line.ends_with(b"=") && encoded(line, &["QUOTED-PRINTABLE"]));
    }
    lines
}

/// Whether the line's name and parameters mention one of `encodings`.
fn encoded(line: &[u8], encodings: &[&str]) -> bool {
    let head = String::from_utf8_lossy(&line[..head_end(line).unwrap_or(0)]).to_ascii_uppercase();
    encodings.iter().any(|encoding| head.contains(encoding))
}

/// Where the name and parameters end: the first colon outside quotes.
fn head_end(line: &[u8]) -> Option<usize> {
    let mut quoted = false;
    line.iter().position(|&byte| {
        if byte == b'"' {
            quoted = !quoted;
        }
        byte == b':' && !quoted
    })
}

/// One content line: `group.NAME;PARAM=a,b;BARE:value`.
struct Property {
    /// In lower case: `item1`.
    group: Option<String>,
    /// In upper case: `EMAIL`.
    name: String,
    /// Names in upper case; `TYPE=a,b` and `TYPE=a;TYPE=b` alike.
    params: Vec<(String, Vec<String>)>,
    /// As written: still encoded and escaped.
    value: Vec<u8>,
}

impl Property {
    fn parse(line: &[u8]) -> Option<Self> {
        let end = head_end(line)?;
        let head = String::from_utf8_lossy(&line[..end]);
        let mut parts = split_quoted(&head, ';').into_iter();
        let full_name = parts.next()?.trim().to_owned();
        let (group, name) = match full_name.split_once('.') {
            Some((group, name)) => (Some(group.to_ascii_lowercase()), name),
            None => (None, full_name.as_str()),
        };
        if name.is_empty() {
            return None;
        }
        let params = parts
            .filter(|part| !part.trim().is_empty())
            .map(|part| match part.split_once('=') {
                Some((key, values)) => {
                    let key = key.trim().to_ascii_uppercase();
                    let mut values: Vec<String> = split_quoted(values, ',')
                        .iter()
                        .map(|value| caret_decode(value.trim().trim_matches('"')))
                        .collect();
                    // RFC 6350 itself writes a list of types in quotes: `TYPE="voice,home"`.
                    if key == "TYPE" {
                        values = values
                            .iter()
                            .flat_map(|value| value.split(','))
                            .map(|value| value.trim().to_owned())
                            .collect();
                    }
                    (key, values)
                }
                // vCard 2.1 names a type or an encoding alone: `TEL;CELL;VOICE:`.
                None => {
                    let bare = part.trim();
                    let key = match bare.to_ascii_uppercase().as_str() {
                        "QUOTED-PRINTABLE" | "BASE64" | "8BIT" | "7BIT" => "ENCODING",
                        _ => "TYPE",
                    };
                    (key.to_owned(), vec![bare.to_owned()])
                }
            })
            .collect();
        Some(Self {
            group,
            name: name.to_ascii_uppercase(),
            params,
            value: line[end + 1..].to_vec(),
        })
    }

    /// Every value of a parameter, in order.
    fn param(&self, name: &str) -> impl Iterator<Item = &str> {
        self.params
            .iter()
            .filter(move |(key, _)| key == name)
            .flat_map(|(_, values)| values.iter().map(String::as_str))
    }

    fn has_type(&self, kind: &str) -> bool {
        self.param("TYPE").any(|value| value.eq_ignore_ascii_case(kind))
    }

    /// The value as text, quoted-printable and charset undone, still escaped.
    fn text(&self) -> String {
        let quoted_printable = self
            .param("ENCODING")
            .any(|encoding| encoding.eq_ignore_ascii_case("QUOTED-PRINTABLE"));
        let bytes = match quoted_printable {
            true => quoted_printable_decode(&self.value).unwrap_or_else(|| self.value.clone()),
            false => self.value.clone(),
        };
        decode_charset(&bytes, self.param("CHARSET").next())
    }
}

/// Bytes to text in `charset`; without one, UTF-8, or Windows-1252 for the
/// old cards that are not UTF-8.
fn decode_charset(bytes: &[u8], charset: Option<&str>) -> String {
    if let Some(decoder) = charset
        .filter(|charset| !charset.eq_ignore_ascii_case("utf-8"))
        .and_then(|charset| charset_decoder(charset.as_bytes()))
    {
        return decoder(bytes);
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => charset_decoder(b"windows-1252")
            .map_or_else(|| String::from_utf8_lossy(bytes).into_owned(), |decoder| decoder(bytes)),
    }
}

/// `text` split at each `separator` outside double quotes.
fn split_quoted(text: &str, separator: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut quoted, mut start) = (false, 0);
    for (at, c) in text.char_indices() {
        if c == '"' {
            quoted = !quoted;
        } else if c == separator && !quoted {
            parts.push(&text[start..at]);
            start = at + c.len_utf8();
        }
    }
    parts.push(&text[start..]);
    parts
}

/// A parameter value's RFC 6868 escapes undone: `^n`, `^^`, `^'`.
fn caret_decode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '^' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push('\n'),
            Some('\'') => out.push('"'),
            Some('^') => out.push('^'),
            Some(other) => {
                out.push('^');
                out.push(other);
            }
            None => out.push('^'),
        }
    }
    out
}

/// `text` split at each `separator` that is not escaped by a backslash;
/// the parts still escaped.
fn split_escaped(text: &str, separator: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut escaped, mut start) = (false, 0);
    for (at, c) in text.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == separator {
            parts.push(&text[start..at]);
            start = at + c.len_utf8();
        }
    }
    parts.push(&text[start..]);
    parts
}

/// A TEXT value unescaped: `\n` (or `\N`) is a line break, `\x` is `x`.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// Words, trimmed, `None` when there are none.
fn filled(text: String) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else if trimmed.len() == text.len() {
        Some(text)
    } else {
        Some(trimmed.to_owned())
    }
}

/// A structured value's components (`N`, `ORG`), each one's list joined by spaces.
fn components(text: &str) -> Vec<String> {
    split_escaped(text, ';')
        .into_iter()
        .map(|component| {
            split_escaped(component, ',')
                .into_iter()
                .map(|part| unescape(part).trim().to_owned())
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

/// Without a `urn:uuid:` (or `mailto:` when `scheme` says so) before it.
fn strip_scheme<'a>(value: &'a str, scheme: &str) -> &'a str {
    value
        .get(..scheme.len())
        .filter(|start| start.eq_ignore_ascii_case(scheme))
        .map_or(value, |_| &value[scheme.len()..])
}

/// A label for an address or a phone, from its types: the first that says
/// more than "this is an email" or "this is preferred".
fn type_label(property: &Property) -> Option<String> {
    property
        .param("TYPE")
        .map(str::to_ascii_lowercase)
        .find(|kind| !matches!(kind.as_str(), "pref" | "internet" | "x400" | "voice" | ""))
}

/// Apple's own label: `_$!<Work>!$_` is a standard one, anything else the person's words.
fn apple_label(text: &str) -> Option<String> {
    let text = text.trim();
    match text.strip_prefix("_$!<").and_then(|rest| rest.strip_suffix(">!$_")) {
        Some(standard) => filled(standard.to_ascii_lowercase()),
        None => filled(text.to_owned()),
    }
}

/// How preferred a value is: 1 (most) to 100, then those that do not say.
fn preference(property: &Property) -> u8 {
    let pref = property
        .param("PREF")
        .find_map(|value| value.trim().parse::<u8>().ok())
        .filter(|rank| (1..=100).contains(rank));
    match pref {
        Some(rank) => rank,
        None if property.has_type("pref") => 1,
        None => 101,
    }
}

/// The picture a `PHOTO` holds, if it is one Regards shows.
fn photo(property: &Property) -> Option<Photo> {
    let base64 = property
        .param("ENCODING")
        .any(|encoding| encoding.eq_ignore_ascii_case("b") || encoding.eq_ignore_ascii_case("BASE64"));
    let text = property.text();
    let bytes = if base64 {
        base64_decode(&text)?
    } else {
        // A URI; some writers escape its commas (`data:image/jpeg;base64\,…`).
        let uri: String = unescape(text.trim());
        if uri.get(..5).is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:")) {
            let (head, payload) = uri[5..].split_once(',')?;
            if !head.to_ascii_lowercase().ends_with(";base64") {
                return None;
            }
            base64_decode(payload)?
        } else if uri
            .get(..8)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
        {
            return Some(Photo::Link(uri));
        } else {
            return None;
        }
    };
    if bytes.len() > MAX_PHOTO {
        return None;
    }
    let media_type = image_type(&bytes)?;
    Some(Photo::Inline { media_type, bytes })
}

/// The picture's type, by its first bytes; only kinds a page shows safely.
pub fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() > 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

fn kind(text: &str) -> Kind {
    match text.trim().to_ascii_lowercase().as_str() {
        "group" => Kind::Group,
        "org" => Kind::Organization,
        "location" => Kind::Location,
        _ => Kind::Individual,
    }
}

/// What a card has said so far.
#[derive(Default)]
struct Builder {
    card: Card,
    formatted_name: Option<String>,
    structured_name: Option<String>,
    /// `X-ABShowAs:COMPANY`.
    company: bool,
    /// Each address with its group, preference and order, before Apple's labels are known.
    emails: Vec<(Option<String>, u8, Email)>,
    phones: Vec<(Option<String>, u8, Phone)>,
    addresses: Vec<(Option<String>, u8, Address)>,
    /// `item1` → its `X-ABLabel`.
    labels: Vec<(String, String)>,
}

impl Builder {
    fn add(&mut self, property: Property) {
        let card = &mut self.card;
        match property.name.as_str() {
            "FN" => {
                if self.formatted_name.is_none() {
                    self.formatted_name = filled(unescape(&property.text()));
                }
            }
            "N" => {
                if self.structured_name.is_none() {
                    // Family; given; additional; prefixes; suffixes.
                    let parts = components(&property.text());
                    let at = |index: usize| parts.get(index).map(String::as_str).unwrap_or_default();
                    let ordered = [at(3), at(1), at(2), at(0), at(4)];
                    self.structured_name = filled(
                        ordered
                            .iter()
                            .filter(|part| !part.is_empty())
                            .copied()
                            .collect::<Vec<_>>()
                            .join(" "),
                    );
                }
            }
            "NICKNAME" if card.nickname.is_none() => {
                card.nickname = split_escaped(&property.text(), ',')
                    .into_iter()
                    .find_map(|nickname| filled(unescape(nickname)));
            }
            "ORG" if card.organization.is_none() => {
                card.organization = components(&property.text()).into_iter().find(|part| !part.is_empty());
            }
            "TITLE" if card.title.is_none() => card.title = filled(unescape(&property.text())),
            "UID" if card.uid.is_none() => {
                card.uid = filled(strip_scheme(unescape(&property.text()).trim(), "urn:uuid:").to_owned());
            }
            "KIND" | "X-ADDRESSBOOKSERVER-KIND" => card.kind = kind(&property.text()),
            "MEMBER" | "X-ADDRESSBOOKSERVER-MEMBER" => {
                if let Some(member) = filled(strip_scheme(unescape(&property.text()).trim(), "urn:uuid:").to_owned()) {
                    card.members.push(member);
                }
            }
            "CATEGORIES" => {
                for category in split_escaped(&property.text(), ',') {
                    if let Some(category) = filled(unescape(category))
                        && !card.categories.contains(&category)
                    {
                        card.categories.push(category);
                    }
                }
            }
            "EMAIL" => {
                let text = unescape(&property.text());
                let address = strip_scheme(text.trim(), "mailto:").trim();
                if address.contains('@') && !address.contains(char::is_whitespace) {
                    let email = Email {
                        address: address.to_owned(),
                        label: type_label(&property),
                    };
                    self.emails.push((property.group.clone(), preference(&property), email));
                }
            }
            "ADR" => {
                // Post office box; extended; street; locality; region; postal code; country.
                let parts = components(&property.text());
                let at = |index: usize| parts.get(index).map(String::as_str).unwrap_or_default();
                let street = [at(0), at(1), at(2)]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                let town = [at(5), at(3)]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                let text = [street.as_str(), town.as_str(), at(4), at(6)]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join(", ");
                if let Some(text) = filled(text) {
                    let address = Address {
                        text,
                        label: type_label(&property),
                    };
                    self.addresses
                        .push((property.group.clone(), preference(&property), address));
                }
            }
            "TEL" => {
                let text = unescape(&property.text());
                if let Some(number) = filled(strip_scheme(text.trim(), "tel:").to_owned()) {
                    let phone = Phone {
                        number,
                        label: type_label(&property),
                    };
                    self.phones.push((property.group.clone(), preference(&property), phone));
                }
            }
            "PHOTO" if card.photo.is_none() => card.photo = photo(&property),
            "X-ABSHOWAS" => self.company = property.text().trim().eq_ignore_ascii_case("COMPANY"),
            "X-ABLABEL" => {
                if let (Some(group), Some(label)) = (property.group.clone(), apple_label(&unescape(&property.text()))) {
                    self.labels.push((group, label));
                }
            }
            _ => {}
        }
    }

    fn finish(mut self) -> Card {
        let labels = self.labels;
        let label_of = |group: &Option<String>| {
            group
                .as_ref()
                .and_then(|group| labels.iter().find(|(own, _)| own == group))
                .map(|(_, label)| label.clone())
        };
        // Stable: among equals, the card's own order.
        self.emails.sort_by_key(|(_, rank, _)| *rank);
        for (group, _, mut email) in self.emails {
            if let Some(label) = label_of(&group) {
                email.label = Some(label);
            }
            let known = self
                .card
                .emails
                .iter()
                .any(|own| own.address.eq_ignore_ascii_case(&email.address));
            if !known {
                self.card.emails.push(email);
            }
        }
        self.phones.sort_by_key(|(_, rank, _)| *rank);
        for (group, _, mut phone) in self.phones {
            if let Some(label) = label_of(&group) {
                phone.label = Some(label);
            }
            self.card.phones.push(phone);
        }
        self.addresses.sort_by_key(|(_, rank, _)| *rank);
        for (group, _, mut address) in self.addresses {
            if let Some(label) = label_of(&group) {
                address.label = Some(label);
            }
            self.card.addresses.push(address);
        }
        // Some servers write the address as the name when there is none.
        let is_an_address = |name: &String| {
            self.card
                .emails
                .iter()
                .any(|email| email.address.eq_ignore_ascii_case(name))
        };
        // Apple's company cards are named by the company.
        let company = self.company.then(|| self.card.organization.clone()).flatten();
        self.card.name = company
            .or(self.formatted_name.filter(|name| !is_an_address(name)))
            .or(self.structured_name)
            .or_else(|| self.card.organization.clone());
        self.card
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_split_into_its_cards() {
        let file = b"\xEF\xBB\xBFBEGIN:VCARD\r\nVERSION:2.1\r\nFN:Lena\r\nAGENT:\r\nBEGIN:VCARD\r\nFN:Her assistant\r\nEND:VCARD\r\nEND:VCARD\r\n\
            not a card\r\n\
            begin:vcard\nFN:Sam\nend:vcard\n\
            BEGIN:VCARD\r\nFN:Cut short";
        let cards = split(file);
        assert_eq!(cards.len(), 3);
        assert!(
            cards[0].ends_with(b"END:VCARD\r\nEND:VCARD\r\n"),
            "the inner card stays in the outer"
        );
        assert_eq!(cards[1], b"begin:vcard\nFN:Sam\nend:vcard\n");
        assert_eq!(cards[2], b"BEGIN:VCARD\r\nFN:Cut short");
        let names: Vec<Option<String>> = cards.iter().map(|card| parse(card).remove(0).name).collect();
        assert_eq!(
            names,
            [Some("Lena".into()), Some("Sam".into()), Some("Cut short".into())]
        );
    }

    #[test]
    fn a_utf16_file_is_read_as_utf8() {
        let text = "BEGIN:VCARD\r\nFN:Zoë 陈\r\nEND:VCARD\r\n";
        let little: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        let big: Vec<u8> = [0xFE, 0xFF]
            .into_iter()
            .chain(text.encode_utf16().flat_map(u16::to_be_bytes))
            .collect();
        assert_eq!(&*file_text(&little), text.as_bytes());
        assert_eq!(&*file_text(&big), text.as_bytes());
        assert_eq!(&*file_text(text.as_bytes()), text.as_bytes(), "UTF-8 is left as it is");
    }

    /// A tiny JPEG's first bytes, as base64.
    const JPEG: &str = "/9j/4AAQSkZJRgABAQ==";

    fn one(source: &str) -> Card {
        let mut cards = parse(source.as_bytes());
        assert_eq!(cards.len(), 1, "{cards:?}");
        cards.remove(0)
    }

    #[test]
    fn a_card_as_an_android_sync_app_writes_it() {
        // The shape of a vCard 4.0 a phone's sync app sends: folded lines
        // (one in the middle of a word), an empty category, a photo as a
        // data: URI with an escaped comma.
        let card = one(&format!(
            "BEGIN:VCARD\r\nVERSION:4.0\r\nPRODID:+//IDN example.org//AccountManager/4.3.9 ez-vca\r\n rd/0.12.0\r\n\
UID:debcfc69-c315-4bee-80c7-7713488890f8\r\nFN:Camille Durand\r\nN:Durand;Camille;;;\r\n\
CATEGORIES:,family,Contacts Perso,Ami\r\n s,starred\r\nTEL;TYPE=cell:06 00 00 00 00\r\n\
EMAIL:camille@example.org\r\nEMAIL;TYPE=home:camille.durand@example.net\r\nEMAIL:CAMILLE@example.org\r\n\
ADR;TYPE=home:;;1\\, Rue de l'Exemple;Nantes;;44000;France\r\nBDAY:19780801\r\n\
PHOTO;VALUE=URI:data:image/jpeg;base64\\,{JPEG}\r\nREV:20261109T074339Z\r\nEND:VCARD\r\n"
        ));
        assert_eq!(card.uid.as_deref(), Some("debcfc69-c315-4bee-80c7-7713488890f8"));
        assert_eq!(card.name.as_deref(), Some("Camille Durand"));
        assert_eq!(card.categories, ["family", "Contacts Perso", "Amis", "starred"]);
        assert_eq!(
            card.addresses,
            [Address {
                text: "1, Rue de l'Exemple, 44000 Nantes, France".into(),
                label: Some("home".into()),
            }]
        );
        assert_eq!(
            card.emails,
            [
                Email {
                    address: "camille@example.org".into(),
                    label: None
                },
                Email {
                    address: "camille.durand@example.net".into(),
                    label: Some("home".into())
                },
            ],
            "the same address once"
        );
        assert_eq!(
            card.phones,
            [Phone {
                number: "06 00 00 00 00".into(),
                label: Some("cell".into())
            }]
        );
        let Some(Photo::Inline { media_type, bytes }) = card.photo else {
            panic!("no photo")
        };
        assert_eq!((media_type, &bytes[..3]), ("image/jpeg", &[0xFF, 0xD8, 0xFF][..]));
        assert_eq!(card.kind, Kind::Individual);
    }

    #[test]
    fn apple_labels_preferences_and_a_folded_base64_photo() {
        let card = one(&format!(
            "BEGIN:VCARD\nVERSION:3.0\nPRODID:-//Apple Inc.//iPhone OS 18.0//EN\nN:Okafor;Lena;;;\nFN:Lena Okafor\n\
ORG:Garden Club;Board\nTITLE:Treasurer\n\
item1.EMAIL;type=INTERNET:lena@example.net\nitem1.X-ABLabel:_$!<Other>!$_\n\
item2.EMAIL;type=INTERNET;type=pref:lena@garden.example\nitem2.X-ABLabel:Bureau\n\
EMAIL;type=INTERNET;type=WORK:l.okafor@work.example\n\
item3.TEL:+41 22 000 00 00\nitem3.X-ABLabel:_$!<Mobile>!$_\n\
PHOTO;ENCODING=b;TYPE=JPEG:{}\n  {}\nEND:VCARD\n",
            &JPEG[..10],
            &JPEG[10..]
        ));
        assert_eq!(card.organization.as_deref(), Some("Garden Club"));
        assert_eq!(card.title.as_deref(), Some("Treasurer"));
        let emails: Vec<(&str, Option<&str>)> = card
            .emails
            .iter()
            .map(|email| (email.address.as_str(), email.label.as_deref()))
            .collect();
        assert_eq!(
            emails,
            [
                ("lena@garden.example", Some("Bureau")),
                ("lena@example.net", Some("other")),
                ("l.okafor@work.example", Some("work")),
            ],
            "the preferred one first, Apple's labels over the types"
        );
        assert_eq!(card.phones[0].label.as_deref(), Some("mobile"));
        assert!(
            matches!(
                card.photo,
                Some(Photo::Inline {
                    media_type: "image/jpeg",
                    ..
                })
            ),
            "{:?}",
            card.photo
        );
    }

    #[test]
    fn vcard_2_1_quoted_printable_charsets_and_bare_types() {
        let card = one("BEGIN:VCARD\r\nVERSION:2.1\r\n\
N;CHARSET=ISO-8859-1;ENCODING=QUOTED-PRINTABLE:M=FCller;J=FC=\r\nrgen;;;\r\n\
TEL;CELL;VOICE:+49 30 0000000\r\nEMAIL;INTERNET;PREF:juergen@example.de\r\n\
NOTE;ENCODING=QUOTED-PRINTABLE:Line one=0D=0A=\r\nline two\r\n\
PHOTO;ENCODING=BASE64;TYPE=JPEG:/9j/4AAQ\r\nSkZJRgABAQ==\r\n\r\nEND:VCARD\r\n");
        assert_eq!(card.name.as_deref(), Some("Jürgen Müller"), "from N, as no FN");
        assert_eq!(card.phones[0].label.as_deref(), Some("cell"));
        assert_eq!(card.emails[0].address, "juergen@example.de");
        assert!(
            matches!(card.photo, Some(Photo::Inline { .. })),
            "unindented base64 continues"
        );
    }

    #[test]
    fn a_fold_that_cuts_a_character_and_text_that_is_not_utf_8() {
        let mut source = b"BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Zo\xC3\r\n \xAB Martin\r\nEND:VCARD\r\n".to_vec();
        assert_eq!(parse(&source)[0].name.as_deref(), Some("Zoë Martin"));
        source = b"BEGIN:VCARD\nFN:Fran\xE7oise\nEND:VCARD".to_vec();
        assert_eq!(parse(&source)[0].name.as_deref(), Some("Françoise"), "Windows-1252");
    }

    #[test]
    fn groups_in_vcard_4_and_in_apple_s_way() {
        let cards = parse(
            b"BEGIN:VCARD\nVERSION:4.0\nKIND:group\nFN:Garden club\nMEMBER:urn:uuid:aaa\nMEMBER:mailto:sam@example.org\nEND:VCARD\n\
BEGIN:VCARD\nVERSION:3.0\nFN:Family\nX-ADDRESSBOOKSERVER-KIND:group\nX-ADDRESSBOOKSERVER-MEMBER:urn:uuid:bbb\nEND:VCARD\n\
BEGIN:VCARD\nVERSION:4.0\nUID:urn:uuid:aaa\nFN:Lena\nEND:VCARD\n",
        );
        assert_eq!(cards.len(), 3);
        assert_eq!(cards[0].kind, Kind::Group);
        assert_eq!(cards[0].members, ["aaa", "mailto:sam@example.org"]);
        assert_eq!(
            (cards[1].kind, cards[1].members.as_slice()),
            (Kind::Group, &["bbb".to_owned()][..])
        );
        assert_eq!(
            cards[2].uid.as_deref(),
            Some("aaa"),
            "urn:uuid: left out, to match members"
        );
    }

    #[test]
    fn escapes_quoted_parameters_and_uris() {
        let card = one(
            "BEGIN:VCARD\nVERSION:4.0\nFN:Durand\\, Camille\nNICKNAME:Cam\\,ille,Cami\n\
TEL;VALUE=uri;TYPE=\"work,voice\";PREF=1:tel:+41-22-000-00-00\nTEL;TYPE=home:+41 22 111 11 11\n\
EMAIL;TYPE=work;PREF=2:mailto:camille@work.example\nEMAIL;PREF=1;X-NOTE=\"a;b:c\":camille@example.org\n\
item1.EMAIL;TYPE=\"x^'y\":other@example.org\nEND:VCARD",
        );
        assert_eq!(card.name.as_deref(), Some("Durand, Camille"));
        assert_eq!(card.nickname.as_deref(), Some("Cam,ille"));
        assert_eq!(card.phones[0].number, "+41-22-000-00-00");
        assert_eq!(card.phones[0].label.as_deref(), Some("work"));
        let addresses: Vec<&str> = card.emails.iter().map(|email| email.address.as_str()).collect();
        assert_eq!(
            addresses,
            ["camille@example.org", "camille@work.example", "other@example.org"]
        );
        assert_eq!(card.emails[2].label.as_deref(), Some("x\"y"), "RFC 6868 caret escape");
    }

    #[test]
    fn what_to_call_a_card() {
        let name = |source: &str| one(source).name;
        assert_eq!(
            name("BEGIN:VCARD\nFN:sam@example.org\nN:Rivera;Sam;;Dr.;\nEMAIL:sam@example.org\nEND:VCARD"),
            Some("Dr. Sam Rivera".into()),
            "an address as the name is no name"
        );
        assert_eq!(
            name("BEGIN:VCARD\nFN: \nORG:Garden Club\nEND:VCARD"),
            Some("Garden Club".into())
        );
        assert_eq!(
            name("BEGIN:VCARD\nFN:Lena Okafor\nORG:Garden Club;Board\nX-ABShowAs:COMPANY\nEND:VCARD"),
            Some("Garden Club".into()),
            "Apple's company card"
        );
        assert_eq!(name("BEGIN:VCARD\nEMAIL:x@example.org\nEND:VCARD"), None);
    }

    #[test]
    fn lenient_with_what_real_files_hold() {
        // A byte-order mark, a nested AGENT card, a card cut short.
        let cards = parse(
            "\u{feff}BEGIN:VCARD\nVERSION:2.1\nFN:Boss\nAGENT:\nBEGIN:VCARD\nFN:Assistant\nEMAIL:assist@example.org\nEND:VCARD\n\
EMAIL:boss@example.org\nEND:VCARD\nnot a card line\nBEGIN:VCARD\nFN:Cut short\nEMAIL:cut@example.org"
                .as_bytes(),
        );
        assert_eq!(cards.len(), 2, "{cards:?}");
        assert_eq!(cards[0].name.as_deref(), Some("Boss"));
        assert_eq!(cards[0].emails.len(), 1, "not the agent's address");
        assert_eq!(cards[1].name.as_deref(), Some("Cut short"));
        assert!(parse(b"").is_empty());
        assert!(parse(b"BEGIN:VCALENDAR\nEND:VCALENDAR").is_empty());
    }

    #[test]
    fn only_safe_pictures_of_a_sensible_size() {
        let photo = |line: &str| one(&format!("BEGIN:VCARD\nFN:A\n{line}\nEND:VCARD")).photo;
        assert_eq!(
            photo("PHOTO;MEDIATYPE=image/png:https://example.org/a.png"),
            Some(Photo::Link("https://example.org/a.png".into()))
        );
        assert_eq!(photo("PHOTO:http://example.org/a.png"), None, "not over plain HTTP");
        let svg = crate::encoding::base64(b"<svg onload='x'/>");
        assert_eq!(photo(&format!("PHOTO:data:image/svg+xml;base64,{svg}")), None);
        let big = crate::encoding::base64(&[[0xFF, 0xD8, 0xFF].as_slice(), &vec![0; MAX_PHOTO]].concat());
        assert_eq!(photo(&format!("PHOTO;ENCODING=b:{big}")), None);
        let png = crate::encoding::base64(b"\x89PNG\r\n\x1a\nrest");
        assert!(
            matches!(
                photo(&format!("PHOTO;ENCODING=b;TYPE=JPEG:{png}")),
                Some(Photo::Inline {
                    media_type: "image/png",
                    ..
                })
            ),
            "the bytes say what it is, not the type"
        );
    }
}

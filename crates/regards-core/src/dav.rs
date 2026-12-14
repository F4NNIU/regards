//! WebDAV for contacts (CardDAV, RFC 6352): the XML Regards sends, and the
//! multistatus answers (RFC 4918 §13) it reads. No network here; see the
//! daemon's `carddav` for the requests.
//!
//! Properties are matched by their local name only: some servers answer
//! in the wrong namespace (Cyrus), and no two properties Regards reads
//! share a local name.

use quick_xml::events::Event;

/// Where the account is (RFC 5397) and, if the address asked is already
/// one, what it is. Asked of the address the person gave.
pub const PROPFIND_START: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:" xmlns:card="urn:ietf:params:xml:ns:carddav" xmlns:cs="http://calendarserver.org/ns/">
  <d:prop>
    <d:current-user-principal/>
    <card:addressbook-home-set/>
    <d:resourcetype/>
    <d:displayname/>
  </d:prop>
</d:propfind>"#;

/// Where the account's address books are (RFC 6352 §7.1.1).
pub const PROPFIND_HOME: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:" xmlns:card="urn:ietf:params:xml:ns:carddav">
  <d:prop>
    <card:addressbook-home-set/>
  </d:prop>
</d:propfind>"#;

/// An address book's name and how to tell its changes: asked of the
/// books in a home (Depth 1), or of one book (Depth 0).
pub const PROPFIND_BOOKS: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:" xmlns:cs="http://calendarserver.org/ns/">
  <d:prop>
    <d:resourcetype/>
    <d:displayname/>
    <cs:getctag/>
    <d:sync-token/>
    <d:supported-report-set/>
  </d:prop>
</d:propfind>"#;

/// Every card's ETag (Depth 1): for servers that cannot say what changed.
pub const PROPFIND_ETAGS: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:">
  <d:prop>
    <d:resourcetype/>
    <d:getetag/>
  </d:prop>
</d:propfind>"#;

/// What changed since `token` (RFC 6578); an empty token asks for everything.
pub fn sync_collection(token: Option<&str>) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<d:sync-collection xmlns:d="DAV:">
  <d:sync-token>{}</d:sync-token>
  <d:sync-level>1</d:sync-level>
  <d:prop>
    <d:getetag/>
  </d:prop>
</d:sync-collection>"#,
        escape(token.unwrap_or_default())
    )
}

/// These cards, with their ETags (RFC 6352 §8.7).
pub fn addressbook_multiget(hrefs: &[&str]) -> String {
    let mut body = String::from(
        r#"<?xml version="1.0" encoding="utf-8"?>
<card:addressbook-multiget xmlns:d="DAV:" xmlns:card="urn:ietf:params:xml:ns:carddav">
  <d:prop>
    <d:getetag/>
    <card:address-data/>
  </d:prop>
"#,
    );
    for href in hrefs {
        body.push_str("  <d:href>");
        body.push_str(&escape(href));
        body.push_str("</d:href>\n");
    }
    body.push_str("</card:addressbook-multiget>");
    body
}

/// Text for an XML element.
fn escape(text: &str) -> String {
    quick_xml::escape::escape(text).into_owned()
}

/// Providers whose contacts server Regards knows: by the address's domain
/// or the account's IMAP host (a domain of one's own at the provider), where
/// to start looking.
const KNOWN: &[(&[&str], &[&str], &str)] = &[
    (
        &["icloud.com", "me.com", "mac.com"],
        &["imap.mail.me.com"],
        "https://contacts.icloud.com/",
    ),
    (
        &["fastmail.com", "fastmail.fm"],
        &["imap.fastmail.com"],
        "https://carddav.fastmail.com/",
    ),
    (
        &["ik.me", "ikmail.com", "etik.com", "infomaniak.com"],
        &["mail.infomaniak.com"],
        "https://sync.infomaniak.com/",
    ),
    (&["mailbox.org"], &["imap.mailbox.org"], "https://dav.mailbox.org/"),
    (&["posteo.de", "posteo.net"], &["posteo.de"], "https://posteo.de:8443/"),
    (
        &["gmx.de", "gmx.net", "gmx.at", "gmx.ch"],
        &["imap.gmx.net"],
        "https://carddav.gmx.net/",
    ),
    (&["web.de"], &["imap.web.de"], "https://carddav.web.de/"),
    (
        &["zohomail.com", "zoho.com"],
        &["imap.zoho.com"],
        "https://contacts.zoho.com/",
    ),
    (
        &["zohomail.eu", "zoho.eu"],
        &["imap.zoho.eu"],
        "https://contacts.zoho.eu/",
    ),
];

/// Providers with no contacts server Regards can use, by their name.
const NONE: &[(&[&str], &[&str], &str)] = &[
    (
        &["outlook.com", "hotmail.com", "live.com", "msn.com"],
        &["outlook.office365.com", "imap-mail.outlook.com"],
        "Microsoft",
    ),
    // CardDAV only with its own OAuth permission, not asked for yet.
    (&["gmail.com", "googlemail.com"], &["imap.gmail.com"], "Google"),
    (
        &["proton.me", "protonmail.com", "protonmail.ch", "pm.me"],
        &[],
        "Proton",
    ),
    (
        &[
            "tuta.com",
            "tutanota.com",
            "tutanota.de",
            "tutamail.com",
            "tuta.io",
            "keemail.me",
        ],
        &[],
        "Tuta",
    ),
    (
        &["yahoo.com", "ymail.com", "rocketmail.com"],
        &["imap.mail.yahoo.com"],
        "Yahoo",
    ),
];

fn provider<'a>(table: &'a [(&[&str], &[&str], &str)], domain: &str, imap_host: &str) -> Option<&'a str> {
    let (domain, imap_host) = (
        domain.trim().to_ascii_lowercase(),
        imap_host.trim().to_ascii_lowercase(),
    );
    table
        .iter()
        .find(|(domains, hosts, _)| domains.contains(&domain.as_str()) || hosts.contains(&imap_host.as_str()))
        .map(|(_, _, value)| *value)
}

/// The contacts server of a provider Regards knows, for an address's
/// domain and its IMAP host.
pub fn known_server(domain: &str, imap_host: &str) -> Option<&'static str> {
    provider(KNOWN, domain, imap_host)
}

/// The provider's name, when it offers no contacts server Regards can use.
pub fn no_carddav(domain: &str, imap_host: &str) -> Option<&'static str> {
    provider(NONE, domain, imap_host)
}

/// A multistatus answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Multistatus {
    pub responses: Vec<Response>,
    /// The token to ask with next time (a `sync-collection` answer).
    pub sync_token: Option<String>,
}

/// One `<response>`: a resource and what it said about it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Response {
    /// As the server wrote it: a path, or a full address.
    pub href: String,
    /// The response's own status, when it gives one instead of properties:
    /// 404 for a card removed (RFC 6578), 507 for an answer cut short.
    pub status: Option<u16>,
    /// The properties found (a 2xx `propstat`); those not found are left out.
    pub props: Props,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Props {
    /// The local names in `resourcetype`: `collection`, `addressbook`, `principal`…
    pub resource_types: Vec<String>,
    pub display_name: Option<String>,
    pub ctag: Option<String>,
    pub etag: Option<String>,
    pub sync_token: Option<String>,
    /// The reports it supports: `sync-collection`, `addressbook-multiget`…
    pub reports: Vec<String>,
    pub current_user_principal: Option<String>,
    pub addressbook_home_set: Vec<String>,
    /// The vCard, for a multiget.
    pub address_data: Option<String>,
}

impl Props {
    pub fn is_address_book(&self) -> bool {
        self.resource_types.iter().any(|kind| kind == "addressbook")
    }

    pub fn is_collection(&self) -> bool {
        self.resource_types.iter().any(|kind| kind == "collection")
    }

    pub fn supports(&self, report: &str) -> bool {
        self.reports.iter().any(|own| own == report)
    }
}

/// `HTTP/1.1 404 Not Found` → 404.
fn status_code(line: &str) -> Option<u16> {
    line.split_whitespace().nth(1)?.parse().ok()
}

/// Whether an error answer says the sync token is no longer good (RFC 6578 §3.2).
pub fn is_invalid_token_error(body: &[u8]) -> bool {
    String::from_utf8_lossy(body).contains("valid-sync-token")
}

/// A multistatus answer read, or `None` if it is not one.
pub fn parse_multistatus(xml: &str) -> Option<Multistatus> {
    /// Where text being read goes.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Field {
        Href,
        ResponseStatus,
        PropstatStatus,
        DisplayName,
        Ctag,
        Etag,
        SyncToken,
        TopSyncToken,
        AddressData,
        PrincipalHref,
        HomeHref,
    }

    let mut reader = quick_xml::Reader::from_str(xml);
    let mut found = Multistatus::default();
    let mut seen_multistatus = false;
    // The element names open, by local name.
    let mut path: Vec<String> = Vec::new();
    let mut response: Option<Response> = None;
    // The propstat being read: its properties and status, kept only if 2xx.
    let mut propstat: Option<(Props, Option<u16>)> = None;
    let mut field: Option<Field> = None;
    let mut text = String::new();
    loop {
        let event = reader.read_event().ok()?;
        match event {
            Event::Start(ref tag) | Event::Empty(ref tag) => {
                let name = tag.local_name().as_ref().to_owned();
                let empty = matches!(event, Event::Empty(_));
                let parent = path.last().map(String::as_str);
                match name.as_str() {
                    "multistatus" => seen_multistatus = true,
                    "response" if parent == Some("multistatus") => response = Some(Response::default()),
                    "propstat" if response.is_some() => propstat = Some((Props::default(), None)),
                    _ => {}
                }
                let in_prop = path.iter().any(|open| open == "prop") && propstat.is_some();
                let next = match (name.as_str(), parent) {
                    ("href", Some("response")) => Some(Field::Href),
                    ("status", Some("response")) => Some(Field::ResponseStatus),
                    ("status", Some("propstat")) => Some(Field::PropstatStatus),
                    ("sync-token", Some("multistatus")) => Some(Field::TopSyncToken),
                    ("href", Some("current-user-principal")) if in_prop => Some(Field::PrincipalHref),
                    ("href", Some("addressbook-home-set")) if in_prop => Some(Field::HomeHref),
                    ("displayname", Some("prop")) if in_prop => Some(Field::DisplayName),
                    ("getctag", Some("prop")) if in_prop => Some(Field::Ctag),
                    ("getetag", Some("prop")) if in_prop => Some(Field::Etag),
                    ("sync-token", Some("prop")) if in_prop => Some(Field::SyncToken),
                    ("address-data", Some("prop")) if in_prop => Some(Field::AddressData),
                    _ => None,
                };
                if in_prop {
                    let props = &mut propstat.as_mut().expect("in a propstat").0;
                    if parent == Some("resourcetype") {
                        props.resource_types.push(name.clone());
                    } else if parent == Some("report") && path.iter().any(|open| open == "supported-report-set") {
                        props.reports.push(name.clone());
                    }
                }
                if empty {
                    // `<d:getetag/>`: a property with no text.
                    field = None;
                } else {
                    if next.is_some() {
                        text.clear();
                    }
                    field = next.or(field);
                    path.push(name);
                }
            }
            Event::Text(ref content) => {
                if field.is_some() {
                    text.push_str(&content.xml10_content());
                }
            }
            Event::CData(ref content) => {
                if field.is_some() {
                    text.push_str(content.as_ref());
                }
            }
            Event::GeneralRef(ref reference) => {
                if field.is_some() {
                    let entity = format!("&{};", reference.xml10_content());
                    if let Ok(resolved) = quick_xml::escape::unescape(&entity) {
                        text.push_str(&resolved);
                    }
                }
            }
            Event::End(ref tag) => {
                let name = tag.local_name().as_ref().to_owned();
                if let Some(done) = field.filter(|_| field_ends(&name)) {
                    let value = std::mem::take(&mut text);
                    let trimmed = value.trim().to_owned();
                    let props = propstat.as_mut().map(|(props, _)| props);
                    match (done, props) {
                        (Field::Href, _) => {
                            if let Some(response) = response.as_mut().filter(|response| response.href.is_empty()) {
                                response.href = trimmed;
                            }
                        }
                        (Field::ResponseStatus, _) => {
                            if let Some(response) = response.as_mut() {
                                response.status = status_code(&trimmed);
                            }
                        }
                        (Field::PropstatStatus, _) => {
                            if let Some((_, status)) = propstat.as_mut() {
                                *status = status_code(&trimmed);
                            }
                        }
                        (Field::TopSyncToken, _) => found.sync_token = Some(trimmed).filter(|token| !token.is_empty()),
                        (Field::PrincipalHref, Some(props)) => props.current_user_principal = Some(trimmed),
                        (Field::HomeHref, Some(props)) => props.addressbook_home_set.push(trimmed),
                        (Field::DisplayName, Some(props)) => props.display_name = Some(trimmed),
                        (Field::Ctag, Some(props)) => props.ctag = Some(trimmed),
                        (Field::Etag, Some(props)) => props.etag = Some(trimmed),
                        (Field::SyncToken, Some(props)) => props.sync_token = Some(trimmed),
                        // The card exactly as sent: no trimming inside it.
                        (Field::AddressData, Some(props)) => props.address_data = Some(value),
                        _ => {}
                    }
                    field = None;
                }
                match name.as_str() {
                    "propstat" => {
                        if let (Some((props, status)), Some(response)) = (propstat.take(), response.as_mut()) {
                            // Without a status, take the properties as found.
                            if status.is_none_or(|code| (200..300).contains(&code)) {
                                merge(&mut response.props, props);
                            }
                        }
                    }
                    "response" => {
                        if let Some(response) = response.take().filter(|response| !response.href.is_empty()) {
                            found.responses.push(response);
                        }
                    }
                    _ => {}
                }
                path.pop();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    seen_multistatus.then_some(found)
}

/// Whether the element ending is one whose text was being read (and not
/// a child of it, as `<href>` in `<current-user-principal>`).
fn field_ends(name: &str) -> bool {
    matches!(
        name,
        "href" | "status" | "sync-token" | "displayname" | "getctag" | "getetag" | "address-data"
    )
}

/// Properties of two 2xx propstats of one response, together.
fn merge(into: &mut Props, from: Props) {
    into.resource_types.extend(from.resource_types);
    into.reports.extend(from.reports);
    into.addressbook_home_set.extend(from.addressbook_home_set);
    into.display_name = into.display_name.take().or(from.display_name);
    into.ctag = into.ctag.take().or(from.ctag);
    into.etag = into.etag.take().or(from.etag);
    into.sync_token = into.sync_token.take().or(from.sync_token);
    into.current_user_principal = into.current_user_principal.take().or(from.current_user_principal);
    into.address_data = into.address_data.take().or(from.address_data);
}

/// An `ETag` without the weak marker and quotes: `W/"a1"` and `"a1"` are `a1`.
pub fn bare_etag(etag: &str) -> &str {
    let etag = etag.trim();
    let etag = etag.strip_prefix("W/").unwrap_or(etag);
    etag.trim_matches('"')
}

/// Nextcloud's books that the server makes for itself: every user of the
/// server (`z-server-generated--system`), or apps' own.
pub fn is_generated_book(href: &str) -> bool {
    href.trim_end_matches('/')
        .rsplit('/')
        .next()
        .is_some_and(|last| last.starts_with("z-server-generated--") || last.starts_with("z-app-generated--"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn providers_are_known_by_the_address_or_the_server() {
        assert_eq!(
            known_server("icloud.com", "imap.mail.me.com"),
            Some("https://contacts.icloud.com/")
        );
        assert_eq!(
            known_server("example.ch", "Mail.Infomaniak.com"),
            Some("https://sync.infomaniak.com/"),
            "a domain of one's own at Infomaniak"
        );
        assert_eq!(known_server("example.org", "imap.example.org"), None);
        assert_eq!(no_carddav("example.ch", "outlook.office365.com"), Some("Microsoft"));
        assert_eq!(no_carddav("PROTON.ME", ""), Some("Proton"));
        assert_eq!(no_carddav("example.org", "imap.example.org"), None);
    }

    #[test]
    fn where_the_account_and_its_books_are() {
        let answer = parse_multistatus(
            r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:" xmlns:card="urn:ietf:params:xml:ns:carddav">
 <d:response>
  <d:href>/dav/</d:href>
  <d:propstat>
   <d:prop>
    <d:current-user-principal><d:href>/dav/principals/lena/</d:href></d:current-user-principal>
    <d:resourcetype><d:collection/></d:resourcetype>
   </d:prop>
   <d:status>HTTP/1.1 200 OK</d:status>
  </d:propstat>
  <d:propstat>
   <d:prop><card:addressbook-home-set/><d:displayname/></d:prop>
   <d:status>HTTP/1.1 404 Not Found</d:status>
  </d:propstat>
 </d:response>
</d:multistatus>"#,
        )
        .unwrap();
        let props = &answer.responses[0].props;
        assert_eq!(answer.responses[0].href, "/dav/");
        assert_eq!(props.current_user_principal.as_deref(), Some("/dav/principals/lena/"));
        assert!(props.is_collection() && !props.is_address_book());
        assert_eq!(props.display_name, None, "not found is not empty");

        let home = parse_multistatus(
            r#"<multistatus xmlns="DAV:"><response><href>/dav/principals/lena/</href><propstat><prop>
<addressbook-home-set xmlns="urn:ietf:params:xml:ns:carddav"><href>https://p42-contacts.example.com/1234/carddavhome/</href></addressbook-home-set>
</prop><status>HTTP/1.1 200 OK</status></propstat></response></multistatus>"#,
        )
        .unwrap();
        assert_eq!(
            home.responses[0].props.addressbook_home_set,
            ["https://p42-contacts.example.com/1234/carddavhome/"]
        );
    }

    #[test]
    fn address_books_say_how_to_tell_their_changes() {
        let answer = parse_multistatus(
            r#"<d:multistatus xmlns:d="DAV:" xmlns:cs="http://calendarserver.org/ns/" xmlns:card="urn:ietf:params:xml:ns:carddav">
<d:response><d:href>/dav/addressbooks/lena/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
<d:response><d:href>/dav/addressbooks/lena/contacts/</d:href><d:propstat><d:prop>
 <d:resourcetype><d:collection/><card:addressbook/></d:resourcetype>
 <d:displayname>Contacts &amp; friends</d:displayname>
 <cs:getctag>"ct-7"</cs:getctag>
 <d:sync-token>https://example.org/ns/sync/7</d:sync-token>
 <d:supported-report-set>
  <d:supported-report><d:report><card:addressbook-multiget/></d:report></d:supported-report>
  <d:supported-report><d:report><d:sync-collection/></d:report></d:supported-report>
 </d:supported-report-set>
</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
<d:response><d:href>/dav/addressbooks/lena/z-server-generated--system/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><card:addressbook/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
</d:multistatus>"#,
        )
        .unwrap();
        assert_eq!(answer.responses.len(), 3);
        let book = &answer.responses[1];
        assert!(book.props.is_address_book());
        assert_eq!(book.props.display_name.as_deref(), Some("Contacts & friends"));
        assert_eq!(book.props.ctag.as_deref(), Some("\"ct-7\""));
        assert_eq!(book.props.sync_token.as_deref(), Some("https://example.org/ns/sync/7"));
        assert!(book.props.supports("sync-collection") && book.props.supports("addressbook-multiget"));
        assert!(!answer.responses[0].props.is_address_book());
        assert!(is_generated_book(&answer.responses[2].href));
        assert!(!is_generated_book(&book.href));
    }

    #[test]
    fn changes_removed_cards_and_the_next_token() {
        let answer = parse_multistatus(
            r#"<d:multistatus xmlns:d="DAV:">
<d:response><d:href>/dav/c/a.vcf</d:href><d:propstat><d:prop><d:getetag>W/"e1"</d:getetag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
<d:response><d:href>/dav/c/gone.vcf</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response>
<d:sync-token>tok-8</d:sync-token>
</d:multistatus>"#,
        )
        .unwrap();
        assert_eq!(answer.sync_token.as_deref(), Some("tok-8"));
        assert_eq!(answer.responses[0].props.etag.as_deref().map(bare_etag), Some("e1"));
        assert_eq!(answer.responses[1].status, Some(404));
        assert_eq!(answer.responses[1].props, Props::default());
    }

    #[test]
    fn cards_come_whole_with_entities_and_cdata() {
        let answer = parse_multistatus(
            "<d:multistatus xmlns:d=\"DAV:\" xmlns:card=\"urn:ietf:params:xml:ns:carddav\">\
<d:response><d:href>/c/1.vcf</d:href><d:propstat><d:prop><d:getetag>\"1\"</d:getetag>\
<card:address-data>BEGIN:VCARD\r\nFN:Smith &amp; Co &lt;ltd&gt;\r\nEND:VCARD\r\n</card:address-data>\
</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>\
<d:response><d:href>/c/2.vcf</d:href><d:propstat><d:prop>\
<card:address-data><![CDATA[BEGIN:VCARD\nFN:A <b>\nEND:VCARD\n]]></card:address-data>\
</d:prop></d:propstat></d:response></d:multistatus>",
        )
        .unwrap();
        let card = answer.responses[0].props.address_data.as_deref().unwrap();
        assert!(card.contains("FN:Smith & Co <ltd>"), "{card:?}");
        assert!(card.starts_with("BEGIN:VCARD"));
        assert_eq!(
            answer.responses[1].props.address_data.as_deref(),
            Some("BEGIN:VCARD\nFN:A <b>\nEND:VCARD\n"),
            "a propstat without status counts as found"
        );
    }

    #[test]
    fn what_is_not_a_multistatus() {
        assert_eq!(parse_multistatus("<html><body>Login</body></html>"), None);
        assert_eq!(parse_multistatus("not xml at all <<"), None);
        assert!(is_invalid_token_error(
            br#"<d:error xmlns:d="DAV:"><d:valid-sync-token/></d:error>"#
        ));
    }

    #[test]
    fn requests_escape_what_they_carry() {
        let multiget = addressbook_multiget(&["/c/a&b.vcf", "/c/2.vcf"]);
        assert!(multiget.contains("<d:href>/c/a&amp;b.vcf</d:href>"), "{multiget}");
        assert!(sync_collection(None).contains("<d:sync-token></d:sync-token>"));
        assert!(sync_collection(Some("a<b")).contains("<d:sync-token>a&lt;b</d:sync-token>"));
        for body in [PROPFIND_START, PROPFIND_HOME, PROPFIND_BOOKS, PROPFIND_ETAGS] {
            let mut reader = quick_xml::Reader::from_str(body);
            while !matches!(reader.read_event().expect("well formed"), Event::Eof) {}
        }
    }

    #[test]
    fn etags_without_their_marks() {
        assert_eq!(bare_etag("W/\"abc\""), "abc");
        assert_eq!(bare_etag(" \"abc\" "), "abc");
        assert_eq!(bare_etag("abc"), "abc");
    }
}

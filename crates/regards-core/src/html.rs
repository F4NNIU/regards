//! HTML mail, made safe to show (ADR-0006 §4).
//!
//! This is the first of three layers. Sanitising with `ammonia` removes
//! scripts, event handlers, forms, frames and dangerous links; inline
//! (`cid:`) images become `data:` URIs; remote images are removed unless the
//! reader allows them. The desktop then serves the result with a strict CSP
//! inside a sandboxed iframe without scripts.
//!
//! The frame cannot leave the app, so web links can be pointed back at its
//! host instead (`links`): `<prefix><percent-encoded URL>`, opened in a hidden
//! frame inside the document ([`LINK_TARGET`]) so the message stays in view
//! whatever the host answers. The host then opens the URL in the browser.

use crate::encoding::base64;
use ammonia::{Builder, UrlRelative};
use mail_parser::{MessageParser, MimeHeaders};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Inline images larger than this are left out.
const MAX_INLINE_IMAGE: usize = 2 * 1024 * 1024;
/// At most this much inline image data per message.
const MAX_INLINE_TOTAL: usize = 10 * 1024 * 1024;

/// Base styles: mail is designed for a light background, whatever the app
/// theme (the desktop darkens the whole page when asked). The folded quoted
/// history ([`fold_quotes`]) shows as a small "•••" pill.
const FRAME_STYLE: &str = "html{color-scheme:light}body{margin:0;padding:16px;\
    font:15px/1.5 system-ui,-apple-system,'Segoe UI',Roboto,sans-serif;color:#1d1d1b;\
    background:#fff;overflow-wrap:anywhere}img{max-width:100%;height:auto}\
    details.regards-quote>summary{list-style:none;display:inline-block;margin:8px 0;padding:0 9px;\
    border-radius:9px;background:#e9eae8;color:#5c605d;font-size:13px;line-height:19px;cursor:pointer}\
    details.regards-quote>summary::-webkit-details-marker{display:none}\
    details.regards-quote[open]>summary{margin-bottom:4px}";

/// The hidden frame that rewritten links open in (see the module docs).
pub const LINK_TARGET: &str = "regards-links";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    /// A complete document, ready to serve.
    pub html: String,
    /// Remote images (and other remote resources) that were removed.
    pub blocked_remote: usize,
}

/// The sanitised HTML version of a message, or `None` if it has none. With
/// `links`, web links become `<links><percent-encoded URL>`.
pub fn render(raw: &[u8], allow_remote: bool, links: Option<&str>) -> Option<Rendered> {
    render_with(raw, allow_remote, links, false)
}

/// [`render`]; with `clean_links`, links lose their tracking parameters ([`clean_link`]).
pub fn render_with(raw: &[u8], allow_remote: bool, links: Option<&str>, clean_links: bool) -> Option<Rendered> {
    let message = MessageParser::default().parse(raw)?;
    let part = message.html_part(0).filter(|part| part.is_text_html())?;
    let html = part.text_contents()?;
    if start_tags(html) > MAX_TAGS {
        let text = message.body_text(0).unwrap_or_default();
        return Some(Rendered {
            html: document(
                "",
                &format!(
                    "<p><em>This message's formatting is too complex to show safely, so here is its text.</em></p>\
                     <pre style=\"white-space:pre-wrap\">{}</pre>",
                    escape(&text)
                ),
            ),
            blocked_remote: 0,
        });
    }

    let mut inline = HashMap::new();
    let mut total = 0;
    for attachment in message.attachments() {
        let (Some(cid), Some(content_type)) = (attachment.content_id(), attachment.content_type()) else {
            continue;
        };
        if !content_type.ctype().eq_ignore_ascii_case("image") {
            continue;
        }
        let bytes = attachment.contents();
        if bytes.len() > MAX_INLINE_IMAGE || total + bytes.len() > MAX_INLINE_TOTAL {
            continue;
        }
        total += bytes.len();
        let mime = format!("image/{}", content_type.subtype().unwrap_or("png").to_ascii_lowercase());
        let key = cid.trim_matches(|c| c == '<' || c == '>').to_owned();
        inline.insert(key, format!("data:{mime};base64,{}", base64(bytes)));
    }

    let (body, blocked_remote) = sanitize(html, allow_remote, &inline, links, clean_links);
    let body = fold_quotes(&body);
    // The message's own <base> and frames were removed; these are ours.
    let html = if links.is_some() {
        document(
            &format!("<base target=\"{LINK_TARGET}\">"),
            &format!("{body}<iframe name=\"{LINK_TARGET}\" hidden></iframe>"),
        )
    } else {
        document("", &body)
    };
    Some(Rendered { html, blocked_remote })
}

/// Formatting a message written in Regards may carry: text styles, lists,
/// quotes, headings, web or mail links, a colour, highlight, font or size on
/// some text (those the composer offers), a paragraph's indent, simple
/// tables, and its own images (`cid:`, sent with it), at a size. Everything
/// else (scripts, other styles, images from the web, frames, forms, event
/// handlers) is removed before sending.
pub fn sanitize_outgoing(html: &str) -> String {
    written(html, Pictures::Attached)
}

/// A signature's formatting, as [`sanitize_outgoing`] keeps a message's,
/// its pictures embedded instead: `data:` PNG, JPEG, GIF or WebP, each
/// [`SIGNATURE_PICTURE_MAX`] bytes of base64 at most. They become the
/// message's own images when the signature goes into one.
pub fn sanitize_signature(html: &str) -> String {
    written(html, Pictures::Embedded)
}

/// Base64 characters a signature's picture may have at most.
pub const SIGNATURE_PICTURE_MAX: usize = 256 * 1024;

/// Where written HTML's pictures may come from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pictures {
    /// The message's own images, by Content-ID.
    Attached,
    /// Inside the HTML, as a signature keeps them.
    Embedded,
}

/// A `data:` URI of a picture a signature may embed.
fn embedded_picture(value: &str) -> bool {
    ["image/png", "image/jpeg", "image/gif", "image/webp"]
        .iter()
        .any(|mime| {
            value
                .strip_prefix("data:")
                .and_then(|rest| rest.strip_prefix(mime))
                .and_then(|rest| rest.strip_prefix(";base64,"))
                .is_some_and(|data| {
                    data.len() <= SIGNATURE_PICTURE_MAX
                        && data.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b))
                })
        })
}

fn written(html: &str, pictures: Pictures) -> String {
    let clean = Builder::empty()
        .add_tags([
            "p",
            "br",
            "strong",
            "b",
            "em",
            "i",
            "u",
            "s",
            "a",
            "ul",
            "ol",
            "li",
            "blockquote",
            "code",
            "pre",
            "h1",
            "h2",
            "h3",
            "hr",
            "img",
            "span",
            "table",
            "thead",
            "tbody",
            "tr",
            "th",
            "td",
        ])
        .add_tag_attributes("a", ["href"])
        .add_tag_attributes("img", ["src", "alt", "width", "height"])
        .add_tag_attributes("span", ["style"])
        // A paragraph's or heading's indent.
        .add_tag_attributes("p", ["style"])
        .add_tag_attributes("h1", ["style"])
        .add_tag_attributes("h2", ["style"])
        .add_tag_attributes("h3", ["style"])
        // A table's lines, as mail programs draw them without styles.
        .add_tag_attributes("table", ["border", "cellpadding", "cellspacing"])
        .add_tag_attributes("th", ["colspan", "rowspan"])
        .add_tag_attributes("td", ["colspan", "rowspan"])
        // `type="cite"`: quoted history, which readers fold (fold_quotes).
        .add_tag_attributes("blockquote", ["type"])
        .add_url_schemes(["http", "https", "mailto", "cid", "data"])
        // An image is one of the message's own, never fetched from the web.
        .attribute_filter(move |element, attribute, value| match (element, attribute) {
            ("img", "src") if pictures == Pictures::Attached && !value.starts_with("cid:") => None,
            ("img", "src") if pictures == Pictures::Embedded && !embedded_picture(value) => None,
            ("img", "width" | "height") => pixels(value).map(Into::into),
            ("a", "href") if value.starts_with("data:") => None,
            ("span", "style") => text_style(value).map(Into::into),
            ("p" | "h1" | "h2" | "h3", "style") => indent(value).map(Into::into),
            ("table", _) => small_number(value, 0, 20).map(Into::into),
            ("th" | "td", _) => small_number(value, 1, 99).map(Into::into),
            ("blockquote", "type") if value != "cite" => None,
            ("a", "href") if value.starts_with("cid:") => None,
            _ => Some(value.into()),
        })
        .url_relative(UrlRelative::Deny)
        .link_rel(None)
        .strip_comments(true)
        .clean(html)
        .to_string();
    without_empty_images(&clean)
}

/// An image's width or height as whole pixels, 1 to 9999; `None` otherwise.
fn pixels(value: &str) -> Option<String> {
    let value = value.trim();
    let whole = (1..=4).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit());
    (whole && value.parse::<u16>().is_ok_and(|n| n > 0)).then(|| value.to_owned())
}

/// The fonts the composer offers, as mail carries them.
pub const FONT_FAMILIES: [&str; 3] = [
    "Arial, Helvetica, sans-serif",
    "Georgia, 'Times New Roman', serif",
    "'Courier New', Courier, monospace",
];

/// The text sizes the composer offers besides the reader's own.
pub const FONT_SIZES: [&str; 3] = ["12px", "18px", "24px"];

/// Of a span's style, only its text colour and highlight, each a six-digit
/// hex colour, and its font and size, as the composer offers them; `None`
/// when nothing is left.
fn text_style(style: &str) -> Option<String> {
    let kept: Vec<String> = style
        .split(';')
        .filter_map(|declaration| {
            let (name, value) = declaration.split_once(':')?;
            let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
            let hex = value.len() == 7 && value.starts_with('#') && value[1..].bytes().all(|b| b.is_ascii_hexdigit());
            match name.as_str() {
                "color" | "background-color" if hex => Some(format!("{name}: {}", value.to_ascii_lowercase())),
                "font-family" => FONT_FAMILIES
                    .iter()
                    .find(|font| font.eq_ignore_ascii_case(value))
                    .map(|font| format!("font-family: {font}")),
                "font-size" => FONT_SIZES
                    .contains(&value.to_ascii_lowercase().as_str())
                    .then(|| format!("font-size: {}", value.to_ascii_lowercase())),
                _ => None,
            }
        })
        .collect();
    (!kept.is_empty()).then(|| kept.join("; "))
}

/// Of a paragraph's style, only its indent: one to four steps of 40 pixels.
fn indent(style: &str) -> Option<String> {
    style.split(';').find_map(|declaration| {
        let (name, value) = declaration.split_once(':')?;
        let pixels = value.trim().to_ascii_lowercase();
        (name.trim().eq_ignore_ascii_case("margin-left")
            && ["40px", "80px", "120px", "160px"].contains(&pixels.as_str()))
        .then(|| format!("margin-left: {pixels}"))
    })
}

/// A whole number from `least` to `most`, as written; `None` otherwise.
fn small_number(value: &str, least: u8, most: u8) -> Option<String> {
    let value = value.trim();
    let number = (value.len() <= 2 && value.bytes().all(|b| b.is_ascii_digit()))
        .then(|| value.parse::<u8>().ok())
        .flatten()?;
    (least..=most).contains(&number).then(|| number.to_string())
}

/// Tags that make a `div` a box around content rather than a line of it.
const BOX_TAGS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "center",
    "dd",
    "details",
    "dl",
    "dt",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "li",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tr",
    "ul",
];

/// Whether `name` is one of the boxes above.
fn is_box(name: &str) -> bool {
    BOX_TAGS.iter().any(|tag| name.eq_ignore_ascii_case(tag))
}

/// A tag where one starts: its whole text, its name, and its shape.
struct Tag<'a> {
    text: &'a str,
    name: &'a str,
    closing: bool,
    self_closing: bool,
}

impl<'a> Tag<'a> {
    /// The tag `html` starts with, if it starts with one.
    fn at(html: &'a str) -> Option<Self> {
        let bytes = html.as_bytes();
        if bytes.first() != Some(&b'<') {
            return None;
        }
        let closing = bytes.get(1) == Some(&b'/');
        let from = if closing { 2 } else { 1 };
        let mut name_to = from;
        while bytes
            .get(name_to)
            .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'-')
        {
            name_to += 1;
        }
        if name_to == from {
            return None;
        }
        // The tag ends at the first `>` outside a quoted value.
        let mut quote = None;
        let mut to = None;
        for (index, byte) in bytes.iter().enumerate().skip(name_to) {
            match (quote, byte) {
                (None, b'"' | b'\'') => quote = Some(*byte),
                (Some(open), close) if open == *close => quote = None,
                (None, b'>') => {
                    to = Some(index + 1);
                    break;
                }
                _ => {}
            }
        }
        let text = &html[..to?];
        let self_closing = !closing && text.trim_end_matches('>').trim_end().ends_with('/');
        Some(Tag {
            text,
            name: &html[from..name_to],
            closing,
            self_closing,
        })
    }

    /// What follows the name: a tag's attributes, or nothing.
    fn attributes(&self) -> &'a str {
        if self.closing {
            return "";
        }
        let end = self.text.len().saturating_sub(1);
        let rest = &self.text[(1 + self.name.len()).min(end)..end];
        rest.strip_suffix('/').unwrap_or(rest)
    }
}

/// Where `needle` first appears in `html`, whatever the case.
fn find_ignore_case(html: &str, needle: &str) -> Option<usize> {
    html.as_bytes()
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
}

/// Where the closing tag of `name` ends, searching from `from`.
fn closing_tag(html: &str, from: usize, name: &str) -> Option<usize> {
    let needle = format!("</{name}");
    let at = from + find_ignore_case(html.get(from..)?, &needle)?;
    Some(at + html[at..].find('>')? + 1)
}

/// A message's lines shaped with `<div>` alone become paragraphs: QQ Mail
/// writes a whole message as stacked divs (Gmail and Outlook partly so), and
/// the sanitiser keeps no `div`, so a quote of such a message would come out
/// as one line.
///
/// A `div` that holds lines of text is one line, and its tag becomes a
/// paragraph's, keeping what followed its name. A `div` that holds boxes (a
/// paragraph, a table, a list, another div) is layout: its tag is dropped and
/// what it holds stays. Renaming those too would nest `<p>` in `<p>`, which
/// HTML closes early, and every box would leave an empty paragraph behind: a
/// blank line the message never had.
fn divs_to_paragraphs(html: &str) -> String {
    if !html
        .as_bytes()
        .windows(4)
        .any(|window| window.eq_ignore_ascii_case(b"<div"))
    {
        return html.to_owned();
    }
    let mut out = String::with_capacity(html.len());
    // Of each div still open: whether it is a line of the message.
    let mut lines: Vec<bool> = Vec::new();
    let mut at = 0;
    while let Some(found) = html[at..].find('<') {
        let start = at + found;
        let rest = &html[start..];
        out.push_str(&html[at..start]);
        if rest.starts_with("<!--") {
            let end = rest.find("-->").map_or(rest.len(), |end| end + 3);
            out.push_str(&rest[..end]);
            at = start + end;
            continue;
        }
        let Some(tag) = Tag::at(rest) else {
            out.push('<');
            at = start + 1;
            continue;
        };
        at = start + tag.text.len();
        if tag.name.eq_ignore_ascii_case("div") {
            if tag.closing {
                if lines.pop() == Some(true) {
                    out.push_str("</p>");
                }
            } else if tag.self_closing {
                out.push_str("<p");
                out.push_str(tag.attributes());
                out.push_str("></p>");
            } else {
                let line = !holds_a_box(html, at);
                if line {
                    out.push_str("<p");
                    out.push_str(tag.attributes());
                    out.push('>');
                }
                lines.push(line);
            }
            continue;
        }
        let verbatim = tag.name.eq_ignore_ascii_case("script") || tag.name.eq_ignore_ascii_case("style");
        if !tag.closing && verbatim {
            // What they hold is not markup: kept as it is, whatever it says.
            let end = closing_tag(rest, tag.text.len(), tag.name).unwrap_or(rest.len());
            out.push_str(&rest[..end]);
            at = start + end;
            continue;
        }
        out.push_str(tag.text);
    }
    out.push_str(&html[at..]);
    // A div left open ends where the message does.
    for line in lines.iter().rev() {
        if *line {
            out.push_str("</p>");
        }
    }
    out
}

/// Whether what starts at `from` holds boxes, up to the end of the div being
/// read. A div inside is a box itself, so nesting is seen at once: the
/// content of a line is read twice at most, and that of a box hardly at all.
fn holds_a_box(html: &str, from: usize) -> bool {
    let mut at = from;
    while let Some(found) = html[at..].find('<') {
        let start = at + found;
        let rest = &html[start..];
        if rest.starts_with("<!--") {
            at = start + rest.find("-->").map_or(rest.len(), |end| end + 3);
            continue;
        }
        let Some(tag) = Tag::at(rest) else {
            at = start + 1;
            continue;
        };
        at = start + tag.text.len();
        if tag.name.eq_ignore_ascii_case("div") {
            if tag.closing {
                return false;
            }
            if !tag.self_closing {
                return true;
            }
            continue;
        }
        let verbatim = tag.name.eq_ignore_ascii_case("script") || tag.name.eq_ignore_ascii_case("style");
        if !tag.closing && verbatim {
            at = closing_tag(rest, tag.text.len(), tag.name).map_or(at, |end| start + end);
            continue;
        }
        if !tag.closing && is_box(tag.name) {
            return true;
        }
    }
    false
}

/// A paragraph holding nothing but a `<br>` is a blank line. As an empty
/// paragraph it is the same line, and the composer deletes it with one
/// backspace rather than two. A break left at the very end of the message
/// says nothing either: nothing follows it, so it goes.
pub fn without_lone_breaks(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut at = 0;
    while let Some(found) = html[at..].find("<p") {
        let start = at + found;
        let Some(tag) = Tag::at(&html[start..]) else {
            out.push_str(&html[at..start + 1]);
            at = start + 1;
            continue;
        };
        if tag.closing || !tag.name.eq_ignore_ascii_case("p") {
            out.push_str(&html[at..start + tag.text.len()]);
            at = start + tag.text.len();
            continue;
        }
        let body_at = start + tag.text.len();
        let Some(len) = find_ignore_case(&html[body_at..], "</p>") else {
            break;
        };
        out.push_str(&html[at..start]);
        if matches!(html[body_at..body_at + len].trim(), "<br>" | "<br/>" | "<br />") {
            out.push_str("<p");
            out.push_str(tag.attributes());
            out.push_str("></p>");
        } else {
            out.push_str(&html[start..body_at + len + 4]);
        }
        at = body_at + len + 4;
    }
    out.push_str(&html[at..]);
    // A break at the very end says nothing: nothing comes after it.
    loop {
        let end = out.trim_end().len();
        let cut = ["<br>", "<br/>", "<br />"]
            .iter()
            .find_map(|break_tag| out[..end].strip_suffix(break_tag));
        match cut.map(str::len) {
            Some(len) => out.truncate(len),
            None => break,
        }
    }
    out
}

/// The message's HTML as a reader elsewhere sees it: an empty paragraph
/// becomes one holding a break. The composer keeps a blank line as
/// `<p></p>`, and its own view draws the line by adding a break that is
/// not in the document; a reader elsewhere gives an empty block no
/// height, so the line the author left disappears. The break gives the
/// paragraph its line, as mail programs write one. Only the HTML part
/// carries this: the plain part keeps the blank line already ([`to_text`]
/// reads a `</p>` as a line), and a quote strips the breaks again
/// ([`without_lone_breaks`]), so the editor still counts one backspace.
pub fn lone_breaks(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut at = 0;
    while let Some(found) = html[at..].find("<p") {
        let start = at + found;
        let Some(tag) = Tag::at(&html[start..]) else {
            out.push_str(&html[at..start + 1]);
            at = start + 1;
            continue;
        };
        if tag.closing || !tag.name.eq_ignore_ascii_case("p") {
            out.push_str(&html[at..start + tag.text.len()]);
            at = start + tag.text.len();
            continue;
        }
        let body_at = start + tag.text.len();
        let Some(len) = find_ignore_case(&html[body_at..], "</p>") else {
            break;
        };
        out.push_str(&html[at..body_at]);
        if html[body_at..body_at + len].trim().is_empty() {
            // Nothing, or nothing but space: the line is the break alone.
            out.push_str("<br>");
        } else {
            out.push_str(&html[body_at..body_at + len]);
        }
        out.push_str("</p>");
        at = body_at + len + 4;
    }
    out.push_str(&html[at..]);
    out
}

/// The space between the message's paragraphs, headings and lists: a reader
/// elsewhere gives its own, a line's worth, so every paragraph reads as if
/// a blank line stood around it, and a blank line ([`lone_breaks`]) as two.
/// The message says the spacing itself: none. Lines then stand as the
/// author left them, and what the reader's margin would have added is
/// nothing. The indent a paragraph keeps (`indent`) is written again
/// beside the margin, which comes first, so the step wins.
pub fn without_paragraph_margins(html: &str) -> String {
    const SPACED: [&str; 6] = ["p", "h1", "h2", "h3", "ul", "ol"];
    let mut out = String::with_capacity(html.len());
    let mut at = 0;
    while let Some(found) = html[at..].find('<') {
        let start = at + found;
        out.push_str(&html[at..start]);
        let rest = &html[start..];
        let Some(tag) = Tag::at(rest) else {
            out.push('<');
            at = start + 1;
            continue;
        };
        at = start + tag.text.len();
        if tag.closing || !SPACED.iter().any(|name| tag.name.eq_ignore_ascii_case(name)) {
            out.push_str(tag.text);
            continue;
        }
        // What the sanitiser lets one of these carry is a style at most:
        // a paragraph's indent. Rebuilt, nothing else is lost.
        out.push('<');
        out.push_str(tag.name);
        match kept_indent(tag.attributes()) {
            Some(indent) => out.push_str(&format!(" style=\"margin: 0; {indent}\"")),
            None => out.push_str(" style=\"margin: 0\""),
        }
        if tag.self_closing {
            out.push_str(&format!("></{}>", tag.name));
        } else {
            out.push('>');
        }
    }
    out.push_str(&html[at..]);
    out
}

/// The indent a paragraph's attributes keep, if there is one: the only
/// style the sanitiser leaves a paragraph (`indent`).
fn kept_indent(attributes: &str) -> Option<String> {
    let from = find_ignore_case(attributes, "style=\"")? + "style=\"".len();
    let to = from + attributes.get(from..)?.find('"')?;
    indent(&attributes[from..to])
}

/// A message's HTML, to quote under a reply or a forward: as
/// [`sanitize_outgoing`] keeps formatting, without its pictures (a forward
/// carries them as files), with the lines a `<div>`-shaped message keeps
/// ([`divs_to_paragraphs`]), and with a blank line an empty paragraph rather
/// than one holding a break ([`without_lone_breaks`]). `None` when it has no
/// HTML version.
pub fn quotable(raw: &[u8]) -> Option<String> {
    let message = MessageParser::default().parse(raw)?;
    let part = message.html_part(0).filter(|part| part.is_text_html())?;
    let html = part.text_contents()?;
    if start_tags(html) > MAX_TAGS {
        return None;
    }
    let kept = sanitize_outgoing(&divs_to_paragraphs(html));
    let mut out = String::with_capacity(kept.len());
    let mut rest = kept.as_str();
    while let Some(at) = rest.find("<img") {
        out.push_str(&rest[..at]);
        rest = rest[at..].find('>').map_or("", |end| &rest[at + end + 1..]);
    }
    out.push_str(rest);
    Some(without_lone_breaks(&out))
}

/// Images left without a source (it was from the web) are taken out. The
/// sanitiser's output is regular: attributes quoted, tags well formed.
fn without_empty_images(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find("<img") {
        out.push_str(&rest[..at]);
        let tag_end = rest[at..].find('>').map_or(rest.len(), |end| at + end + 1);
        let tag = &rest[at..tag_end];
        if tag.contains(" src=\"") {
            out.push_str(tag);
        }
        rest = &rest[tag_end..];
    }
    out.push_str(rest);
    out
}

/// The plain-text version of written HTML, for the `text/plain` part.
pub fn to_text(html: &str) -> String {
    mail_parser::decoders::html::html_to_text(html)
}

/// A complete frame document around sanitised `body`.
fn document(head: &str, body: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">{head}<style>{FRAME_STYLE}</style></head>\
         <body>{body}</body></html>"
    )
}

/// More start tags than this and the HTML is not shown. Parsing and
/// sanitising cost grows with the square of the nesting depth, which a hostile
/// message can make as large as its tag count: 20,000 nested elements took
/// 0.7 s, 200,000 (a 1 MB message) would take over a minute. Real mail stays
/// far below; at this limit the worst case is about 0.4 s.
const MAX_TAGS: usize = 15_000;

fn start_tags(html: &str) -> usize {
    html.as_bytes()
        .windows(2)
        .filter(|pair| pair[0] == b'<' && pair[1].is_ascii_alphabetic())
        .count()
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

/// Sanitise an HTML fragment; returns it and how many remote resources were removed.
pub fn sanitize(
    html: &str,
    allow_remote: bool,
    inline: &HashMap<String, String>,
    links: Option<&str>,
    clean_links: bool,
) -> (String, usize) {
    let blocked = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&blocked);
    let inline = Arc::new(inline.clone());
    let links = links.map(str::to_owned);
    let clean = Builder::default()
        .add_tags(["style", "font"])
        // Mail layout leans on presentational attributes; none of them can run code.
        .add_generic_attributes([
            "style",
            "class",
            "align",
            "valign",
            "width",
            "height",
            "bgcolor",
            "color",
            "border",
            "cellpadding",
            "cellspacing",
            "dir",
            "lang",
            "title",
            "background",
            // Kept only where they mark quoted history (QUOTE_IDS), for fold_quotes.
            "id",
        ])
        .add_tag_attributes("font", ["face", "size", "color"])
        // `type="cite"` marks quoted history (Apple Mail, Thunderbird).
        .add_tag_attributes("blockquote", ["type"])
        .rm_clean_content_tags(["style"])
        .add_url_schemes(["cid", "data"])
        .url_relative(UrlRelative::Deny)
        // `noopener` would stop links reaching the named link frame. Rewritten
        // links only lead back to the host, and the frame can open no windows.
        .link_rel(if links.is_some() {
            None
        } else {
            Some("noopener noreferrer")
        })
        .strip_comments(true)
        .attribute_filter(move |element, attribute, value| {
            let lower = value.trim_start().to_ascii_lowercase();
            match attribute {
                "src" | "background" => {
                    if let Some(cid) = lower.strip_prefix("cid:") {
                        // Content-IDs compare case-sensitively in the map; try both forms.
                        let original = &value.trim_start()[4..];
                        return inline
                            .get(original)
                            .or_else(|| inline.get(cid))
                            .map(|uri| Cow::Owned(uri.clone()));
                    }
                    if lower.starts_with("data:") {
                        // Only images may be embedded.
                        return (element == "img" && lower.starts_with("data:image/")).then(|| value.into());
                    }
                    if lower.starts_with("http:") || lower.starts_with("https:") {
                        if allow_remote {
                            return Some(value.into());
                        }
                        counter.fetch_add(1, Ordering::Relaxed);
                        return None;
                    }
                    None
                }
                // Only ordinary links: no data: or cid: targets.
                "href" => {
                    if lower.starts_with("http:") || lower.starts_with("https:") {
                        let target = if clean_links {
                            clean_link(value.trim())
                        } else {
                            value.trim().to_owned()
                        };
                        return Some(match &links {
                            Some(prefix) => Cow::Owned(format!("{prefix}{}", percent_encode(&target))),
                            None => Cow::Owned(target),
                        });
                    }
                    lower.starts_with("mailto:").then(|| value.into())
                }
                "id" => QUOTE_IDS.contains(&value).then(|| value.into()),
                "type" if element == "blockquote" => (lower == "cite").then(|| value.into()),
                _ => Some(value.into()),
            }
        })
        .clean(html)
        .to_string();
    let count = blocked.load(Ordering::Relaxed);
    (clean, count)
}

/// Classes mail clients put on the quoted history of a reply (Gmail, Yahoo,
/// Proton; Thunderbird's "… wrote:" line before its quote).
const QUOTE_CLASSES: &[&str] = &["gmail_quote", "yahoo_quoted", "protonmail_quote", "moz-cite-prefix"];
/// Where Outlook starts the quoted history: everything after it is quoted.
const QUOTE_IDS: &[&str] = &["divRplyFwdMsg", "appendonsend"];
/// How a forwarded message begins, in the languages mail clients write it
/// in: that is what was sent, not history, and stays open.
const FORWARDED: &[&str] = &[
    "forwarded message",
    "message transféré",
    "weitergeleitete nachricht",
    "mensaje reenviado",
    "messaggio inoltrato",
    // Outlook's header of a forward.
    "subject: fw:",
    "subject: fwd:",
    "objet : tr :",
    "objet : tr:",
    "betreff: wg:",
];

/// The quoted history at the end of a reply, folded behind "•••" (a
/// `<details>`, so it opens without a script). Only when something was
/// written above it and nothing below (not a reply written between quotes),
/// and not a forward. `html` is the sanitiser's output: tags well formed,
/// attributes in double quotes.
fn fold_quotes(html: &str) -> String {
    let Some((start, end)) = quoted_history(html) else {
        return html.to_owned();
    };
    let quote = &html[start..end];
    let opening = visible_text(quote)
        .split_whitespace()
        .take(80)
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if !has_text(&html[..start]) || has_text(&html[end..]) || FORWARDED.iter().any(|f| opening.contains(f)) {
        return html.to_owned();
    }
    format!(
        "{}<details class=\"regards-quote\"><summary title=\"Show the quoted text\" aria-label=\"Show the quoted text\">\
         •••</summary>{quote}</details>{}",
        &html[..start],
        &html[end..]
    )
}

/// Where the first quoted history starts and ends.
fn quoted_history(html: &str) -> Option<(usize, usize)> {
    let mut at = 0;
    while let Some(found) = html[at..].find('<') {
        let start = at + found;
        let tag = start_tag(html, start)?;
        at = start + tag.len;
        let Some(name) = tag.name else { continue };
        let class = attribute(tag.text, "class");
        let classed = class.is_some_and(|class| class.split_whitespace().any(|c| QUOTE_CLASSES.contains(&c)));
        let cited = name == "blockquote" && attribute(tag.text, "type") == Some("cite");
        if attribute(tag.text, "id").is_some_and(|id| QUOTE_IDS.contains(&id)) {
            // Outlook: from here to the end.
            return Some((start, html.len()));
        }
        if !(classed || cited) {
            continue;
        }
        let mut end = element_end(html, start + tag.len, name)?;
        // Thunderbird: the "… wrote:" line, then the quote itself.
        if class.is_some_and(|class| class.split_whitespace().any(|c| c == "moz-cite-prefix")) {
            let next = end + (html.len() - end - html[end..].trim_start().len());
            if html[next..].starts_with("<blockquote") {
                let quote = start_tag(html, next)?;
                end = element_end(html, next + quote.len, "blockquote")?;
            }
        }
        return Some((start, end));
    }
    None
}

struct StartTag<'a> {
    /// `None` for end tags, comments and the like.
    name: Option<&'a str>,
    /// The whole tag, `<` to `>`.
    text: &'a str,
    len: usize,
}

/// The tag at `start` (a `<`), read up to its `>` outside quotes.
fn start_tag(html: &str, start: usize) -> Option<StartTag<'_>> {
    let rest = &html[start..];
    let mut quoted = false;
    let close = rest.char_indices().skip(1).find_map(|(i, c)| match c {
        '"' => {
            quoted = !quoted;
            None
        }
        '>' if !quoted => Some(i),
        _ => None,
    })?;
    let text = &rest[..=close];
    let name_end = text[1..]
        .find(|c: char| !c.is_ascii_alphanumeric())
        .map_or(text.len(), |i| i + 1);
    let name = &text[1..name_end];
    Some(StartTag {
        name: (!name.is_empty() && name.as_bytes()[0].is_ascii_alphabetic()).then_some(name),
        text,
        len: text.len(),
    })
}

/// An attribute's value in a start tag, as the sanitiser writes them.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let marker = format!(" {name}=\"");
    let from = tag.find(&marker)? + marker.len();
    let to = tag[from..].find('"')? + from;
    Some(&tag[from..to])
}

/// Just after the end tag that closes the `name` element whose content starts at `from`.
fn element_end(html: &str, from: usize, name: &str) -> Option<usize> {
    let (open, close) = (format!("<{name}"), format!("</{name}>"));
    let mut depth = 1;
    let mut at = from;
    loop {
        let next_close = html[at..].find(&close)? + at;
        // Other elements of the same name opened before it.
        let mut scan = at;
        while let Some(found) = html[scan..next_close].find(&open) {
            let begin = scan + found;
            let after = html.as_bytes().get(begin + open.len()).copied();
            if matches!(after, Some(b' ' | b'>' | b'/')) {
                depth += 1;
            }
            scan = begin + open.len();
        }
        depth -= 1;
        at = next_close + close.len();
        if depth == 0 {
            return Some(at);
        }
    }
}

/// The text of an HTML fragment: no tags, no style sheets, no entities.
fn visible_text(html: &str) -> String {
    let mut text = String::new();
    let mut rest = html;
    while !rest.is_empty() {
        if rest.starts_with("<style") {
            rest = rest.find("</style>").map_or("", |end| &rest[end + 8..]);
        } else if rest.starts_with('<') {
            rest = rest.find('>').map_or("", |end| &rest[end + 1..]);
        } else if rest.starts_with('&') {
            text.push(' ');
            rest = rest
                .find(';')
                .filter(|&end| end < 10)
                .map_or(&rest[1..], |end| &rest[end + 1..]);
        } else {
            let c = rest.chars().next().unwrap_or(' ');
            text.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    text
}

/// Whether a fragment says anything: letters or digits outside its tags.
fn has_text(html: &str) -> bool {
    visible_text(html).chars().any(char::is_alphanumeric)
}

/// Query parameters that only say who clicked and from which campaign
/// (ADR-0015 §4); `utm_` parameters too, whatever follows.
const TRACKING: &[&str] = &[
    "fbclid",
    "gclid",
    "dclid",
    "gbraid",
    "wbraid",
    "msclkid",
    "yclid",
    "ttclid",
    "twclid",
    "li_fat_id",
    "mc_cid",
    "mc_eid",
    "_hsenc",
    "_hsmi",
    "mkt_tok",
    "igshid",
    "oly_anon_id",
    "oly_enc_id",
    "vero_id",
    "vero_conv",
    "_kx",
];

/// A web link without its tracking parameters; the rest of it, the order
/// of what stays, and its `#fragment` are kept. It does not follow
/// redirects: a link through a click-counting address stays one.
pub fn clean_link(url: &str) -> String {
    let (before_fragment, fragment) = match url.split_once('#') {
        Some((rest, fragment)) => (rest, Some(fragment)),
        None => (url, None),
    };
    let Some((address, query)) = before_fragment.split_once('?') else {
        return url.to_owned();
    };
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| {
            let name = pair.split('=').next().unwrap_or("").to_ascii_lowercase();
            !pair.is_empty() && !name.starts_with("utm_") && !TRACKING.contains(&name.as_str())
        })
        .collect();
    let mut cleaned = address.to_owned();
    if !kept.is_empty() {
        cleaned.push('?');
        cleaned.push_str(&kept.join("&"));
    }
    if let Some(fragment) = fragment {
        cleaned.push('#');
        cleaned.push_str(fragment);
    }
    cleaned
}

/// Everything but unreserved characters (RFC 3986 §2.3) is encoded, so the
/// result is safe as one query parameter.
pub fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_headings_and_lists_go_out_without_margins() {
        let html = sanitize_outgoing(
            "<p>Hi</p><h2 style=\"margin-left: 80px\">A title</h2><ul><li>one</li></ul><blockquote><p>quote</p></blockquote>",
        );
        let sent = without_paragraph_margins(&html);
        assert!(sent.contains("<p style=\"margin: 0\">Hi</p>"), "{sent}");
        assert!(
            sent.contains("<h2 style=\"margin: 0; margin-left: 80px\">A title</h2>"),
            "{sent}"
        );
        assert!(sent.contains("<ul style=\"margin: 0\"><li>one</li></ul>"), "{sent}");
        // A quote's paragraphs are tight too; the quote itself keeps the
        // reader's own offset around it.
        assert!(
            sent.contains("<blockquote><p style=\"margin: 0\">quote</p></blockquote>"),
            "{sent}"
        );
    }

    #[test]
    fn a_blank_line_goes_out_with_a_break_and_comes_back_without_one() {
        let clean = sanitize_outgoing("<p>Hi</p><p></p><p>There</p>");
        let sent = lone_breaks(&clean);
        assert_eq!(sent, "<p>Hi</p><p><br></p><p>There</p>", "{clean}");
        // The plain part keeps the blank line already, read before the
        // breaks go in: a break and a paragraph close would each be a line.
        assert_eq!(to_text(&clean), "Hi\n\nThere\n");
        // Back for editing, the line is an empty paragraph again.
        assert_eq!(without_lone_breaks(&sent), clean);
    }

    #[test]
    fn lone_breaks_touch_only_empty_paragraphs() {
        let html =
            "<p style=\"margin-left: 40px\"></p><p>  </p><p>one<br>two</p><pre>x</pre><p><br></p><span>plain</span>";
        assert_eq!(
            lone_breaks(html),
            "<p style=\"margin-left: 40px\"><br></p><p><br></p><p>one<br>two</p><pre>x</pre><p><br></p><span>plain</span>"
        );
    }

    #[test]
    fn links_lose_their_tracking_but_nothing_else() {
        assert_eq!(
            clean_link("https://shop.example/item?id=7&utm_source=news&UTM_Medium=mail&fbclid=abc#reviews"),
            "https://shop.example/item?id=7#reviews"
        );
        assert_eq!(
            clean_link("https://example.test/?utm_campaign=x"),
            "https://example.test/"
        );
        assert_eq!(
            clean_link("https://example.test/a?b=1&c=d"),
            "https://example.test/a?b=1&c=d"
        );
        assert_eq!(clean_link("https://example.test/plain"), "https://example.test/plain");
        assert_eq!(
            clean_link("https://example.test/?mc_eid=1&q=utm_source"),
            "https://example.test/?q=utm_source"
        );
        let source = "<a href=\"https://example.test/a?utm_source=x&amp;b=1\">a</a>";
        let (kept, _) = sanitize(source, false, &HashMap::new(), None, false);
        assert!(kept.contains("utm_source"), "only when asked: {kept}");
        let (cleaned, _) = sanitize(source, false, &HashMap::new(), None, true);
        assert!(cleaned.contains("href=\"https://example.test/a?b=1\""), "{cleaned}");
    }

    #[test]
    fn a_message_carries_its_own_images_never_ones_from_the_web() {
        let written = r#"<p>Hi <img src="cid:lake@regards" alt="Lake"><img src="https://tracker.example/p.gif"><img src="data:image/png;base64,AAAA"> <a href="cid:x">x</a></p>"#;
        let clean = sanitize_outgoing(written);
        assert!(clean.contains(r#"<img src="cid:lake@regards" alt="Lake">"#), "{clean}");
        assert!(
            !clean.contains("tracker.example") && !clean.contains("data:"),
            "{clean}"
        );
        assert!(!clean.contains("href=\"cid:"), "{clean}");
    }

    fn clean(html: &str, allow_remote: bool) -> (String, usize) {
        sanitize(html, allow_remote, &HashMap::new(), None, false)
    }

    #[test]
    fn scripts_handlers_forms_and_frames_are_removed() {
        let (html, _) = clean(
            "<p onclick=\"steal()\">Hi</p><script>steal()</script>\
             <iframe src=\"https://evil.test\"></iframe><form action=\"https://evil.test\"><input name=p></form>\
             <object data=\"x\"></object><a href=\"javascript:steal()\">x</a><a href=\"data:text/html,hi\">y</a>",
            true,
        );
        for forbidden in [
            "onclick",
            "<script",
            "steal()",
            "<iframe",
            "<form",
            "<input",
            "<object",
            "javascript:",
            "data:text",
        ] {
            assert!(!html.contains(forbidden), "{forbidden} survived in {html}");
        }
        assert!(html.contains("<p>Hi</p>"));
    }

    #[test]
    fn remote_images_are_blocked_and_counted_unless_allowed() {
        let source = "<img src=\"https://tracker.test/pixel.gif\"><table background=\"http://cdn.test/bg.png\"><tr><td>x</td></tr></table>";
        let (blocked, count) = clean(source, false);
        assert_eq!(count, 2);
        assert!(!blocked.contains("tracker.test") && !blocked.contains("cdn.test"));
        let (allowed, count) = clean(source, true);
        assert_eq!(count, 0);
        assert!(allowed.contains("https://tracker.test/pixel.gif"));
    }

    #[test]
    fn styles_and_layout_survive_and_links_are_safe() {
        let (html, _) = clean(
            "<style>p { color: red }</style><table width=\"600\" bgcolor=\"#eee\"><tr><td style=\"padding:4px\">\
             <font face=\"Arial\">Hello</font> <a href=\"https://example.test\">site</a></td></tr></table>",
            false,
        );
        assert!(html.contains("<style>p { color: red }</style>"), "{html}");
        assert!(html.contains("width=\"600\"") && html.contains("style=\"padding:4px\""));
        assert!(html.contains("<font face=\"Arial\">"));
        assert!(html.contains("rel=\"noopener noreferrer\""));
    }

    #[test]
    fn inline_images_become_data_uris_and_other_data_is_refused() {
        let mut inline = HashMap::new();
        inline.insert("logo@example.test".to_owned(), "data:image/png;base64,AAAA".to_owned());
        let (html, _) = sanitize(
            "<img src=\"cid:logo@example.test\"><img src=\"cid:missing\"><img src=\"data:text/html;base64,PHNjcmlwdD4=\">",
            false,
            &inline,
            None,
            false,
        );
        assert!(html.contains("src=\"data:image/png;base64,AAAA\""), "{html}");
        assert!(!html.contains("cid:"));
        assert!(!html.contains("data:text"));
    }

    #[test]
    fn whole_messages_render_with_their_inline_images() {
        let raw = b"MIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=\"r\"\r\n\r\n\
            --r\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
            <p>Hi <img src=\"cid:pic@x\"> <img src=\"https://t.test/p.gif\"></p>\r\n\
            --r\r\nContent-Type: image/png\r\nContent-ID: <pic@x>\r\nContent-Transfer-Encoding: base64\r\n\r\n\
            iVBORw0KGgo=\r\n--r--\r\n";
        let rendered = render(raw, false, None).unwrap();
        assert_eq!(rendered.blocked_remote, 1);
        assert!(rendered.html.starts_with("<!doctype html>"));
        assert!(
            rendered.html.contains("data:image/png;base64,iVBORw0KGgo="),
            "{}",
            rendered.html
        );
        assert!(render(b"Content-Type: text/plain\r\n\r\nno html\r\n", false, None).is_none());
    }

    #[test]
    fn web_links_can_point_back_at_the_frame_host() {
        let source = "<a href=\"https://example.test/a?b=1&amp;c=d e\">site</a> <a href=\" HTTP://x.test\">x</a> \
             <a href=\"mailto:ada@example.test\">mail</a> <a href=\"javascript:steal()\">bad</a> \
             <a href=\"regards-mail://localhost/open?t=forged&amp;url=x\">forged</a>";
        let (html, _) = sanitize(
            source,
            false,
            &HashMap::new(),
            Some("regards-mail://localhost/open?t=k&url="),
            false,
        );
        // The attribute value was entity-decoded: `&amp;` is `&`, encoded here as %26.
        assert!(
            html.contains(
                "href=\"regards-mail://localhost/open?t=k&amp;url=https%3A%2F%2Fexample.test%2Fa%3Fb%3D1%26c%3Dd%20e\""
            ),
            "{html}"
        );
        assert!(html.contains("url=HTTP%3A%2F%2Fx.test\""), "{html}");
        assert!(html.contains("href=\"mailto:ada@example.test\""));
        assert!(!html.contains("javascript:") && !html.contains("forged&"), "{html}");
        assert!(!html.contains("noopener"), "{html}");

        let (plain, _) = clean("<a href=\"https://example.test/\">site</a>", false);
        assert!(plain.contains("href=\"https://example.test/\""));
        assert!(plain.contains("rel=\"noopener noreferrer\""));
    }

    #[test]
    fn rewritten_links_open_in_the_hidden_link_frame() {
        let raw = b"Content-Type: text/html\r\n\r\n<base target=\"_top\" href=\"https://evil.test/\">\
            <a href=\"https://example.test/\" target=\"_top\">site</a>\r\n";
        let framed = render(raw, false, Some("regards-mail://localhost/open?t=k&url="))
            .unwrap()
            .html;
        assert!(
            framed.contains("<head><meta charset=\"utf-8\"><base target=\"regards-links\"><style>"),
            "{framed}"
        );
        assert!(framed.ends_with("<iframe name=\"regards-links\" hidden></iframe></body></html>"));
        assert_eq!(
            framed.matches("<base").count(),
            1,
            "the message's own base is gone: {framed}"
        );
        assert!(!framed.contains("_top") && !framed.contains("evil.test"), "{framed}");

        let plain = render(raw, false, None).unwrap().html;
        assert!(!plain.contains("<base") && !plain.contains("<iframe"), "{plain}");
    }

    #[test]
    fn hostile_nesting_shows_the_text_instead_and_quickly() {
        let raw = format!(
            "Content-Type: multipart/alternative; boundary=\"a\"\r\n\r\n\
             --a\r\nContent-Type: text/plain\r\n\r\nThe <real> text & more\r\n\
             --a\r\nContent-Type: text/html\r\n\r\n{}x\r\n--a--\r\n",
            "<div>".repeat(MAX_TAGS + 1)
        );
        let started = std::time::Instant::now();
        let rendered = render(raw.as_bytes(), false, None).unwrap();
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
        assert!(rendered.html.contains("too complex to show safely"));
        assert!(
            rendered.html.contains("The &lt;real&gt; text &amp; more"),
            "{}",
            rendered.html
        );
        assert!(!rendered.html.contains("<div>"));

        // Ordinary mail is far below the limit.
        assert_eq!(
            start_tags("<table><tr><td><p>Hi <b>there</b></p></td></tr></table> a < b"),
            5
        );
    }

    #[test]
    fn written_html_keeps_formatting_and_loses_everything_else() {
        let written = "<p>Hello <strong>Bob</strong>, <em>see</em> <a href=\"https://example.test\" onclick=\"x()\">this</a> \
            and <a href=\"javascript:alert(1)\">that</a>.</p><ul><li>one</li></ul><blockquote><p>quoted</p></blockquote>\
            <script>steal()</script><img src=\"https://t.test/p.gif\"><p style=\"color:red\">styled</p>";
        let clean = sanitize_outgoing(written);
        assert!(
            clean.contains("<strong>Bob</strong>") && clean.contains("<em>see</em>"),
            "{clean}"
        );
        assert!(clean.contains("<a href=\"https://example.test\">this</a>"), "{clean}");
        assert!(
            clean.contains("<ul><li>one</li></ul>") && clean.contains("<blockquote>"),
            "{clean}"
        );
        for gone in ["onclick", "javascript", "<script", "steal", "<img", "style="] {
            assert!(!clean.contains(gone), "{gone} survived: {clean}");
        }
        let text = to_text(&clean);
        assert!(
            text.contains("Hello Bob") && text.contains("one") && text.contains("quoted"),
            "{text}"
        );
    }

    #[test]
    fn a_signature_keeps_its_embedded_pictures_and_formatting_only() {
        let signature = "<p><strong>Ada</strong> <span style=\"color: #1565c0\">Engines Ltd</span></p>\
            <p><img src=\"data:image/png;base64,iVBORw0KGgo=\" alt=\"Logo\" width=\"120\"></p>\
            <img src=\"https://tracker.test/p.gif\"><img src=\"cid:x@regards\">\
            <img src=\"data:text/html;base64,PHNjcmlwdD4=\"><img src=\"data:image/svg+xml;base64,PHN2Zz4=\">\
            <a href=\"data:text/html,hi\">bad link</a><script>steal()</script>";
        let clean = sanitize_signature(signature);
        assert!(
            clean.contains("<img src=\"data:image/png;base64,iVBORw0KGgo=\" alt=\"Logo\" width=\"120\">"),
            "{clean}"
        );
        assert!(
            clean.contains("<strong>Ada</strong>") && clean.contains("color: #1565c0"),
            "{clean}"
        );
        for gone in ["tracker", "cid:", "text/html", "svg", "href", "script", "steal"] {
            assert!(!clean.contains(gone), "{gone} survived: {clean}");
        }
        assert!(clean.contains("bad link"), "the words stay: {clean}");
        // A message's own HTML still takes no embedded pictures.
        assert!(
            !sanitize_outgoing(signature).contains("data:"),
            "{}",
            sanitize_outgoing(signature)
        );
    }

    #[test]
    fn written_fonts_sizes_indents_and_tables_go_out_and_nothing_more() {
        let written = "<p style=\"margin-left: 80px\"><span style=\"font-family: Georgia, 'Times New Roman', serif; font-size: 18px\">calm</span> \
            <span style=\"font-family: Comic Sans MS; font-size: 9px\">odd</span></p>\
            <h2 style=\"margin-left: 9999px; color: red\">far</h2>\
            <table border=\"1\" cellpadding=\"6\" cellspacing=\"0\" style=\"width: 9999px\" onclick=\"x()\">\
            <colgroup><col style=\"min-width: 25px\"></colgroup><tbody><tr><th colspan=\"2\" rowspan=\"1\"><p>Day</p></th></tr>\
            <tr><td colspan=\"1000\" rowspan=\"x\"><p>Mon</p></td><td><p>Tue</p></td></tr></tbody></table>";
        let clean = sanitize_outgoing(written);
        assert!(clean.contains("<p style=\"margin-left: 80px\">"), "{clean}");
        assert!(
            clean.contains(
                "<span style=\"font-family: Georgia, 'Times New Roman', serif; font-size: 18px\">calm</span>"
            ),
            "{clean}"
        );
        assert!(clean.contains("odd"), "the words stay: {clean}");
        assert!(clean.contains("<h2>far</h2>"), "{clean}");
        assert!(
            clean.contains("<table border=\"1\" cellpadding=\"6\" cellspacing=\"0\">"),
            "{clean}"
        );
        assert!(
            clean.contains("<th colspan=\"2\" rowspan=\"1\"><p>Day</p></th>"),
            "{clean}"
        );
        assert!(clean.contains("<td><p>Mon</p></td>"), "{clean}");
        for gone in [
            "Comic",
            "9px",
            "9999px",
            "colgroup",
            "min-width",
            "onclick",
            "1000",
            "width",
        ] {
            assert!(!clean.contains(gone), "{gone} survived: {clean}");
        }
    }

    #[test]
    fn written_colours_and_picture_sizes_go_out_and_nothing_more() {
        let written = "<p><span style=\"color: #C62828; background-color: #fff59d\">urgent</span> \
            <span style=\"color: #1565c0; font-size: 40px; position: fixed\">blue</span> \
            <span style=\"color: red\">named</span> <span style=\"background: url(https://t.test/x)\">sneaky</span> \
            <img src=\"cid:lake@regards\" alt=\"\" width=\"320\" height=\"0\"> \
            <img src=\"cid:hill@regards\" alt=\"\" width=\"100%\" height=\"180\"></p>";
        let clean = sanitize_outgoing(written);
        assert!(
            clean.contains("<span style=\"color: #c62828; background-color: #fff59d\">urgent</span>"),
            "{clean}"
        );
        assert!(clean.contains("<span style=\"color: #1565c0\">blue</span>"), "{clean}");
        for gone in ["font-size", "position", "red", "url(", "100%", "height=\"0\""] {
            assert!(!clean.contains(gone), "{gone} survived: {clean}");
        }
        assert!(
            clean.contains("named") && clean.contains("sneaky"),
            "the words stay: {clean}"
        );
        assert!(
            clean.contains("width=\"320\"") && clean.contains("height=\"180\""),
            "{clean}"
        );
    }

    /// Sanitised, then folded, as messages are shown.
    fn folded(html: &str) -> String {
        fold_quotes(&clean(html, false).0)
    }

    const FOLD: &str = "<details class=\"regards-quote\">";

    #[test]
    fn the_quoted_history_under_a_reply_is_folded_as_each_client_marks_it() {
        // Gmail: its container, the "… wrote:" line and the quote, nested divs and all.
        let gmail = folded(
            "<div dir=\"ltr\">Sounds good</div><br><div class=\"gmail_quote gmail_quote_container\">\
             <div dir=\"ltr\" class=\"gmail_attr\">On Mon, Ada wrote:<br></div>\
             <blockquote class=\"gmail_quote\"><div><div>Lunch?</div></div></blockquote></div>",
        );
        let at = gmail.find(FOLD).expect(&gmail);
        assert!(gmail[..at].contains("Sounds good"), "{gmail}");
        assert!(
            gmail[at..].contains("wrote:") && gmail[at..].contains("Lunch?"),
            "{gmail}"
        );
        assert!(gmail.ends_with("</blockquote></div></details>"), "{gmail}");

        // Apple Mail and Thunderbird: blockquote type="cite"; Thunderbird's line before it too.
        let apple = folded(
            "<div>Yes</div><div><br><blockquote type=\"cite\"><div>On 1 Oct, Ada wrote:</div><div>Lunch?</div></blockquote></div>",
        );
        assert!(apple.contains("<details class=\"regards-quote\"><summary"), "{apple}");
        assert!(apple.contains("<blockquote type=\"cite\">"), "{apple}");
        let thunderbird = folded(
            "<p>Yes</p><div class=\"moz-cite-prefix\">On 1 Oct, Ada wrote:<br></div>\n<blockquote type=\"cite\">Lunch?</blockquote>",
        );
        let at = thunderbird.find(FOLD).expect(&thunderbird);
        assert!(
            thunderbird[at..].contains("wrote:") && thunderbird.ends_with("</blockquote></details>"),
            "{thunderbird}"
        );

        // Outlook: everything from its marker to the end.
        let outlook = folded(
            "<div>Thanks</div><div id=\"appendonsend\"></div><hr><div id=\"divRplyFwdMsg\"><b>From:</b> Ada</div><div>Lunch?</div>",
        );
        let at = outlook.find(FOLD).expect(&outlook);
        assert!(
            outlook[at..].contains("From:") && outlook.ends_with("<div>Lunch?</div></details>"),
            "{outlook}"
        );
    }

    #[test]
    fn quotes_stay_open_unless_they_are_history_under_a_reply() {
        // Answered between the quotes: all of it is read together.
        let between = folded("<p>See below</p><blockquote type=\"cite\">Lunch?</blockquote><p>Yes, at noon.</p>");
        assert!(!between.contains(FOLD), "{between}");
        // Nothing written above (a style sheet and spaces are not writing).
        let only =
            folded("<style>p{color:red}</style>&nbsp;<div class=\"gmail_quote\">On Mon, Ada wrote: Lunch?</div>");
        assert!(!only.contains(FOLD), "{only}");
        // A forward is what was sent.
        let forward = folded(
            "<div>FYI</div><div class=\"gmail_quote\"><div class=\"gmail_attr\">---------- Forwarded message ---------<br>From: Ada</div>The plan</div>",
        );
        assert!(!forward.contains(FOLD), "{forward}");
        let outlook_forward = folded(
            "<p>FYI</p><div id=\"divRplyFwdMsg\"><b>From:</b> Ada<br><b>Subject:</b>&nbsp;FW: Plans</div><div>The plan</div>",
        );
        assert!(!outlook_forward.contains(FOLD), "{outlook_forward}");
        // Plain quoting with no client's mark is left alone.
        assert!(!folded("<p>Yes</p><blockquote>Lunch?</blockquote>").contains(FOLD));
    }

    #[test]
    fn only_quote_marks_survive_of_ids_and_types() {
        let (html, _) = clean(
            "<div id=\"divRplyFwdMsg\">a</div><div id=\"main\">b</div><blockquote type=\"cite\">c</blockquote>\
             <blockquote type=\"other\">d</blockquote><ol type=\"a\"><li>e</li></ol>",
            false,
        );
        assert!(html.contains("<div id=\"divRplyFwdMsg\">"), "{html}");
        assert!(!html.contains("id=\"main\""), "{html}");
        assert!(
            html.contains("<blockquote type=\"cite\">c") && html.contains("<blockquote>d"),
            "{html}"
        );
    }

    #[test]
    fn a_quoted_message_keeps_its_formatting_but_not_its_pictures_or_scripts() {
        let raw = b"Content-Type: text/html

<p>Hi <b>Bob</b>, <a href=\"https://example.test\">see</a></p>\n            <img src=\"cid:logo\"><img src=\"https://t.test/p.gif\"><script>steal()</script><ul><li>one</li></ul>
";
        let quoted = quotable(raw).unwrap();
        assert!(
            quoted.contains("<b>Bob</b>") && quoted.contains("<li>one</li>"),
            "{quoted}"
        );
        assert!(quoted.contains("href=\"https://example.test\""), "{quoted}");
        assert!(!quoted.contains("<img") && !quoted.contains("script"), "{quoted}");
        assert!(
            quotable(
                b"Content-Type: text/plain

Hi
"
            )
            .is_none()
        );
        // Quoted history keeps its mark when sent, for readers to fold.
        assert!(
            sanitize_outgoing("<blockquote type=\"cite\">a</blockquote><blockquote type=\"x\">b</blockquote>")
                .contains("<blockquote type=\"cite\">a</blockquote><blockquote>b")
        );
    }

    #[test]
    fn a_quoted_message_keeps_the_lines_it_shapes_with_divs() {
        // QQ Mail writes a whole message as stacked divs.
        let raw = "Content-Type: text/html

<div>Dear F4nniu, hello:</div><div>The 2.0 version of the app is ready</div><div><b>1.</b>The standard edition gained these features</div><DIV CLASS=\"x\">And this line too</DIV>
"
        .as_bytes();
        let quoted = quotable(raw).unwrap();
        assert!(
            quoted.contains("<p>Dear F4nniu, hello:</p>")
                && quoted.contains("<p>The 2.0 version of the app is ready</p>"),
            "{quoted}"
        );
        assert!(
            quoted.contains("<p><b>1.</b>The standard edition gained these features</p>"),
            "{quoted}"
        );
        assert!(quoted.contains("<p>And this line too</p>"), "{quoted}");
        assert!(!quoted.contains("div"), "{quoted}");
        // A div's indent is kept as a paragraph's, for the composer's editor to show.
        let indented =
            quotable("Content-Type: text/html\n\n<div style=\"margin-left: 40px\">An indented line</div>\n".as_bytes())
                .unwrap();
        assert!(
            indented.contains("<p style=\"margin-left: 40px\">An indented line</p>"),
            "{indented}"
        );
    }

    #[test]
    fn divs_become_paragraphs_only_as_whole_tags() {
        assert_eq!(divs_to_paragraphs("<p>Hi</p>"), "<p>Hi</p>");
        assert_eq!(divs_to_paragraphs("<DIV>x</DIV>"), "<p>x</p>");
        assert_eq!(
            divs_to_paragraphs("<div class=\"q\">a</div><div><br></div>"),
            "<p class=\"q\">a</p><p><br></p>"
        );
        // A word that only begins like the tag is left alone.
        assert_eq!(divs_to_paragraphs("a < division b"), "a < division b");
        assert_eq!(divs_to_paragraphs("<divv>x</divv>"), "<divv>x</divv>");
        // A `>` in a quoted value does not end the tag.
        assert_eq!(
            divs_to_paragraphs("<div title=\"a>b\">x</div>"),
            "<p title=\"a>b\">x</p>"
        );
        // Neither does what a script holds, comments included.
        assert_eq!(
            divs_to_paragraphs("<script>var s = \"</div>\";</script><div>a</div>"),
            "<script>var s = \"</div>\";</script><p>a</p>"
        );
        assert_eq!(
            divs_to_paragraphs("<!-- <div>a</div> --><div>b</div>"),
            "<!-- <div>a</div> --><p>b</p>"
        );
    }

    #[test]
    fn a_div_around_boxes_adds_no_line_of_its_own() {
        // A div holding paragraphs, tables, lists or other divs is layout: its
        // tag goes, and what it holds stays. A `<p>` inside a `<p>` would be
        // closed early, leaving an empty paragraph — a blank line — behind.
        assert_eq!(divs_to_paragraphs("<div><p>a</p><p>b</p></div>"), "<p>a</p><p>b</p>");
        assert_eq!(divs_to_paragraphs("<div><div><div>a</div></div></div>"), "<p>a</p>");
        assert_eq!(
            divs_to_paragraphs("<div><table><tr><td>a</td></tr></table></div>"),
            "<table><tr><td>a</td></tr></table>"
        );
        assert_eq!(
            divs_to_paragraphs("<div><ul><li>a</li></ul></div>"),
            "<ul><li>a</li></ul>"
        );
        // And a quote of such mail holds no empty paragraph.
        let quoted = quotable(
            "Content-Type: text/html\n\n<div class=\"wrap\"><div class=\"row\"><p>Hello</p><p>News</p></div></div>"
                .as_bytes(),
        )
        .unwrap();
        assert_eq!(quoted, "<p>Hello</p><p>News</p>");
    }

    #[test]
    fn a_blank_line_in_a_quote_is_one_empty_paragraph() {
        let quoted = |body: &str| quotable(format!("Content-Type: text/html\n\n{body}").as_bytes()).unwrap();
        assert_eq!(
            quoted("Karson，你好，<div><br></div><div>关于插件开发的说明。</div>"),
            "Karson，你好，<p></p><p>关于插件开发的说明。</p>"
        );
        assert_eq!(
            quoted("<div>one</div><div><br></div><div>two</div>"),
            "<p>one</p><p></p><p>two</p>"
        );
        // A break that starts a line is not a blank line on its own.
        assert_eq!(quoted("<div><br>An indented line</div>"), "<p><br>An indented line</p>");
        // A break at the very end says nothing: nothing follows it.
        assert_eq!(quoted("<div>the end</div><br>\n"), "<p>the end</p>");
    }

    #[test]
    fn a_quote_is_the_same_when_sanitised_again() {
        // The composer's autosave sanitises what the quote became, once more.
        for body in [
            "Karson，你好，<div><br></div><div>关于插件开发的说明。</div>",
            "<div class=\"wrap\"><div><p>Hello</p><table><tr><td>a</td></tr></table></div></div>",
            "<div>收到跟进<br><div><div><br>顺颂<br>商祺！</div></div><br></div>",
        ] {
            let quoted = quotable(format!("Content-Type: text/html\n\n{body}").as_bytes()).unwrap();
            assert_eq!(sanitize_outgoing(&quoted), quoted);
        }
    }

    #[test]
    fn percent_encoding_keeps_only_unreserved_characters() {
        assert_eq!(percent_encode("aZ09-._~"), "aZ09-._~");
        assert_eq!(percent_encode("a b&c=d/é"), "a%20b%26c%3Dd%2F%C3%A9");
    }
}

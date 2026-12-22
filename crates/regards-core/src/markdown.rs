//! Markdown an agent writes, as the composer's own HTML (ADR-0023 §2–§4).
//!
//! GitHub-comment style: a new line is a line break, so a sign-off keeps
//! its lines; a blank line starts a paragraph. Plain text with no marks
//! comes out as [`crate::compose::text_to_html`] makes it.
//!
//! - **Kept:** `#` headings (h4 to h6 as h3, the composer's last level),
//!   bold, italic, strikethrough, links to web and mail addresses, bullet
//!   and numbered lists (from their first number), quotes, tables, code.
//! - **Shown as typed:** raw HTML (escaped), headings underlined with `===`
//!   or `---`, indented code, links to anything else.
//! - **Pictures:** `![description](name)` shows a file of the draft's own,
//!   which the caller names; any other picture is left out, never fetched,
//!   and reported.
//!
//! The HTML holds only elements and attributes that
//! [`crate::html::sanitize_outgoing`] keeps, and no quote, list or text
//! style nests deeper than [`MAX_DEPTH`]. Characters that hide words
//! go, before and after parsing ([`crate::invisible`]): an HTML entity can
//! spell one.

use std::collections::HashMap;
use std::ops::Range;

use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd};

use crate::invisible;

/// Quotes, lists, items and text styles nested deeper than this are
/// written as their content: sanitising slows with the square of the depth.
pub const MAX_DEPTH: usize = 16;

/// A data table, as the composer writes one: lines mail programs draw
/// without styles.
const TABLE: &str = "<table border=\"1\" cellpadding=\"6\" cellspacing=\"0\"><tbody>";

/// A paragraph in a list item or a table cell: no margins, as the composer
/// sends it.
const TIGHT: &str = "<p style=\"margin: 0\">";

/// Markdown made HTML.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    pub html: String,
    /// Pictures named that are not the draft's own, left out.
    pub missing_pictures: Vec<String>,
}

/// `markdown` as the composer's HTML. `picture` gives the address of a
/// picture the draft has (a `cid:` URL) by the name the Markdown uses.
pub fn to_html(markdown: &str, picture: impl Fn(&str) -> Option<String>) -> Rendered {
    let markdown = invisible::strip(markdown);
    let parser = Parser::new_ext(&markdown, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH);
    let mut writer = Writer {
        source: &markdown,
        picture: &picture,
        out: String::with_capacity(markdown.len() * 2),
        missing: Vec::new(),
        frames: Vec::new(),
        depth: 0,
        image: None,
        aligns: Vec::new(),
        column: 0,
        head: false,
    };
    for (event, range) in parser.into_offset_iter() {
        writer.event(event, range);
    }
    Rendered {
        html: writer.out,
        missing_pictures: writer.missing,
    }
}

/// The composer's HTML as Markdown, for an agent to read and write back:
/// [`to_html`] makes the same HTML of it, as far as Markdown says what the
/// HTML shows. Text that would read as marks is escaped. `picture` names a
/// picture of the draft's own by its address (a `cid:` URL); any other
/// picture is left out.
pub fn from_html(html: &str, picture: impl Fn(&str) -> Option<String>) -> String {
    crate::plain::markdown_from_html(html, &picture)
}

/// Above this many blocks changed by this many, a revision keeps only the
/// blocks unchanged at its start and its end: matching every block with
/// every other one would take long.
const MAX_MATCHES: usize = 1_000_000;

/// A draft's words revised (ADR-0023 §6): `markdown` made HTML, where each
/// run of its blocks that says what a block of `old` says (the words as the
/// draft has them, read back with [`from_html`]) is that block, its HTML
/// exactly: the markup Markdown has no words for, the composer's own,
/// pictures. `name` names a picture of the draft's by its address,
/// `address` gives the address of one by its name.
pub fn revise(
    old: &str,
    markdown: &str,
    name: impl Fn(&str) -> Option<String>,
    address: impl Fn(&str) -> Option<String>,
) -> Rendered {
    let new = to_html(markdown, &address);
    let fresh = crate::blocks::split(&new.html);
    let before = crate::blocks::split(old);
    // The blocks each old block's Markdown makes again.
    let again: Vec<String> = before
        .iter()
        .map(|block| to_html(&from_html(block, &name), &address).html)
        .collect();
    let again: Vec<Vec<&str>> = again.iter().map(|html| crate::blocks::split(html)).collect();
    let kept = matched(&fresh, &again);
    // The old blocks not kept in their order, by their first block again:
    // one moved is still found.
    let mut taken = vec![false; again.len()];
    for &(_, block) in &kept {
        taken[block] = true;
    }
    let mut moved: HashMap<&str, Vec<usize>> = HashMap::new();
    for (block, blocks) in again.iter().enumerate() {
        if let Some(first) = blocks.first()
            && !taken[block]
        {
            moved.entry(first).or_default().push(block);
        }
    }
    // In the order of the fresh blocks they cover.
    let mut kept = kept.into_iter().peekable();
    let mut html = String::with_capacity(new.html.len());
    let mut at = 0;
    while at < fresh.len() {
        let block = kept
            .next_if(|&(from, _)| from == at)
            .map(|(_, block)| block)
            .or_else(|| {
                let candidates = moved.get_mut(fresh[at])?;
                let found = candidates
                    .iter()
                    .position(|&block| fresh.get(at..at + again[block].len()) == Some(again[block].as_slice()))?;
                Some(candidates.remove(found))
            });
        match block {
            Some(block) => {
                html.push_str(before[block]);
                at += again[block].len();
            }
            None => {
                html.push_str(fresh[at]);
                at += 1;
            }
        }
    }
    Rendered {
        html,
        missing_pictures: new.missing_pictures,
    }
}

/// Which old blocks `fresh` says again, in order: for each, the first of
/// the fresh blocks it covers and its own index. As many fresh blocks
/// covered as can be, an old block's `again` matching a run of them.
fn matched(fresh: &[&str], again: &[Vec<&str>]) -> Vec<(usize, usize)> {
    let says = |at: usize, block: usize| {
        let wanted = &again[block];
        !wanted.is_empty() && fresh.get(at..at + wanted.len()) == Some(wanted.as_slice())
    };
    let mut kept = Vec::new();
    // Unchanged at the start …
    let (mut from, mut first) = (0, 0);
    while first < again.len() && from < fresh.len() {
        if again[first].is_empty() {
            first += 1;
        } else if says(from, first) {
            kept.push((from, first));
            from += again[first].len();
            first += 1;
        } else {
            break;
        }
    }
    // … and at the end.
    let (mut to, mut last) = (fresh.len(), again.len());
    let mut tail = Vec::new();
    while last > first && to > from {
        let size = again[last - 1].len();
        if size == 0 {
            last -= 1;
        } else if to - from >= size && says(to - size, last - 1) {
            tail.push((to - size, last - 1));
            to -= size;
            last -= 1;
        } else {
            break;
        }
    }
    // In between, the most fresh blocks covered.
    let (rows, columns) = (to - from, last - first);
    if rows > 0 && columns > 0 && rows.saturating_mul(columns) <= MAX_MATCHES {
        // best[i][j]: fresh blocks covered from fresh `from + i` and old `first + j` on.
        let width = columns + 1;
        let mut best = vec![0usize; (rows + 1) * width];
        for i in (0..rows).rev() {
            for j in (0..columns).rev() {
                let mut score = best[(i + 1) * width + j].max(best[i * width + j + 1]);
                let size = again[first + j].len();
                if i + size <= rows && says(from + i, first + j) {
                    score = score.max(size + best[(i + size) * width + j + 1]);
                }
                best[i * width + j] = score;
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < rows && j < columns {
            let size = again[first + j].len();
            if i + size <= rows
                && says(from + i, first + j)
                && best[i * width + j] == size + best[(i + size) * width + j + 1]
            {
                kept.push((from + i, first + j));
                i += size;
                j += 1;
            } else if best[i * width + j] == best[(i + 1) * width + j] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    kept.extend(tail.into_iter().rev());
    kept
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Paragraph,
    /// A heading written with `#`.
    Heading,
    /// A heading underlined with `===` or `---`, written as typed: its
    /// line, then the underline.
    Underlined,
    Quote,
    List,
    Item,
    Table,
    Cell,
    /// Code indented by four spaces, written as typed.
    Indented,
    Fenced,
    /// Raw HTML, written as typed.
    Html,
    Style,
    Link,
    Image,
    /// Anything else: written as its content.
    Other,
}

struct Frame {
    kind: Kind,
    /// What closes it; `None` when it was not opened (too deep, or a link
    /// to something that is not a web or mail address).
    close: Option<&'static str>,
    /// An item whose words opened a paragraph of their own, still open.
    words: bool,
    /// What a code block or raw HTML holds, written when it ends.
    text: String,
    /// The `===` or `---` under an underlined heading.
    underline: String,
}

struct Writer<'a, F> {
    source: &'a str,
    picture: &'a F,
    out: String,
    missing: Vec<String>,
    frames: Vec<Frame>,
    /// Quotes, lists, items and styles open.
    depth: usize,
    /// A picture being read: its name and its description so far.
    image: Option<(String, String)>,
    /// The table's column alignments, the column now, and whether it is the
    /// heading row. Tables hold no tables.
    aligns: Vec<Alignment>,
    column: usize,
    head: bool,
}

impl<F: Fn(&str) -> Option<String>> Writer<'_, F> {
    fn event(&mut self, event: Event<'_>, range: Range<usize>) {
        match event {
            Event::Start(tag) => self.start(tag, range),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => self.text(&text),
            Event::Code(code) => {
                if let Some((_, alt)) = &mut self.image {
                    alt.push_str(&invisible::strip(&code));
                    return;
                }
                self.words();
                self.out.push_str("<code>");
                escape(&invisible::strip(&code), &mut self.out);
                self.out.push_str("</code>");
            }
            Event::Html(html) | Event::InlineHtml(html) => {
                if let Some(frame) = self.frames.last_mut()
                    && frame.kind == Kind::Html
                {
                    frame.text.push_str(&html);
                } else {
                    self.text(&html);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some((_, alt)) = &mut self.image {
                    alt.push(' ');
                    return;
                }
                self.words();
                self.out.push_str("<br>");
            }
            Event::Rule => {
                self.block();
                self.out.push_str("<hr>");
            }
            // Not enabled: footnotes, task lists, maths.
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag<'_>, range: Range<usize>) {
        match tag {
            Tag::Paragraph => {
                self.block();
                let tight = matches!(self.frames.last(), Some(frame) if frame.kind == Kind::Item);
                self.out.push_str(if tight { TIGHT } else { "<p>" });
                self.push(Kind::Paragraph, Some("</p>"));
            }
            Tag::Heading { level, .. } => {
                self.block();
                let source = &self.source[range];
                if atx(source) {
                    let (open, close) = match level {
                        HeadingLevel::H1 => ("<h1>", "</h1>"),
                        HeadingLevel::H2 => ("<h2>", "</h2>"),
                        _ => ("<h3>", "</h3>"),
                    };
                    self.out.push_str(open);
                    self.push(Kind::Heading, Some(close));
                } else {
                    self.out.push_str("<p>");
                    self.push(Kind::Underlined, Some("</p>"));
                    let underline = source.lines().last().unwrap_or_default();
                    let underline = underline.trim_start_matches(|c: char| c.is_whitespace() || c == '>');
                    if let Some(frame) = self.frames.last_mut() {
                        frame.underline = underline.trim_end().to_owned();
                    }
                }
            }
            Tag::BlockQuote(_) => {
                self.block();
                self.nested(Kind::Quote, "<blockquote>", "</blockquote>");
            }
            Tag::List(first) => {
                self.block();
                match first {
                    None => self.nested(Kind::List, "<ul>", "</ul>"),
                    Some(1) => self.nested(Kind::List, "<ol>", "</ol>"),
                    Some(number) => {
                        if self.depth < MAX_DEPTH {
                            self.out.push_str(&format!("<ol start=\"{number}\">"));
                            self.depth += 1;
                            self.push(Kind::List, Some("</ol>"));
                        } else {
                            self.push(Kind::List, None);
                        }
                    }
                }
            }
            Tag::Item => self.nested(Kind::Item, "<li>", "</li>"),
            Tag::Table(aligns) => {
                self.block();
                self.aligns = aligns;
                self.out.push_str(TABLE);
                self.push(Kind::Table, Some("</tbody></table>"));
            }
            Tag::TableHead => {
                self.head = true;
                self.column = 0;
                self.out.push_str("<tr>");
                self.push(Kind::Other, Some("</tr>"));
            }
            Tag::TableRow => {
                self.column = 0;
                self.out.push_str("<tr>");
                self.push(Kind::Other, Some("</tr>"));
            }
            Tag::TableCell => {
                let (open, close) = if self.head {
                    ("<th", "</p></th>")
                } else {
                    ("<td", "</p></td>")
                };
                self.out.push_str(open);
                let align = match self.aligns.get(self.column) {
                    Some(Alignment::Left) => Some("left"),
                    Some(Alignment::Center) => Some("center"),
                    Some(Alignment::Right) => Some("right"),
                    Some(Alignment::None) | None => None,
                };
                if let Some(align) = align {
                    self.out.push_str(&format!(" style=\"text-align: {align}\""));
                }
                self.out.push('>');
                self.out.push_str(TIGHT);
                self.column += 1;
                self.push(Kind::Cell, Some(close));
            }
            Tag::CodeBlock(CodeBlockKind::Indented) => {
                self.block();
                self.push(Kind::Indented, None);
            }
            Tag::CodeBlock(CodeBlockKind::Fenced(_)) => {
                self.block();
                self.push(Kind::Fenced, None);
            }
            Tag::HtmlBlock => {
                self.block();
                self.push(Kind::Html, None);
            }
            Tag::Emphasis => self.style("<em>", "</em>"),
            Tag::Strong => self.style("<strong>", "</strong>"),
            Tag::Strikethrough => self.style("<s>", "</s>"),
            Tag::Link {
                link_type, dest_url, ..
            } => {
                let address = invisible::strip(dest_url.trim());
                let address = match link_type {
                    LinkType::Email => format!("mailto:{address}"),
                    _ => address,
                };
                if self.image.is_none() && self.depth < MAX_DEPTH && web_or_mail(&address) {
                    self.words();
                    self.out.push_str("<a href=\"");
                    escape(&address, &mut self.out);
                    self.out.push_str("\">");
                    self.depth += 1;
                    self.push(Kind::Link, Some("</a>"));
                } else {
                    self.push(Kind::Link, None);
                }
            }
            Tag::Image { dest_url, .. } => {
                if self.image.is_none() {
                    self.image = Some((dest_url.to_string(), String::new()));
                }
                self.push(Kind::Image, None);
            }
            _ => self.push(Kind::Other, None),
        }
    }

    fn end(&mut self, tag: TagEnd) {
        let Some(mut frame) = self.frames.pop() else {
            return;
        };
        match frame.kind {
            Kind::Underlined => {
                if !frame.underline.is_empty() {
                    self.out.push_str("<br>");
                    escape(&frame.underline, &mut self.out);
                }
            }
            Kind::Item if frame.words => self.out.push_str("</p>"),
            // An item too deep to open: its words still end a line.
            Kind::Item if frame.close.is_none() => self.out.push_str("<br>"),
            Kind::Indented | Kind::Html => {
                let text = frame.text.trim_end_matches('\n');
                if !text.trim().is_empty() {
                    let tight = matches!(self.frames.last(), Some(above) if above.kind == Kind::Item);
                    self.out.push_str(if tight { TIGHT } else { "<p>" });
                    for (at, line) in text.split('\n').enumerate() {
                        if at > 0 {
                            self.out.push_str("<br>");
                        }
                        escape(line, &mut self.out);
                    }
                    self.out.push_str("</p>");
                }
            }
            Kind::Fenced => {
                self.out.push_str("<pre><code>");
                escape(frame.text.strip_suffix('\n').unwrap_or(&frame.text), &mut self.out);
                self.out.push_str("</code></pre>");
            }
            // A picture inside another's description is part of it.
            Kind::Image if !self.frames.iter().any(|above| above.kind == Kind::Image) => {
                if let Some((name, alt)) = self.image.take() {
                    self.picture_end(&name, &alt);
                }
            }
            _ => {}
        }
        if matches!(tag, TagEnd::TableHead) {
            self.head = false;
        }
        if let Some(close) = frame.close.take() {
            self.out.push_str(close);
            if matches!(
                frame.kind,
                Kind::Quote | Kind::List | Kind::Item | Kind::Style | Kind::Link
            ) {
                self.depth -= 1;
            }
        }
    }

    fn text(&mut self, text: &str) {
        let text = invisible::strip(text);
        if let Some((_, alt)) = &mut self.image {
            alt.push_str(&text);
            return;
        }
        if let Some(frame) = self.frames.last_mut()
            && matches!(frame.kind, Kind::Indented | Kind::Fenced | Kind::Html)
        {
            frame.text.push_str(&text);
            return;
        }
        self.words();
        escape(&text, &mut self.out);
    }

    fn picture_end(&mut self, name: &str, alt: &str) {
        self.words();
        match (self.picture)(name) {
            Some(address) => {
                self.out.push_str("<img src=\"");
                escape(&address, &mut self.out);
                self.out.push_str("\" alt=\"");
                escape(alt.trim(), &mut self.out);
                self.out.push_str("\">");
            }
            None => {
                self.missing.push(name.to_owned());
                escape(alt.trim(), &mut self.out);
            }
        }
    }

    fn push(&mut self, kind: Kind, close: Option<&'static str>) {
        self.frames.push(Frame {
            kind,
            close,
            words: false,
            text: String::new(),
            underline: String::new(),
        });
    }

    /// A quote, list or item: opened unless too deep.
    fn nested(&mut self, kind: Kind, open: &str, close: &'static str) {
        if self.depth < MAX_DEPTH {
            self.out.push_str(open);
            self.depth += 1;
            self.push(kind, Some(close));
        } else {
            self.push(kind, None);
        }
    }

    fn style(&mut self, open: &str, close: &'static str) {
        if self.image.is_some() {
            self.push(Kind::Style, None);
            return;
        }
        self.words();
        self.nested(Kind::Style, open, close);
    }

    /// Before words: an item's own open a paragraph without margins.
    fn words(&mut self) {
        if let Some(frame) = self.frames.last_mut()
            && frame.kind == Kind::Item
            && frame.close.is_some()
            && !frame.words
        {
            self.out.push_str(TIGHT);
            frame.words = true;
        }
    }

    /// Before a block: an item's words end their paragraph.
    fn block(&mut self) {
        if let Some(frame) = self.frames.last_mut()
            && frame.kind == Kind::Item
            && frame.words
        {
            self.out.push_str("</p>");
            frame.words = false;
        }
    }
}

/// Whether a heading's source starts with `#` marks, not an underline.
fn atx(source: &str) -> bool {
    let line = source.trim_start_matches([' ', '\t', '>']);
    let marks = line.chars().take_while(|&c| c == '#').count();
    (1..=6).contains(&marks) && line[marks..].chars().next().is_none_or(char::is_whitespace)
}

/// A link Regards keeps: to a web page or a mail address.
fn web_or_mail(address: &str) -> bool {
    let lower = address.to_ascii_lowercase();
    ["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme) && lower.len() > scheme.len())
}

fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::sanitize_outgoing;

    fn html(markdown: &str) -> String {
        let rendered = to_html(markdown, |_| None);
        rendered.html
    }

    #[test]
    fn a_reply_with_a_table_a_list_and_a_link() {
        let markdown = "Hi Ada,\n\nHere are the numbers:\n\n\
            | Item | Cost |\n|---|---:|\n| Hosting | 120 CHF |\n| **Domain** | 15 CHF |\n\n\
            - First point\n- Second point\n\n\
            See [the plan](https://example.com/plan).\n\nBest,\nLucien";
        assert_eq!(
            html(markdown),
            "<p>Hi Ada,</p><p>Here are the numbers:</p>\
             <table border=\"1\" cellpadding=\"6\" cellspacing=\"0\"><tbody>\
             <tr><th><p style=\"margin: 0\">Item</p></th><th style=\"text-align: right\"><p style=\"margin: 0\">Cost</p></th></tr>\
             <tr><td><p style=\"margin: 0\">Hosting</p></td><td style=\"text-align: right\"><p style=\"margin: 0\">120 CHF</p></td></tr>\
             <tr><td><p style=\"margin: 0\"><strong>Domain</strong></p></td><td style=\"text-align: right\"><p style=\"margin: 0\">15 CHF</p></td></tr>\
             </tbody></table>\
             <ul><li><p style=\"margin: 0\">First point</p></li><li><p style=\"margin: 0\">Second point</p></li></ul>\
             <p>See <a href=\"https://example.com/plan\">the plan</a>.</p><p>Best,<br>Lucien</p>"
        );
    }

    #[test]
    fn what_it_writes_is_what_sending_keeps() {
        let markdown = "# Title\n\n## Part\n\n#### Deep\n\nSome *italic*, **bold**, ~~gone~~ and `code`.\n\n\
            > Quoted\n> > twice\n\n3. three\n4. four\n   - inside\n\n1. one\n\n\
            ```\nfn main() {}\n```\n\n---\n\n| a | b |\n|:--|:-:|\n| 1 | 2 |\n\n\
            ![logo](logo.png) and <mailto:ada@example.com>";
        let rendered = to_html(markdown, |name| {
            (name == "logo.png").then(|| "cid:logo@regards".to_owned())
        });
        assert_eq!(sanitize_outgoing(&rendered.html), rendered.html);
        assert!(rendered.html.contains("<ol start=\"3\">"), "{}", rendered.html);
        assert!(rendered.html.contains("<h3>Deep</h3>"), "{}", rendered.html);
        assert!(
            rendered.html.contains("<img src=\"cid:logo@regards\" alt=\"logo\">"),
            "{}",
            rendered.html
        );
        assert!(rendered.missing_pictures.is_empty());
    }

    #[test]
    fn plain_text_comes_out_as_plain_text_does() {
        for text in [
            "Hello",
            "Hello\nWorld\n\nSecond paragraph",
            "Dear Ada,\n\nSee you on Monday.\n\nBest,\nLucien",
            "Thanks!\n\n> quoted line\n> more",
            "Prix\u{a0}: 5 CHF",
        ] {
            assert_eq!(html(text), crate::compose::text_to_html(text), "{text:?}");
        }
    }

    #[test]
    fn raw_html_is_shown_as_typed() {
        assert_eq!(
            html("Hi <b onclick=\"x()\">there</b>"),
            "<p>Hi &lt;b onclick=&quot;x()&quot;&gt;there&lt;/b&gt;</p>"
        );
        assert_eq!(
            html("<div style=\"color: #fff\">\nhidden\n</div>"),
            "<p>&lt;div style=&quot;color: #fff&quot;&gt;<br>hidden<br>&lt;/div&gt;</p>"
        );
        let clean = html("<script>alert(1)</script>");
        assert!(!clean.contains("<script"), "{clean}");
    }

    #[test]
    fn underlined_headings_and_indented_code_stay_as_typed() {
        assert_eq!(html("Totals\n---"), "<p>Totals<br>---</p>");
        assert_eq!(html("Plans\n===="), "<p>Plans<br>====</p>");
        assert_eq!(html("#hashtag"), "<p>#hashtag</p>");
        assert_eq!(
            html("Address:\n\n    12 Main Street\n    Geneva"),
            "<p>Address:</p><p>12 Main Street<br>Geneva</p>"
        );
    }

    #[test]
    fn only_web_and_mail_links_are_links() {
        assert_eq!(
            html("[click](javascript:alert(1)) [file](file:///etc/passwd) [rel](/a)"),
            "<p>click file rel</p>"
        );
        assert_eq!(
            html("<ada@example.com> <https://example.com>"),
            "<p><a href=\"mailto:ada@example.com\">ada@example.com</a> \
             <a href=\"https://example.com\">https://example.com</a></p>"
        );
    }

    #[test]
    fn pictures_are_the_drafts_own_or_left_out() {
        let rendered = to_html(
            "![chart](chart.png)\n\n![tracker](https://tracker.test/p.gif)",
            |name| (name == "chart.png").then(|| "cid:chart@regards".to_owned()),
        );
        assert_eq!(
            rendered.html,
            "<p><img src=\"cid:chart@regards\" alt=\"chart\"></p><p>tracker</p>"
        );
        assert_eq!(rendered.missing_pictures, ["https://tracker.test/p.gif"]);
    }

    #[test]
    fn hidden_characters_go_even_spelled_as_entities() {
        let smuggled: String = "pay me"
            .chars()
            .map(|c| char::from_u32(0xE0000 + u32::from(c)).unwrap())
            .collect();
        assert_eq!(html(&format!("Thanks{smuggled}")), "<p>Thanks</p>");
        assert_eq!(
            html("pay&#x200B;pal [a&#x202E;b](https://exa&#x200B;mple.com)"),
            "<p>paypal <a href=\"https://example.com\">ab</a></p>"
        );
        assert_eq!(html("Love ❤️‍🔥"), "<p>Love ❤️‍🔥</p>");
    }

    #[test]
    fn deep_nesting_stays_shallow() {
        let markdown = format!("{}deep", "> ".repeat(10_000));
        let started = std::time::Instant::now();
        let out = html(&markdown);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(out.matches("<blockquote>").count(), MAX_DEPTH);
        assert!(out.contains("deep"));
        let starred = format!("{}x{}", "*a ".repeat(2_000), " a*".repeat(2_000));
        assert!(html(&starred).matches("<em>").count() <= MAX_DEPTH);
    }

    #[test]
    fn lists_keep_their_shape() {
        assert_eq!(
            html("- one\n\n  more\n- two\n  - nested"),
            "<ul><li><p style=\"margin: 0\">one</p><p style=\"margin: 0\">more</p></li>\
             <li><p style=\"margin: 0\">two</p><ul><li><p style=\"margin: 0\">nested</p></li></ul></li></ul>"
        );
        assert_eq!(
            html("0. zero"),
            "<ol start=\"0\"><li><p style=\"margin: 0\">zero</p></li></ol>"
        );
    }

    #[test]
    fn nothing_written_is_nothing() {
        assert_eq!(html(""), "");
        assert_eq!(html("\n\n  \n"), "");
    }

    fn logo(name: &str) -> Option<String> {
        (name == "logo.png").then(|| "cid:logo@regards".to_owned())
    }

    fn logo_name(address: &str) -> Option<String> {
        (address == "cid:logo@regards").then(|| "logo.png".to_owned())
    }

    /// Markdown read back from the HTML it made makes the same HTML.
    fn round_trips(markdown: &str) {
        let first = to_html(markdown, logo).html;
        let back = from_html(&first, logo_name);
        assert_eq!(to_html(&back, logo).html, first, "{markdown:?} came back as {back:?}");
    }

    #[test]
    fn a_draft_reads_back_as_the_markdown_it_was() {
        let markdown = "Hi Ada,\n\nHere are the numbers:\n\n\
            | Item | Cost |\n|---|---:|\n| Hosting | 120 CHF |\n| **Domain** | 15 CHF |\n\n\
            - First point\n- Second point\n  - inside\n\n\
            See [the plan](https://example.com/plan).\n\nBest,\nLucien";
        assert_eq!(
            from_html(&html(markdown), |_| None),
            "Hi Ada,\n\nHere are the numbers:\n\n\
             | Item       | Cost    |\n\
             | ---------- | ------: |\n\
             | Hosting    | 120 CHF |\n\
             | **Domain** | 15 CHF  |\n\n\
             - First point\n- Second point\n  - inside\n\n\
             See [the plan](https://example.com/plan).\n\nBest,\nLucien"
        );
    }

    #[test]
    fn what_it_reads_back_makes_the_same_html() {
        for markdown in [
            "# Title\n\n## Part\n\n#### Deep\n\nSome *italic*, **bold**, ~~gone~~ and `code`.\n\n\
             > Quoted\n> > twice\n\n3. three\n4. four\n   - inside\n\n1. one\n\n\
             ```\nfn main() {}\n```\n\n---\n\n| a | b |\n|:--|:-:|\n| 1 | 2 |\n\n\
             ![logo](logo.png) and <mailto:ada@example.com>",
            "- one\n\n  more\n- two\n  - nested\n\n0. zero",
            "Totals\n---\n\n#hashtag\n\nAddress:\n\n    12 Main Street\n    Geneva",
            "Hi <b onclick=\"x()\">there</b>\n\n<div>\nraw\n</div>",
            "<ada@example.com>, <https://example.com/a_b> and [me](mailto:ada@example.com)",
            "[spaced](<https://example.com/a b>) [parens](https://example.com/(x)) \
             [entity](https://example.com/?a=1\\&copy;=2) [back](https://example.com/a\\\\b)",
            "Code: ``a `b` c``, `  x  `, `` ` ``\n\n````\nfenced ```\n````",
            "***both*** and **bold *inside* it** and *a*b*c*",
            "Prix\u{a0}: 5 CHF\n\nLove ❤️‍🔥 and 中文",
        ] {
            round_trips(markdown);
        }
    }

    #[test]
    fn text_that_looks_like_marks_stays_text() {
        let text = "<p>2 * 3 = 6, a_b_c, `x`, [not a link](x), &lt;tag&gt;, a | b, ~tilde~, \
            R&amp;D, &amp;amp; literal, \\back<br># not heading<br>&gt; not quote<br>\
            + not list<br>- not list<br>2026. Year<br>1) first<br>===<br>\
            wow!<a href=\"https://example.com\">bang</a></p><h2>Count #</h2><h2>C# and F#</h2>";
        let back = from_html(text, |_| None);
        assert_eq!(html(&back), text, "{back}");
        // Escaped only where Markdown would read a mark.
        assert!(back.contains("R&D"), "{back}");
        assert!(back.contains("## C# and F#"), "{back}");
    }

    #[test]
    fn spaces_inside_styles_and_links_move_outside() {
        assert_eq!(
            from_html(
                "<p>a<strong> bold </strong>b<em>it </em>c<a href=\"https://example.com\"> link</a></p>",
                |_| None
            ),
            "a **bold** b*it* c [link](https://example.com)"
        );
    }

    #[test]
    fn only_web_and_mail_links_and_the_drafts_pictures_read_back() {
        assert_eq!(
            from_html(
                "<p><a href=\"javascript:x()\">click</a> <a href=\"/relative\">rel</a> \
                 <img src=\"cid:logo@regards\" alt=\"Our [logo]\"> \
                 <img src=\"https://tracker.test/p.gif\" alt=\"tracker\"> \
                 <a href=\"https://example.com\"></a></p>",
                logo_name
            ),
            "click rel ![Our \\[logo\\]](logo.png) <https://example.com>"
        );
        assert_eq!(
            from_html(
                "<p><a href=\"mailto:ada@example.com?subject=Hi\">mailto:ada@example.com?subject=Hi</a> \
                 <a href=\"mailto:ada@example.com\">ada@example.com</a></p>",
                |_| None
            ),
            "<mailto:ada@example.com?subject=Hi> <ada@example.com>"
        );
    }

    fn revised(old: &str, markdown: &str) -> String {
        revise(old, markdown, logo_name, logo).html
    }

    #[test]
    fn a_revision_keeps_the_blocks_it_does_not_change_as_written() {
        // As the person's editor wrote them: markup Markdown has no word for.
        let old = "<p style=\"color: #1565c0\">Hello Bob,</p>\
            <div><p>Two</p><p>paragraphs</p></div>\
            <p>See <img src=\"cid:logo@regards\" alt=\"logo\" width=\"48\"></p>\
            <p>Old <u>news</u></p>";
        let read = from_html(old, logo_name);
        assert_eq!(
            read,
            "Hello Bob,\n\nTwo\n\nparagraphs\n\nSee ![logo](logo.png)\n\nOld news"
        );
        // Read back and sent again unchanged: nothing changes.
        assert_eq!(revised(old, &read), old);
        // The last paragraph rewritten, one added: the rest as it was.
        assert_eq!(
            revised(
                old,
                "Hello Bob,\n\nTwo\n\nparagraphs\n\nSee ![logo](logo.png)\n\n**New** news\n\nBest"
            ),
            "<p style=\"color: #1565c0\">Hello Bob,</p>\
             <div><p>Two</p><p>paragraphs</p></div>\
             <p>See <img src=\"cid:logo@regards\" alt=\"logo\" width=\"48\"></p>\
             <p><strong>New</strong> news</p><p>Best</p>"
        );
        // One taken out, two swapped.
        assert_eq!(
            revised(old, "See ![logo](logo.png)\n\nHello Bob,"),
            "<p>See <img src=\"cid:logo@regards\" alt=\"logo\" width=\"48\"></p>\
             <p style=\"color: #1565c0\">Hello Bob,</p>"
        );
        // Half of a block that made two is a new block.
        assert_eq!(revised(old, "Two"), "<p>Two</p>");
    }

    #[test]
    fn a_revision_writes_what_is_new_and_reports_pictures_not_the_drafts() {
        let rendered = revise("", "Hi\n\n![chart](chart.png)", logo_name, logo);
        assert_eq!(rendered.html, "<p>Hi</p><p>chart</p>");
        assert_eq!(rendered.missing_pictures, ["chart.png"]);
        assert_eq!(revised("<p>Hi</p>", ""), "");
    }

    #[test]
    fn a_long_draft_revised_in_one_place_is_quick() {
        let old: String = (0..5_000)
            .map(|n| format!("<p style=\"margin: 1px\">Line {n}</p>"))
            .collect();
        let mut markdown = from_html(&old, |_| None);
        markdown = markdown.replace("Line 2500", "Line two thousand five hundred");
        let started = std::time::Instant::now();
        let html = revised(&old, &markdown);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(html.matches("<p style=\"margin: 1px\">").count(), 4_999);
        assert!(html.contains("<p>Line two thousand five hundred</p>"));
        // Changed everywhere: new blocks, without matching each with each.
        let started = std::time::Instant::now();
        let html = revised(&old, &markdown.replace("Line", "Row"));
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(html.matches("<p>Row ").count(), 5_000);
    }
}

//! The plain-text version of written HTML: a message's `text/plain` part,
//! and what is read of a formatted draft without its formatting.
//!
//! Mail programs give each paragraph its own margins, so paragraphs stay a
//! blank line apart, as [`crate::compose::text_to_html`] reads them back. A
//! list item's or a table cell's paragraphs have none (the composer sends
//! them so): their lines stay together. Headings keep a line of their own,
//! lists their markers, data tables their rows, quotes their `> ` and links
//! their address. Pictures and styles go.
//!
//! The HTML is read with html5ever's tokenizer into a small tree whose depth
//! is capped ([`MAX_DEPTH`]), so no HTML, however nested, makes the walk
//! deep.

use std::cell::RefCell;

use html5ever::TokenizerResult;
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts};

/// Elements nested deeper than this count as part of their parent.
const MAX_DEPTH: usize = 48;

/// What a horizontal rule becomes.
const RULE: &str = "———";

/// The widest a table column is padded to, in columns of a fixed-width
/// font: a longer cell sticks out of its column instead of pushing every
/// row's cell as far, so a table's text stays about the size of its words.
const MAX_PAD: usize = 40;

/// Elements whose content is never text to read.
const SKIPPED: [&str; 4] = ["script", "style", "template", "title"];

/// Elements that never hold anything.
const VOID: [&str; 13] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr",
];

/// Elements that stand as blocks of their own, apart from the text around them.
const BLOCKS: [&str; 39] = [
    "address",
    "article",
    "aside",
    "blockquote",
    "body",
    "caption",
    "center",
    "dd",
    "details",
    "div",
    "dl",
    "dt",
    "fieldset",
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
    "html",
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
    "th",
    "ul",
];

/// The plain text of `html`: its blocks, a blank line apart.
pub fn from_html(html: &str) -> String {
    let tree = Tree::parse(html);
    let mut blocks = Vec::new();
    tree.blocks(ROOT, &mut blocks);
    blocks.join("\n\n")
}

const ROOT: usize = 0;

enum Kind {
    /// An element, with the attributes the text needs: a link's address and
    /// whether a table draws lines.
    Element {
        name: String,
        href: Option<String>,
        border: Option<String>,
    },
    Text(String),
}

struct Node {
    kind: Kind,
    children: Vec<usize>,
}

struct Tree {
    nodes: Vec<Node>,
}

/// Builds the tree from the tokenizer's tokens.
struct Builder {
    nodes: Vec<Node>,
    /// The open elements, the root first.
    open: Vec<usize>,
    /// Start tags past [`MAX_DEPTH`] still open, whose end tags are ignored.
    deep: usize,
    /// Inside a script or style: its name, and how many are open.
    skipping: Option<(String, usize)>,
}

struct Sink(RefCell<Builder>);

impl TokenSink for Sink {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut builder = self.0.borrow_mut();
        match token {
            Token::TagToken(tag) => {
                let name = tag.name.to_string();
                match tag.kind {
                    TagKind::StartTag => {
                        let attribute = |wanted: &str| {
                            tag.attrs
                                .iter()
                                .find(|attribute| &*attribute.name.local == wanted)
                                .map(|attribute| attribute.value.to_string())
                        };
                        let (href, border) = (attribute("href"), attribute("border"));
                        builder.start(name, href, border, tag.self_closing);
                    }
                    TagKind::EndTag => builder.end(&name),
                }
            }
            Token::CharacterTokens(text) => builder.text(&text),
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

impl Builder {
    fn new() -> Self {
        let root = Node {
            kind: Kind::Element {
                name: String::new(),
                href: None,
                border: None,
            },
            children: Vec::new(),
        };
        Self {
            nodes: vec![root],
            open: vec![ROOT],
            deep: 0,
            skipping: None,
        }
    }

    fn current(&self) -> usize {
        self.open.last().copied().unwrap_or(ROOT)
    }

    fn add(&mut self, kind: Kind) -> usize {
        let id = self.nodes.len();
        self.nodes.push(Node {
            kind,
            children: Vec::new(),
        });
        let parent = self.current();
        self.nodes[parent].children.push(id);
        id
    }

    fn start(&mut self, name: String, href: Option<String>, border: Option<String>, self_closing: bool) {
        if let Some((skipped, open)) = &mut self.skipping {
            if *skipped == name {
                *open += 1;
            }
            return;
        }
        if SKIPPED.contains(&name.as_str()) {
            self.skipping = Some((name, 1));
            return;
        }
        let void = self_closing || VOID.contains(&name.as_str());
        if !void && self.open.len() > MAX_DEPTH {
            self.deep += 1;
            return;
        }
        let id = self.add(Kind::Element { name, href, border });
        if !void {
            self.open.push(id);
        }
    }

    fn end(&mut self, name: &str) {
        if let Some((skipped, open)) = &mut self.skipping {
            if skipped == name {
                *open -= 1;
                if *open == 0 {
                    self.skipping = None;
                }
            }
            return;
        }
        if self.deep > 0 {
            self.deep -= 1;
            return;
        }
        let at = self.open.iter().rposition(|&id| {
            id != ROOT && matches!(&self.nodes[id].kind, Kind::Element { name: open, .. } if open == name)
        });
        if let Some(at) = at {
            self.open.truncate(at);
        }
    }

    fn text(&mut self, text: &str) {
        if self.skipping.is_some() {
            return;
        }
        let parent = self.current();
        if let Some(&last) = self.nodes[parent].children.last()
            && let Kind::Text(kept) = &mut self.nodes[last].kind
        {
            kept.push_str(text);
            return;
        }
        self.add(Kind::Text(text.to_owned()));
    }
}

impl Tree {
    fn parse(html: &str) -> Self {
        let tokenizer = Tokenizer::new(Sink(RefCell::new(Builder::new())), TokenizerOpts::default());
        let input = BufferQueue::default();
        input.push_back(StrTendril::from_slice(html));
        while let TokenizerResult::Script(()) = tokenizer.feed(&input) {}
        tokenizer.end();
        let nodes = std::mem::take(&mut tokenizer.sink.0.borrow_mut().nodes);
        Self { nodes }
    }

    fn name(&self, id: usize) -> &str {
        match &self.nodes[id].kind {
            Kind::Element { name, .. } => name,
            Kind::Text(_) => "",
        }
    }

    fn is_block(&self, id: usize) -> bool {
        BLOCKS.contains(&self.name(id)) || matches!(self.name(id), "thead" | "tfoot" | "tr")
    }

    /// The blocks `id` holds, in order: its runs of text and the blocks between them.
    fn blocks(&self, id: usize, out: &mut Vec<String>) {
        let mut run = String::new();
        for &child in &self.nodes[id].children {
            if self.is_block(child) {
                flush(&mut run, out);
                self.block(child, out);
            } else {
                self.inline(child, &mut run);
            }
        }
        flush(&mut run, out);
    }

    fn block(&self, id: usize, out: &mut Vec<String>) {
        match self.name(id) {
            "ul" | "ol" => out.extend(self.list(id)),
            "blockquote" => {
                let mut inner = Vec::new();
                self.blocks(id, &mut inner);
                if !inner.is_empty() {
                    out.push(quoted(&inner.join("\n\n")));
                }
            }
            "pre" => {
                let mut text = String::new();
                self.raw(id, &mut text);
                // A line end right after `<pre>` is not part of the text.
                let text = text.strip_prefix('\n').unwrap_or(&text).trim_end();
                if !text.trim().is_empty() {
                    out.push(text.to_owned());
                }
            }
            "table" => self.table(id, out),
            "hr" => out.push(RULE.to_owned()),
            _ => self.blocks(id, out),
        }
    }

    fn inline(&self, id: usize, out: &mut String) {
        match &self.nodes[id].kind {
            Kind::Text(text) => push_words(out, text),
            Kind::Element { name, href, .. } => match name.as_str() {
                "br" => {
                    trim_spaces(out);
                    out.push('\n');
                }
                "img" => {}
                "a" => {
                    let mut words = String::new();
                    for &child in &self.nodes[id].children {
                        self.inline(child, &mut words);
                    }
                    if words.starts_with(' ') {
                        push_words(out, " ");
                    }
                    out.push_str(&link(words.trim(), href.as_deref()));
                    if words.ends_with(' ') {
                        push_words(out, " ");
                    }
                }
                _ => {
                    for &child in &self.nodes[id].children {
                        self.inline(child, out);
                    }
                }
            },
        }
    }

    /// The text of a `<pre>`, as written.
    fn raw(&self, id: usize, out: &mut String) {
        for &child in &self.nodes[id].children {
            match &self.nodes[child].kind {
                Kind::Text(text) => out.push_str(text),
                Kind::Element { name, .. } if name == "br" => out.push('\n'),
                Kind::Element { .. } => self.raw(child, out),
            }
        }
    }

    /// A list, one item a line: `- ` or its number before it, its further
    /// lines under its first.
    fn list(&self, id: usize) -> Option<String> {
        let ordered = self.name(id) == "ol";
        let mut lines: Vec<String> = Vec::new();
        let mut number = 0;
        let mut indent = 2;
        for &child in &self.nodes[id].children {
            let mut item = Vec::new();
            if self.name(child) == "li" {
                self.blocks(child, &mut item);
                number += 1;
                let marker = if ordered {
                    format!("{number}. ")
                } else {
                    "- ".to_owned()
                };
                indent = marker.chars().count();
                let body = item.join("\n");
                let mut rest = body.lines();
                match rest.next() {
                    Some(first) => lines.push(format!("{marker}{first}")),
                    None => lines.push(marker.trim_end().to_owned()),
                }
                lines.extend(rest.map(|line| indented(line, indent)));
            } else {
                // A list put straight inside a list, as some programs write
                // it, belongs under the item before it.
                if self.is_block(child) {
                    self.block(child, &mut item);
                } else {
                    let mut run = String::new();
                    self.inline(child, &mut run);
                    flush(&mut run, &mut item);
                }
                lines.extend(item.join("\n").lines().map(|line| indented(line, indent)));
            }
        }
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    /// A table: a data table as rows, its cells in columns between ` | `, a
    /// line under a heading row; a laid-out one (no lines, as a signature
    /// with its logo beside the text) as its cells' lines, one after another.
    fn table(&self, id: usize, out: &mut Vec<String>) {
        let rows = self.rows(id);
        let laid_out =
            matches!(&self.nodes[id].kind, Kind::Element { border: Some(border), .. } if border.trim() == "0");
        if laid_out {
            for &(cell, _) in rows.iter().flatten() {
                let mut inner = Vec::new();
                self.blocks(cell, &mut inner);
                if !inner.is_empty() {
                    out.push(inner.join("\n"));
                }
            }
            return;
        }
        let heading = rows
            .first()
            .is_some_and(|row| !row.is_empty() && row.iter().all(|&(_, th)| th));
        let mut cells: Vec<(Vec<String>, bool)> = Vec::new();
        for (at, row) in rows.iter().enumerate() {
            let texts: Vec<String> = row
                .iter()
                .map(|&(cell, _)| {
                    let mut inner = Vec::new();
                    self.blocks(cell, &mut inner);
                    let joined = inner.join(" ");
                    joined.split_whitespace().collect::<Vec<_>>().join(" ")
                })
                .collect();
            if texts.iter().any(|text| !text.is_empty()) {
                cells.push((texts, heading && at == 0));
            }
        }
        if cells.is_empty() {
            return;
        }
        let columns = cells.iter().map(|(row, _)| row.len()).max().unwrap_or(0);
        let mut widths = vec![0; columns];
        for (row, _) in &cells {
            for (column, text) in row.iter().enumerate() {
                widths[column] = widths[column].max(width(text).min(MAX_PAD));
            }
        }
        let mut lines = Vec::new();
        for (row, is_heading) in &cells {
            // Only the row's own cells: a short row is not padded out to
            // the widest one's columns.
            let parts: Vec<String> = row
                .iter()
                .enumerate()
                .map(|(column, text)| format!("{text}{}", " ".repeat(widths[column].saturating_sub(width(text)))))
                .collect();
            lines.push(parts.join(" | ").trim_end().to_owned());
            if *is_heading && cells.len() > 1 {
                let rule: Vec<String> = widths.iter().map(|&width| "-".repeat(width.max(1))).collect();
                lines.push(rule.join("-|-"));
            }
        }
        out.push(lines.join("\n"));
    }

    /// A table's rows: each cell, and whether it is a heading cell.
    fn rows(&self, table: usize) -> Vec<Vec<(usize, bool)>> {
        let mut rows = Vec::new();
        for &child in &self.nodes[table].children {
            match self.name(child) {
                "tr" => rows.push(self.cells(child)),
                "thead" | "tbody" | "tfoot" => {
                    for &row in &self.nodes[child].children {
                        if self.name(row) == "tr" {
                            rows.push(self.cells(row));
                        }
                    }
                }
                _ => {}
            }
        }
        rows
    }

    fn cells(&self, row: usize) -> Vec<(usize, bool)> {
        self.nodes[row]
            .children
            .iter()
            .filter_map(|&cell| match self.name(cell) {
                "td" => Some((cell, false)),
                "th" => Some((cell, true)),
                _ => None,
            })
            .collect()
    }
}

/// `text` as HTML shows it: each run of spaces and line ends as one space,
/// none at the start of a line. A no-break space is text and stays.
fn push_words(out: &mut String, text: &str) {
    for c in text.chars() {
        if matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0C') {
            if !(out.is_empty() || out.ends_with(' ') || out.ends_with('\n')) {
                out.push(' ');
            }
        } else {
            out.push(c);
        }
    }
}

fn trim_spaces(out: &mut String) {
    while out.ends_with(' ') {
        out.pop();
    }
}

/// A run of text as a block, if it says anything.
fn flush(run: &mut String, out: &mut Vec<String>) {
    let lines: Vec<&str> = run.split('\n').map(|line| line.trim_end_matches(' ')).collect();
    let text = lines.join("\n");
    let text = text.trim_matches(|c| c == ' ' || c == '\n');
    if !text.is_empty() {
        out.push(text.to_owned());
    }
    run.clear();
}

/// A link's words, and the address it leads to unless the words say it.
fn link(words: &str, href: Option<&str>) -> String {
    let Some(href) = href.map(str::trim).filter(|href| !href.is_empty()) else {
        return words.to_owned();
    };
    let address = href.strip_prefix("mailto:").unwrap_or(href);
    if words.is_empty() {
        address.to_owned()
    } else if bare(words) == bare(href) {
        words.to_owned()
    } else {
        format!("{words} <{address}>")
    }
}

/// An address as people write it: no scheme, no `www.`, no closing slash.
fn bare(address: &str) -> String {
    let address = address.strip_prefix("mailto:").unwrap_or(address);
    let address = address
        .strip_prefix("https://")
        .or_else(|| address.strip_prefix("http://"))
        .unwrap_or(address);
    let address = address.strip_prefix("www.").unwrap_or(address);
    address.trim_end_matches('/').to_lowercase()
}

/// `text` quoted, a `> ` before each line (`>` before an empty one, and one
/// more `>` before a line quoted already).
fn quoted(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            if line.is_empty() {
                ">".to_owned()
            } else if line.starts_with('>') {
                format!(">{line}")
            } else {
                format!("> {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn indented(line: &str, by: usize) -> String {
    if line.is_empty() {
        String::new()
    } else {
        format!("{}{line}", " ".repeat(by))
    }
}

/// How many columns `text` takes in a fixed-width font: Chinese, Japanese
/// and Korean characters and most emoji take two, combining marks none.
fn width(text: &str) -> usize {
    text.chars()
        .map(|c| match u32::from(c) {
            0x0300..=0x036F | 0x200B..=0x200F | 0xFE00..=0xFE0F => 0,
            0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1F64F
            | 0x1F900..=0x1F9FF
            | 0x20000..=0x3FFFD => 2,
            _ => 1,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_composed_message_keeps_its_headings_tables_lists_and_links() {
        let html = "<h2>Budget 2027</h2><p>Here are the <strong>numbers</strong>:</p>\
            <table border=\"1\" cellpadding=\"6\" cellspacing=\"0\"><tbody>\
            <tr><th><p style=\"margin: 0\">Item</p></th><th><p style=\"margin: 0\">Cost</p></th></tr>\
            <tr><td><p style=\"margin: 0\">Hosting</p></td><td><p style=\"margin: 0\">120 CHF</p></td></tr>\
            <tr><td><p style=\"margin: 0\">Domain</p></td><td><p style=\"margin: 0\">15 CHF</p></td></tr>\
            </tbody></table>\
            <ul><li><p style=\"margin: 0\">First point</p></li><li><p style=\"margin: 0\">Second point</p></li></ul>\
            <p>See <a href=\"https://example.com/plan\">the plan</a>.</p>";
        assert_eq!(
            from_html(html),
            "Budget 2027\n\n\
             Here are the numbers:\n\n\
             Item    | Cost\n\
             --------|--------\n\
             Hosting | 120 CHF\n\
             Domain  | 15 CHF\n\n\
             - First point\n\
             - Second point\n\n\
             See the plan <https://example.com/plan>."
        );
    }

    #[test]
    fn text_comes_back_as_written_from_the_html_it_makes() {
        for text in [
            "Hello",
            "Hello\nWorld\n\nSecond paragraph",
            "Thanks!\n\n> quoted line\n>\n> more",
            "Prix\u{a0}: 5 CHF",
            "Dear Ada,\n\nSee you on Monday.\n\nBest,\nLucien",
        ] {
            assert_eq!(from_html(&crate::compose::text_to_html(text)), text, "{text:?}");
        }
    }

    #[test]
    fn lists_keep_their_numbers_and_nesting() {
        let html = "<ol><li><p>One</p><ul><li><p>a</p></li><li><p>b</p></li></ul></li><li><p>Two</p></li></ol>\
            <ul><li></li><li><p>Last</p></li></ul>";
        assert_eq!(from_html(html), "1. One\n   - a\n   - b\n2. Two\n\n-\n- Last");
    }

    #[test]
    fn a_list_written_inside_a_list_goes_under_the_item_before() {
        let html = "<ul><li>a</li><ul><li>b</li></ul><li>c</li></ul>";
        assert_eq!(from_html(html), "- a\n  - b\n- c");
    }

    #[test]
    fn a_laid_out_table_reads_as_its_lines() {
        let html = "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\"><tbody><tr>\
            <td><img src=\"cid:logo@regards\" alt=\"Logo\"></td>\
            <td><p style=\"margin: 0\"><strong>Ada Lovelace</strong></p><p style=\"margin: 0\">Engines Ltd</p></td>\
            </tr></tbody></table>";
        assert_eq!(from_html(html), "Ada Lovelace\nEngines Ltd");
    }

    #[test]
    fn links_show_their_address_unless_their_words_say_it() {
        let html = "<p><a href=\"https://example.com/\">example.com</a> · \
            <a href=\"mailto:ada@example.com\">ada@example.com</a> · \
            <a href=\"mailto:ada@example.com\">Ada</a> · \
            <a href=\"https://example.com/logo\"><img src=\"cid:x\"></a> · \
            <a>no address</a></p>";
        assert_eq!(
            from_html(html),
            "example.com · ada@example.com · Ada <ada@example.com> · https://example.com/logo · no address"
        );
    }

    #[test]
    fn quotes_keep_their_marks_and_nesting() {
        let html = "<p>Thanks</p><p>On 1 Dec, Ada wrote:</p>\
            <blockquote type=\"cite\"><p>Hi</p><blockquote><p>older</p></blockquote></blockquote>";
        assert_eq!(from_html(html), "Thanks\n\nOn 1 Dec, Ada wrote:\n\n> Hi\n>\n>> older");
    }

    #[test]
    fn wide_characters_keep_columns_aligned() {
        let html = "<table border=\"1\"><tr><th>名前</th><th>値</th></tr><tr><td>Ada</td><td>1</td></tr></table>";
        assert_eq!(from_html(html), "名前 | 値\n-----|---\nAda  | 1");
    }

    #[test]
    fn spaces_collapse_as_html_shows_them() {
        let html = "<p>  Hello \n  <strong>Bob</strong>  <br>  next  </p><p></p><p><em>x</em></p>";
        assert_eq!(from_html(html), "Hello Bob\nnext\n\nx");
    }

    #[test]
    fn preformatted_text_stays_as_written() {
        assert_eq!(from_html("<pre>\nline 1\n  line 2\n</pre>"), "line 1\n  line 2");
    }

    #[test]
    fn scripts_styles_and_pictures_say_nothing() {
        let html = "<style>p { color: red }</style><script>alert(1)</script><p>Hi<img src=\"cid:a\"></p><hr><p>Bye</p>";
        assert_eq!(from_html(html), "Hi\n\n———\n\nBye");
    }

    #[test]
    fn a_long_cell_sticks_out_instead_of_pushing_its_column() {
        let long = "x".repeat(60);
        let html =
            format!("<table border=\"1\"><tr><td>a</td><td>1</td></tr><tr><td>{long}</td><td>2</td></tr></table>");
        let pad = " ".repeat(MAX_PAD - 1);
        assert_eq!(from_html(&html), format!("a{pad} | 1\n{long} | 2"));
    }

    #[test]
    fn a_ragged_table_stays_about_the_size_of_its_words() {
        // One row of many cells, then many rows of one: no row is padded
        // out to the widest one's columns.
        let many = 5_000;
        let html = format!(
            "<table border=\"1\"><tr>{}</tr>{}</table>",
            "<td>wide words here</td>".repeat(many),
            "<tr><td>a</td></tr>".repeat(many)
        );
        let text = from_html(&html);
        assert!(text.len() < 200_000, "{} bytes", text.len());
        assert!(text.ends_with("\na"), "{:?}", &text[text.len() - 20..]);
    }

    #[test]
    fn deep_nesting_stays_shallow() {
        let depth = 100_000;
        let html = format!(
            "{}deep{}",
            "<div><blockquote>".repeat(depth),
            "</blockquote></div>".repeat(depth)
        );
        let text = from_html(&html);
        assert!(text.ends_with("deep"), "{}", &text[text.len().saturating_sub(80)..]);
        assert!(text.len() < 200, "{} bytes", text.len());
    }

    #[test]
    fn nothing_written_is_empty() {
        assert_eq!(from_html(""), "");
        assert_eq!(from_html("<p></p><p> </p>"), "");
    }
}

//! The text of written HTML: a message's `text/plain` part, what is read of
//! a formatted draft without its formatting, and the same as Markdown for
//! an agent to read and write back ([`crate::markdown::from_html`]).
//!
//! Mail programs give each paragraph its own margins, so paragraphs stay a
//! blank line apart, as [`crate::compose::text_to_html`] reads them back. A
//! list item's or a table cell's paragraphs have none (the composer sends
//! them so): their lines stay together. Headings keep a line of their own,
//! lists their markers, data tables their rows, quotes their `> ` and links
//! their address. Pictures and styles go from plain text; Markdown keeps
//! what it can say.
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

/// Attributes the text needs: a link's address, whether a table draws
/// lines, a picture's address and description, a numbered list's first
/// number, a table cell's alignment.
const KEPT: [&str; 6] = ["href", "border", "src", "alt", "start", "style"];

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
    Walk {
        tree: &tree,
        markdown: None,
    }
    .text()
}

/// `html` as Markdown: [`from_html`], with the marks Markdown has for what
/// it shows, and its own text escaped. `picture` names a picture by its
/// address; one it does not name is left out.
pub(crate) fn markdown_from_html(html: &str, picture: Picture<'_>) -> String {
    let tree = Tree::parse(html);
    Walk {
        tree: &tree,
        markdown: Some(picture),
    }
    .text()
}

const ROOT: usize = 0;

enum Kind {
    /// An element, with the attributes the text needs ([`KEPT`]).
    Element {
        name: String,
        attributes: Vec<(String, String)>,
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
                        let attributes = tag
                            .attrs
                            .iter()
                            .filter(|attribute| KEPT.contains(&&*attribute.name.local))
                            .map(|attribute| (attribute.name.local.to_string(), attribute.value.to_string()))
                            .collect();
                        builder.start(name, attributes, tag.self_closing);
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
                attributes: Vec::new(),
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

    fn start(&mut self, name: String, attributes: Vec<(String, String)>, self_closing: bool) {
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
        let id = self.add(Kind::Element { name, attributes });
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

    fn attribute(&self, id: usize, wanted: &str) -> Option<&str> {
        match &self.nodes[id].kind {
            Kind::Element { attributes, .. } => attributes
                .iter()
                .find(|(name, _)| name == wanted)
                .map(|(_, value)| value.as_str()),
            Kind::Text(_) => None,
        }
    }

    fn is_block(&self, id: usize) -> bool {
        BLOCKS.contains(&self.name(id)) || matches!(self.name(id), "thead" | "tfoot" | "tr")
    }
}

/// How a picture is named in Markdown, by its address.
type Picture<'a> = &'a dyn Fn(&str) -> Option<String>;

/// A walk over the tree, writing plain text or Markdown.
struct Walk<'a> {
    tree: &'a Tree,
    /// Writing Markdown: how a picture is named by its address.
    markdown: Option<Picture<'a>>,
}

impl Walk<'_> {
    fn text(&self) -> String {
        let mut blocks = Vec::new();
        self.blocks(ROOT, &mut blocks);
        blocks.join("\n\n")
    }

    fn children(&self, id: usize) -> &[usize] {
        &self.tree.nodes[id].children
    }

    /// The blocks `id` holds, in order: its runs of text and the blocks between them.
    fn blocks(&self, id: usize, out: &mut Vec<String>) {
        let mut run = String::new();
        for &child in self.children(id) {
            if self.tree.is_block(child) {
                flush(&mut run, out);
                self.block(child, out);
            } else {
                self.inline(child, &mut run);
            }
        }
        flush(&mut run, out);
    }

    fn block(&self, id: usize, out: &mut Vec<String>) {
        let markdown = self.markdown.is_some();
        match self.tree.name(id) {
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
                    out.push(if markdown { fenced(text) } else { text.to_owned() });
                }
            }
            "table" => self.table(id, out),
            "hr" => out.push(if markdown { "---" } else { RULE }.to_owned()),
            name @ ("h1" | "h2" | "h3" | "h4" | "h5" | "h6") if markdown => {
                let mut inner = Vec::new();
                self.blocks(id, &mut inner);
                let mut words = inner.join(" ").replace('\n', " ");
                // `#` marks at the end, after a space, would close the heading.
                let marks = words.trim_end_matches('#').len();
                if marks < words.len() && words[..marks].ends_with(' ') {
                    words.insert(marks, '\\');
                }
                if !words.trim().is_empty() {
                    let marks = match name {
                        "h1" => "#",
                        "h2" => "##",
                        _ => "###",
                    };
                    out.push(format!("{marks} {words}"));
                }
            }
            _ => self.blocks(id, out),
        }
    }

    fn inline(&self, id: usize, out: &mut String) {
        let markdown = self.markdown.is_some();
        match &self.tree.nodes[id].kind {
            Kind::Text(text) => self.words(out, text),
            Kind::Element { name, .. } => match name.as_str() {
                "br" => {
                    trim_spaces(out);
                    out.push('\n');
                }
                "img" => {
                    if let Some(picture) = self.markdown
                        && let Some(name) = self.tree.attribute(id, "src").and_then(picture)
                    {
                        let alt = self.tree.attribute(id, "alt").unwrap_or_default();
                        let mut description = String::new();
                        self.words(&mut description, alt);
                        out.push_str(&format!("![{description}]({})", destination(&name)));
                    }
                }
                // Markdown links only to web and mail addresses, as Regards
                // sends: a link to anything else is its words.
                "a" if markdown
                    && !self
                        .tree
                        .attribute(id, "href")
                        .is_some_and(|href| web_or_mail(href.trim())) =>
                {
                    for &child in self.children(id) {
                        self.inline(child, out);
                    }
                }
                "a" => {
                    let (before, words, after) = self.apart(id);
                    if before {
                        push_words(out, " ");
                    }
                    // `!` right before `[` would make the link a picture.
                    if markdown && out.ends_with('!') {
                        out.insert(out.len() - 1, '\\');
                    }
                    out.push_str(&self.link(&words, self.tree.attribute(id, "href")));
                    if after {
                        push_words(out, " ");
                    }
                }
                "strong" | "b" if markdown => self.styled(id, "**", out),
                "em" | "i" if markdown => self.styled(id, "*", out),
                "s" | "strike" | "del" if markdown => self.styled(id, "~~", out),
                "code" if markdown => {
                    let mut code = String::new();
                    self.raw(id, &mut code);
                    let code = code.replace(['\n', '\r'], " ");
                    if !code.trim().is_empty() {
                        // Between more backticks than any run in it, and a
                        // space inside each when Markdown would take one off.
                        let fence = "`".repeat(longest_run(&code, '`') + 1);
                        let pad = code.starts_with('`')
                            || code.ends_with('`')
                            || (code.starts_with(' ') && code.ends_with(' '));
                        let pad = if pad { " " } else { "" };
                        out.push_str(&format!("{fence}{pad}{code}{pad}{fence}"));
                    }
                }
                _ => {
                    for &child in self.children(id) {
                        self.inline(child, out);
                    }
                }
            },
        }
    }

    /// The words of an element, apart from the spaces around them: whether
    /// it starts with one, its words, whether it ends with one.
    fn apart(&self, id: usize) -> (bool, String, bool) {
        // A mark first, so a space at the start is kept as HTML shows it.
        let mut words = String::from('\u{1}');
        for &child in self.children(id) {
            self.inline(child, &mut words);
        }
        let words = &words['\u{1}'.len_utf8()..];
        (
            words.starts_with(' '),
            words.trim_matches(' ').to_owned(),
            words.ends_with(' '),
        )
    }

    /// Words between Markdown's marks for a style, the spaces around them
    /// outside, where Markdown reads the marks.
    fn styled(&self, id: usize, mark: &str, out: &mut String) {
        let (before, words, after) = self.apart(id);
        if before {
            push_words(out, " ");
        }
        if !words.is_empty() {
            out.push_str(&format!("{mark}{words}{mark}"));
        }
        if after {
            push_words(out, " ");
        }
    }

    /// Text as HTML shows it ([`push_words`]); in Markdown, with what it
    /// would read as marks escaped.
    fn words(&self, out: &mut String, text: &str) {
        if self.markdown.is_none() {
            push_words(out, text);
            return;
        }
        let chars: Vec<char> = text.chars().collect();
        let mut at = 0;
        while at < chars.len() {
            let c = chars[at];
            at += 1;
            if is_space(c) {
                push_words(out, " ");
                continue;
            }
            if out.is_empty() || out.ends_with('\n') {
                // At the start of a line: a heading, a quote, a list item,
                // an underline.
                if matches!(c, '#' | '>' | '-' | '+' | '=') {
                    out.push('\\');
                } else if c.is_ascii_digit() {
                    let digits = 1 + chars[at..].iter().take_while(|c| c.is_ascii_digit()).count();
                    if digits <= 9
                        && let Some(&after @ ('.' | ')')) = chars.get(at - 1 + digits)
                    {
                        out.extend(&chars[at - 1..at - 1 + digits]);
                        out.push('\\');
                        out.push(after);
                        at += digits;
                        continue;
                    }
                }
            }
            let entity = c == '&' && entity_after(&chars[at..]);
            if entity || matches!(c, '\\' | '*' | '_' | '`' | '[' | ']' | '<' | '|' | '~') {
                out.push('\\');
            }
            out.push(c);
        }
    }

    /// A link: its words and address; in Markdown `[words](address)`, or
    /// `<address>` when the words say the address.
    fn link(&self, words: &str, href: Option<&str>) -> String {
        if self.markdown.is_none() {
            return link(words, href);
        }
        // Tabs and line ends are no part of an address (WHATWG URL).
        let href: Option<String> = href.map(|href| href.trim().replace(['\t', '\n', '\r'], ""));
        let Some(href) = href.filter(|href| web_or_mail(href)) else {
            return words.to_owned();
        };
        let said = words.replace('\\', "");
        if let Some(address) = href.strip_prefix("mailto:")
            && email(address)
            && (words.is_empty() || said == address)
        {
            return format!("<{address}>");
        }
        let bare = !href
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '<' || c == '>');
        if bare && (words.is_empty() || said == href) {
            return format!("<{href}>");
        }
        let words = if words.is_empty() {
            let mut text = String::new();
            self.words(&mut text, &href);
            text
        } else {
            words.to_owned()
        };
        format!("[{words}]({})", destination(&href))
    }

    /// The text of a `<pre>` or `<code>`, as written.
    fn raw(&self, id: usize, out: &mut String) {
        for &child in self.children(id) {
            match &self.tree.nodes[child].kind {
                Kind::Text(text) => out.push_str(text),
                Kind::Element { name, .. } if name == "br" => out.push('\n'),
                Kind::Element { .. } => self.raw(child, out),
            }
        }
    }

    /// A list, one item a line: `- ` or its number before it, its further
    /// lines under its first.
    fn list(&self, id: usize) -> Option<String> {
        let ordered = self.tree.name(id) == "ol";
        let first = self
            .tree
            .attribute(id, "start")
            .and_then(|start| start.trim().parse::<u64>().ok())
            .filter(|_| ordered)
            .unwrap_or(1);
        let mut lines: Vec<String> = Vec::new();
        let mut number = first;
        let mut indent = 2;
        for &child in self.children(id) {
            let mut item = Vec::new();
            if self.tree.name(child) == "li" {
                self.blocks(child, &mut item);
                let marker = if ordered {
                    format!("{number}. ")
                } else {
                    "- ".to_owned()
                };
                number += 1;
                indent = marker.chars().count();
                let body = if self.markdown.is_some() {
                    item_markdown(&item)
                } else {
                    item.join("\n")
                };
                let mut rest = body.lines();
                match rest.next() {
                    Some(first) => lines.push(format!("{marker}{first}")),
                    None => lines.push(marker.trim_end().to_owned()),
                }
                lines.extend(rest.map(|line| indented(line, indent)));
            } else {
                // A list put straight inside a list, as some programs write
                // it, belongs under the item before it.
                if self.tree.is_block(child) {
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
    /// line under a heading row (in Markdown, under the first row, with
    /// `|` at each end); a laid-out one (no lines, as a signature with its
    /// logo beside the text) as its cells' lines, one after another.
    fn table(&self, id: usize, out: &mut Vec<String>) {
        let rows = self.rows(id);
        if self
            .tree
            .attribute(id, "border")
            .is_some_and(|border| border.trim() == "0")
        {
            for &(cell, _) in rows.iter().flatten() {
                let mut inner = Vec::new();
                self.blocks(cell, &mut inner);
                if !inner.is_empty() {
                    out.push(inner.join("\n"));
                }
            }
            return;
        }
        let markdown = self.markdown.is_some();
        let heading = markdown
            || rows
                .first()
                .is_some_and(|row| !row.is_empty() && row.iter().all(|&(_, th)| th));
        let mut cells: Vec<Vec<String>> = Vec::new();
        for row in &rows {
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
                cells.push(texts);
            }
        }
        let columns = cells.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return;
        }
        // Markdown reads only as many cells in a row as its first has.
        if markdown {
            cells[0].resize(columns, String::new());
        }
        // Each column's alignment, from the first cell of it that has one.
        let aligns: Vec<Option<&str>> = (0..columns)
            .map(|column| {
                rows.iter()
                    .filter_map(|row| row.get(column))
                    .find_map(|&(cell, _)| self.tree.attribute(cell, "style").and_then(text_align))
            })
            .collect();
        // A Markdown rule takes three dashes at least.
        let mut widths = vec![if markdown { 3 } else { 0 }; columns];
        for row in &cells {
            for (column, text) in row.iter().enumerate() {
                widths[column] = widths[column].max(width(text).min(MAX_PAD));
            }
        }
        let mut lines = Vec::new();
        for (at, row) in cells.iter().enumerate() {
            // Only the row's own cells: a short row is not padded out to
            // the widest one's columns.
            let parts: Vec<String> = row
                .iter()
                .enumerate()
                .map(|(column, text)| format!("{text}{}", " ".repeat(widths[column].saturating_sub(width(text)))))
                .collect();
            let line = parts.join(" | ");
            lines.push(if markdown {
                format!("| {line} |")
            } else {
                line.trim_end().to_owned()
            });
            if at == 0 && heading && (markdown || cells.len() > 1) {
                let rule: Vec<String> = widths
                    .iter()
                    .zip(&aligns)
                    .map(|(&width, align)| {
                        let width = width.max(1);
                        match align.filter(|_| markdown) {
                            Some("left") => format!(":{}", "-".repeat(width - 1)),
                            Some("right") => format!("{}:", "-".repeat(width - 1)),
                            Some(_) => format!(":{}:", "-".repeat(width - 2)),
                            None => "-".repeat(width),
                        }
                    })
                    .collect();
                lines.push(if markdown {
                    format!("| {} |", rule.join(" | "))
                } else {
                    rule.join("-|-")
                });
            }
        }
        out.push(lines.join("\n"));
    }

    /// A table's rows: each cell, and whether it is a heading cell.
    fn rows(&self, table: usize) -> Vec<Vec<(usize, bool)>> {
        let mut rows = Vec::new();
        for &child in self.children(table) {
            match self.tree.name(child) {
                "tr" => rows.push(self.cells(child)),
                "thead" | "tbody" | "tfoot" => {
                    for &row in self.children(child) {
                        if self.tree.name(row) == "tr" {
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
        self.children(row)
            .iter()
            .filter_map(|&cell| match self.tree.name(cell) {
                "td" => Some((cell, false)),
                "th" => Some((cell, true)),
                _ => None,
            })
            .collect()
    }
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0C')
}

/// `text` as HTML shows it: each run of spaces and line ends as one space,
/// none at the start of a line. A no-break space is text and stays.
fn push_words(out: &mut String, text: &str) {
    for c in text.chars() {
        if is_space(c) {
            if !(out.is_empty() || out.ends_with(' ') || out.ends_with('\n') || out.ends_with('\u{1}')) {
                out.push(' ');
            } else if out.ends_with('\u{1}') {
                // Right after the mark that starts an element's words: kept,
                // as the element's own space before its words.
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

/// A link Markdown keeps: to a web page or a mail address.
fn web_or_mail(address: &str) -> bool {
    let lower = address.to_ascii_lowercase();
    ["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme) && lower.len() > scheme.len())
}

/// A link's or picture's address as Markdown takes it: between `<` and `>`
/// when it holds a space or a bracket, and a backslash before what Markdown
/// would read otherwise (a backslash, an angle bracket, an entity).
fn destination(address: &str) -> String {
    let wrap = address
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '(' | ')' | '<' | '>'));
    let chars: Vec<char> = address.chars().collect();
    let mut out = String::with_capacity(address.len() + 2);
    if wrap {
        out.push('<');
    }
    for (at, &c) in chars.iter().enumerate() {
        if matches!(c, '\\' | '<' | '>') || (c == '&' && entity_after(&chars[at + 1..])) {
            out.push('\\');
        }
        out.push(c);
    }
    if wrap {
        out.push('>');
    }
    out
}

/// A list item's blocks as Markdown: a line apart where the next one
/// starts a list, a quote, a heading or code of its own, else a blank line
/// apart, which Markdown needs to read two paragraphs as two (the list
/// stays as tight in the HTML all the same). A list numbered from
/// anything but 1, a rule or a table cannot follow a paragraph that close.
fn item_markdown(blocks: &[String]) -> String {
    let mut out = String::new();
    for (at, block) in blocks.iter().enumerate() {
        if at > 0 {
            let own = ["- ", "1. ", ">", "#", "```"]
                .iter()
                .any(|start| block.starts_with(start));
            out.push_str(if own { "\n" } else { "\n\n" });
        }
        out.push_str(block);
    }
    out
}

/// Whether what follows a `&` would read as an HTML entity: `name;`,
/// `#123;` or `#x1F;`.
fn entity_after(chars: &[char]) -> bool {
    let chars = chars.strip_prefix(&['#']).unwrap_or(chars);
    let name = chars.iter().take_while(|c| c.is_ascii_alphanumeric()).count();
    name > 0 && chars.get(name) == Some(&';')
}

/// Whether Markdown reads `<address>` as a mail address (CommonMark's
/// rule: no scheme, one `@`, a domain of letters, digits and hyphens).
fn email(address: &str) -> bool {
    let Some((local, domain)) = address.split_once('@') else {
        return false;
    };
    let local_ok = !local.is_empty()
        && local
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".!#$%&'*+/=?^_`{|}~-".contains(c));
    let label_ok = |label: &str| {
        (1..=63).contains(&label.len())
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    local_ok && domain.split('.').all(label_ok)
}

/// The longest run of `wanted` in `text`.
fn longest_run(text: &str, wanted: char) -> usize {
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        run = if c == wanted { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    longest
}

/// A table cell's alignment, from its `style`: `left`, `center` or `right`.
fn text_align(style: &str) -> Option<&'static str> {
    style.split(';').find_map(|declaration| {
        let (property, value) = declaration.split_once(':')?;
        if !property.trim().eq_ignore_ascii_case("text-align") {
            return None;
        }
        match value.trim().to_ascii_lowercase().as_str() {
            "left" => Some("left"),
            "center" => Some("center"),
            "right" => Some("right"),
            _ => None,
        }
    })
}

/// Text as a Markdown code block, between fences longer than any in it.
fn fenced(text: &str) -> String {
    let longest = text
        .lines()
        .map(|line| line.trim_start().chars().take_while(|&c| c == '`').count())
        .max()
        .unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}\n{text}\n{fence}")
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

    #[test]
    fn a_space_at_the_edge_of_a_link_stays_a_space() {
        assert_eq!(
            from_html("<p>see<a href=\"https://example.com/plan\"> the plan </a>now</p>"),
            "see the plan <https://example.com/plan> now"
        );
    }

    #[test]
    fn a_numbered_list_counts_from_its_first_number() {
        assert_eq!(
            from_html("<ol start=\"7\"><li>seven</li><li>eight</li></ol><ul start=\"3\"><li>dot</li></ul>"),
            "7. seven\n8. eight\n\n- dot"
        );
    }
}

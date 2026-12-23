//! A formatted draft's top-level blocks, as written: its paragraphs,
//! headings, lists, tables and quotes (ADR-0023 §5–§7).
//!
//! What an agent wrote is told from the signature and the quote below it
//! block by block, by their text ([`tail_start`]): the person's editor
//! writes the same blocks with other markup, never with other words. A block
//! an agent leaves as it was keeps its HTML exactly
//! ([`crate::markdown::revise`]).
//!
//! The HTML is written HTML, as [`crate::html::sanitize_outgoing`] gives it:
//! tags well formed, attribute values quoted, no comments or scripts. Other
//! HTML still splits, less finely.

/// Elements that stand as blocks of their own at the top level.
const BLOCKS: [&str; 32] = [
    "address",
    "article",
    "aside",
    "blockquote",
    "center",
    "details",
    "div",
    "dl",
    "fieldset",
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
    "table",
    "tbody",
    "tr",
    "summary",
    "ul",
];

/// Elements that never hold anything.
const VOID: [&str; 13] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr",
];

/// `html`'s top-level blocks, each as written: a block element with all it
/// holds, or a run of text and inline elements between two of them.
/// Whitespace between blocks belongs to none.
pub fn split(html: &str) -> Vec<&str> {
    let mut blocks = Vec::new();
    // The open elements' names, and where the open top-level block starts.
    let mut open: Vec<String> = Vec::new();
    let mut start = 0;
    // A run of text and inline elements at the top level: where it starts.
    let mut run: Option<usize> = None;
    let mut at = 0;
    while let Some(found) = html[at..].find(|c: char| c == '<' || !c.is_ascii_whitespace() && open.is_empty()) {
        let here = at + found;
        if !html[here..].starts_with('<') {
            // Text at the top level.
            run.get_or_insert(here);
            at = here + html[here..].find('<').unwrap_or(html.len() - here);
            continue;
        }
        if let Some(comment) = html[here..].strip_prefix("<!--") {
            at = comment.find("-->").map_or(html.len(), |end| here + 4 + end + 3);
            continue;
        }
        let Some(tag) = tag_at(html, here) else {
            // A `<` that starts no tag is text.
            if open.is_empty() {
                run.get_or_insert(here);
            }
            at = here + 1;
            continue;
        };
        match tag.kind {
            Kind::Start => {
                let block = BLOCKS.contains(&tag.name.as_str());
                let void = tag.self_closing || VOID.contains(&tag.name.as_str());
                if open.is_empty() {
                    if block {
                        end_run(html, &mut run, here, &mut blocks);
                        start = here;
                        if void {
                            blocks.push(&html[here..tag.end]);
                        }
                    } else {
                        run.get_or_insert(here);
                    }
                }
                if !void {
                    open.push(tag.name);
                }
            }
            Kind::End => {
                if let Some(position) = open.iter().rposition(|name| *name == tag.name) {
                    open.truncate(position);
                    if open.is_empty() && run.is_none() {
                        blocks.push(&html[start..tag.end]);
                    }
                }
            }
        }
        at = tag.end;
    }
    if !open.is_empty() && run.is_none() {
        // Left open: the rest is its.
        blocks.push(html[start..].trim_end());
    }
    end_run(html, &mut run, html.len(), &mut blocks);
    blocks
}

/// The run of text and inline elements from `run` to `until`, as a block if
/// it says anything.
fn end_run<'a>(html: &'a str, run: &mut Option<usize>, until: usize, blocks: &mut Vec<&'a str>) {
    if let Some(from) = run.take() {
        let text = html[from..until].trim_end();
        if !text.is_empty() {
            blocks.push(text);
        }
    }
}

/// Where the signature and the quote below a draft's words start among
/// its `blocks`: the first block from which on their text is `kept`, the
/// text they had when the draft was made ([`crate::plain::from_html`]).
/// Blocks without text right above it (a signature's logo, say) count in
/// up to `count` blocks in all, as many as there were. `None` when the text
/// is not there any more: the person changed the signature or the quote.
pub fn tail_start(blocks: &[&str], kept: &str, count: usize) -> Option<usize> {
    let kept = kept.trim();
    if kept.is_empty() {
        return None;
    }
    let mut rest = kept;
    let mut found = None;
    for (at, block) in blocks.iter().enumerate().rev() {
        let text = crate::plain::from_html(block);
        if text.is_empty() {
            continue;
        }
        if rest == text {
            found = Some(at);
            break;
        }
        rest = rest
            .strip_suffix(text.as_str())
            .and_then(|above| above.strip_suffix("\n\n"))?;
    }
    let mut start = found?;
    while start > 0 && blocks.len() - start < count && crate::plain::from_html(blocks[start - 1]).is_empty() {
        start -= 1;
    }
    Some(start)
}

enum Kind {
    Start,
    End,
}

struct Tag {
    kind: Kind,
    /// Lowercase.
    name: String,
    self_closing: bool,
    /// Just past its `>`.
    end: usize,
}

/// The tag `html` holds at `at` (a `<`), if one starts there.
fn tag_at(html: &str, at: usize) -> Option<Tag> {
    let rest = &html[at + 1..];
    let (kind, rest, from) = match rest.strip_prefix('/') {
        Some(rest) => (Kind::End, rest, at + 2),
        None => (Kind::Start, rest, at + 1),
    };
    let name_len = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .unwrap_or(rest.len());
    if name_len == 0 || !rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let name = rest[..name_len].to_ascii_lowercase();
    // To its `>`, past quoted attribute values, which may hold one.
    let mut quote = None;
    let mut last = '\0';
    for (offset, c) in html[from + name_len..].char_indices() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => {
                return Some(Tag {
                    kind,
                    name,
                    self_closing: last == '/',
                    end: from + name_len + offset + 1,
                });
            }
            (None, '<') => return None,
            _ => {}
        }
        last = c;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_split_as_written() {
        let html = "<p>One <strong>two</strong></p><table border=\"1\"><tbody><tr><td><p>x</p></td></tr></tbody></table>\
            <hr><ul><li><p>a</p><ul><li>b</li></ul></li></ul>loose <em>text</em><br>more<blockquote type=\"cite\"><p>q</p></blockquote>";
        assert_eq!(
            split(html),
            [
                "<p>One <strong>two</strong></p>",
                "<table border=\"1\"><tbody><tr><td><p>x</p></td></tr></tbody></table>",
                "<hr>",
                "<ul><li><p>a</p><ul><li>b</li></ul></li></ul>",
                "loose <em>text</em><br>more",
                "<blockquote type=\"cite\"><p>q</p></blockquote>",
            ]
        );
    }

    #[test]
    fn what_looks_like_a_tag_inside_an_attribute_or_text_is_not_one() {
        let html = "<p><img src=\"cid:a\" alt=\"a <p> b>\"></p><p>1 &lt; 2 > 0</p>\n\n<p>x < y</p>";
        assert_eq!(
            split(html),
            [
                "<p><img src=\"cid:a\" alt=\"a <p> b>\"></p>",
                "<p>1 &lt; 2 > 0</p>",
                "<p>x < y</p>"
            ]
        );
        assert_eq!(split(""), Vec::<&str>::new());
        assert_eq!(split("  \n "), Vec::<&str>::new());
        assert_eq!(split("<p>open"), ["<p>open"]);
        assert_eq!(split("text</div><p>a</p>"), ["text</div>", "<p>a</p>"]);
    }

    #[test]
    fn the_signature_and_quote_are_found_by_their_text() {
        let blocks = [
            "<p>Hello Bob,</p>",
            "<p>See you.</p>",
            "<p><img src=\"cid:logo\" alt=\"\"></p>",
            "<p><strong>Ada</strong></p>",
            "<p>On Monday, Bob wrote:</p>",
            "<blockquote type=\"cite\"><p>Lunch?</p></blockquote>",
        ];
        let kept = "Ada\n\nOn Monday, Bob wrote:\n\n> Lunch?";
        assert_eq!(tail_start(&blocks, kept, 4), Some(2));
        // Fewer blocks then: the picture above is the words'.
        assert_eq!(tail_start(&blocks, kept, 3), Some(3));
        // The person's editor writes them with other markup.
        let edited = [
            "<p>Hello Bob, again</p>",
            "<p><b>Ada</b></p>",
            "<p>On Monday, Bob wrote:</p>",
            "<blockquote><p>Lunch?</p></blockquote>",
        ];
        assert_eq!(tail_start(&edited, kept, 3), Some(1));
        // A changed quote is the words', all of it.
        let changed = [
            "<p>Hi</p>",
            "<p>Ada</p>",
            "<p>On Monday, Bob wrote:</p>",
            "<blockquote><p>Lunch at one?</p></blockquote>",
        ];
        assert_eq!(tail_start(&changed, kept, 3), None);
        assert_eq!(tail_start(&blocks, "", 0), None);
    }
}

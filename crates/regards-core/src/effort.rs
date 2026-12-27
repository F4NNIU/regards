//! Whether HTML is safe to parse: how much work reading it takes, not how
//! long it is. A small message can cost a parser minutes and gigabytes:
//! elements nested thousands deep, end tags that close nothing (each looks
//! through every open element), formatting never closed (made again in every
//! paragraph after it), thousands of attributes on one tag (each compared
//! with those before it). Counting tags catches only some of these.
//!
//! So the HTML is first read by the parser itself into nothing: a tree that
//! keeps no nodes and counts what the parser asks of it, a little at a time,
//! and stops past a limit. What is counted does not depend on the computer,
//! so a message always gets the same answer. Attributes are looked at before
//! that ([`crowded_tag`]): the parser compares them before the tree hears of
//! the tag.

use html5ever::interface::{ElemName, ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::{Attribute, LocalName, Namespace, ParseOpts, QualName, local_name, ns, parse_fragment};
use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

/// What the parser may ask of the tree: elements looked at, compared and
/// moved. A long newsletter needs a hundred thousand; some 7,700 elements
/// nested in each other reach this, in about a third of a second.
const MAX_STEPS: usize = 60_000_000;
/// Bytes of elements made (names and attributes), those the parser repeats by
/// itself included. Pictures in the text (`data:`) are attributes too.
const MAX_MADE: usize = 64 * 1024 * 1024;
/// Elements made, those the parser repeats by itself included.
const MAX_ELEMENTS: usize = 100_000;
/// Attributes on one tag. Real tags have a dozen or two.
const MAX_ATTRIBUTES: u32 = 256;
/// Bytes given to the parser between two looks at the counts.
const CHUNK: usize = 1024;

/// Whether parsing `html` (as a fragment, as the sanitiser does) would take
/// more work than any real message needs.
pub(crate) fn too_much(html: &str) -> bool {
    if crowded_tag(html) {
        return true;
    }
    let counts = Rc::new(Counts::default());
    let context = QualName::new(None, ns!(html), local_name!("div"));
    let mut parser = parse_fragment(
        Counter(Rc::clone(&counts)),
        ParseOpts::default(),
        context,
        vec![],
        false,
    );
    let mut rest = html;
    while !rest.is_empty() {
        let (chunk, after) = rest.split_at(rest.floor_char_boundary(CHUNK));
        parser.process(StrTendril::from_slice(chunk));
        if counts.over() {
            return true;
        }
        rest = after;
    }
    parser.finish();
    counts.over()
}

/// Whether some tag may have more than [`MAX_ATTRIBUTES`].
///
/// Where a tag starts depends on what comes before (a comment, a style
/// sheet, another tag's attribute), and a hostile message can make a simpler
/// reader than the parser lose its place. So every `<a` and `</a` counts as
/// the start of one, all read together in one pass: for each place in a tag
/// (HTML standard, 13.2.5.8 and on), the most attributes any of them has.
fn crowded_tag(html: &str) -> bool {
    /// The places in a tag, by index.
    const NAME: usize = 0;
    const BEFORE: usize = 1;
    const ATTRIBUTE: usize = 2;
    const AFTER: usize = 3;
    const BEFORE_VALUE: usize = 4;
    const DOUBLE: usize = 5;
    const SINGLE: usize = 6;
    const UNQUOTED: usize = 7;
    const AFTER_VALUE: usize = 8;

    let mut at: [Option<u32>; 9] = [None; 9];
    let (mut last, mut before_last) = (0u8, 0u8);
    for &byte in html.as_bytes() {
        let mut next: [Option<u32>; 9] = [None; 9];
        for (place, count) in at.iter().enumerate() {
            let Some(count) = *count else { continue };
            let space = matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0c);
            let to = match place {
                DOUBLE if byte == b'"' => Some((AFTER_VALUE, count)),
                SINGLE if byte == b'\'' => Some((AFTER_VALUE, count)),
                DOUBLE | SINGLE => Some((place, count)),
                // The tag ends.
                _ if byte == b'>' => None,
                BEFORE_VALUE if space => Some((BEFORE_VALUE, count)),
                BEFORE_VALUE if byte == b'"' => Some((DOUBLE, count)),
                BEFORE_VALUE if byte == b'\'' => Some((SINGLE, count)),
                BEFORE_VALUE => Some((UNQUOTED, count)),
                UNQUOTED if space => Some((BEFORE, count)),
                UNQUOTED => Some((UNQUOTED, count)),
                ATTRIBUTE | AFTER if space => Some((AFTER, count)),
                _ if space || byte == b'/' => Some((BEFORE, count)),
                NAME => Some((NAME, count)),
                ATTRIBUTE | AFTER if byte == b'=' => Some((BEFORE_VALUE, count)),
                ATTRIBUTE => Some((ATTRIBUTE, count)),
                _ => Some((ATTRIBUTE, count + 1)),
            };
            if let Some((place, count)) = to {
                if count > MAX_ATTRIBUTES {
                    return true;
                }
                next[place] = next[place].max(Some(count));
            }
        }
        if byte.is_ascii_alphabetic() && (last == b'<' || (last == b'/' && before_last == b'<')) {
            next[NAME] = next[NAME].or(Some(0));
        }
        at = next;
        (before_last, last) = (last, byte);
    }
    false
}

#[derive(Default)]
struct Counts {
    steps: Cell<usize>,
    made: Cell<usize>,
    elements: Cell<usize>,
}

impl Counts {
    fn over(&self) -> bool {
        self.steps.get() > MAX_STEPS || self.made.get() > MAX_MADE || self.elements.get() > MAX_ELEMENTS
    }

    fn step(&self) {
        self.steps.set(self.steps.get() + 1);
    }
}

/// The tree that keeps nothing. A node is its name, which is what the parser
/// asks for, and is itself only as long as the parser holds it.
struct Counter(Rc<Counts>);

type Node = Rc<QualName>;

#[derive(Debug)]
struct Name<'a>(&'a QualName);

impl ElemName for Name<'_> {
    fn ns(&self) -> &Namespace {
        &self.0.ns
    }

    fn local_name(&self) -> &LocalName {
        &self.0.local
    }
}

/// A node with no name: the document, a comment.
fn nameless() -> Node {
    Rc::new(QualName::new(None, ns!(), local_name!("")))
}

impl TreeSink for Counter {
    type Handle = Node;
    type Output = ();
    type ElemName<'a> = Name<'a>;

    fn finish(self) {}

    fn parse_error(&self, _: Cow<'static, str>) {}

    fn get_document(&self) -> Node {
        nameless()
    }

    fn elem_name<'a>(&'a self, target: &'a Node) -> Name<'a> {
        self.0.step();
        Name(target)
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, _: ElementFlags) -> Node {
        let bytes: usize = attrs
            .iter()
            .map(|attribute| attribute.name.local.len() + attribute.value.len())
            .sum();
        self.0.elements.set(self.0.elements.get() + 1);
        self.0
            .made
            .set(self.0.made.get().saturating_add(name.local.len() + bytes));
        Rc::new(name)
    }

    fn create_comment(&self, _: StrTendril) -> Node {
        nameless()
    }

    fn create_pi(&self, _: StrTendril, _: StrTendril) -> Node {
        nameless()
    }

    fn append(&self, _: &Node, _: NodeOrText<Node>) {
        self.0.step();
    }

    fn append_based_on_parent_node(&self, _: &Node, _: &Node, _: NodeOrText<Node>) {
        self.0.step();
    }

    fn append_doctype_to_document(&self, _: StrTendril, _: StrTendril, _: StrTendril) {}

    fn get_template_contents(&self, target: &Node) -> Node {
        Rc::clone(target)
    }

    fn same_node(&self, x: &Node, y: &Node) -> bool {
        self.0.step();
        Rc::ptr_eq(x, y)
    }

    fn set_quirks_mode(&self, _: QuirksMode) {}

    fn append_before_sibling(&self, _: &Node, _: NodeOrText<Node>) {
        self.0.step();
    }

    fn add_attrs_if_missing(&self, _: &Node, _: Vec<Attribute>) {
        self.0.step();
    }

    fn remove_from_parent(&self, _: &Node) {
        self.0.step();
    }

    fn reparent_children(&self, _: &Node, _: &Node) {
        self.0.step();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How much of each limit `html` takes.
    fn counted(html: &str) -> (usize, usize, usize) {
        let counts = Rc::new(Counts::default());
        let context = QualName::new(None, ns!(html), local_name!("div"));
        parse_fragment(
            Counter(Rc::clone(&counts)),
            ParseOpts::default(),
            context,
            vec![],
            false,
        )
        .one(html);
        (counts.steps.get(), counts.made.get(), counts.elements.get())
    }

    #[test]
    fn ordinary_mail_is_far_from_the_limits() {
        // A long newsletter: tables in tables, formatting closed as it should be.
        let row = "<tr><td class=\"a\" style=\"padding:4px\"><table width=\"100%\"><tbody><tr><td><p>Hi <b>there</b>, \
                   <a href=\"https://example.org/?a=1&amp;b=2\"><font color=\"#333\">read</font></a></p></td></tr></tbody></table></td></tr>";
        let html = format!("<table><tbody>{}</tbody></table>", row.repeat(1_000));
        assert!(!too_much(&html));
        let (steps, made, elements) = counted(&html);
        assert!(steps < MAX_STEPS / 20, "{steps} steps");
        assert!(made < MAX_MADE / 20, "{made} bytes");
        assert!(elements < MAX_ELEMENTS / 5, "{elements} elements");
    }

    #[test]
    fn pictures_in_the_text_are_not_too_much() {
        assert!(!too_much(&format!(
            "<p><img src=\"data:image/png;base64,{}\"></p>",
            "QUJD".repeat(1_000_000)
        )));
    }

    #[test]
    fn end_tags_that_close_nothing_are_counted() {
        assert!(too_much(&format!(
            "{}{}",
            "<span>".repeat(14_000),
            "</b>".repeat(40_000)
        )));
    }

    #[test]
    fn formatting_repeated_in_every_paragraph_is_counted() {
        let bold: String = (0..1_000).map(|i| format!("<b id=a{i}>")).collect();
        assert!(too_much(&format!("<p>{bold}{}", "</p><p>x".repeat(1_000))));
        // A few of them, with a lot in each.
        let font: String = (0..50)
            .map(|i| format!("<font face=\"{i}{}\">", "x".repeat(10_000)))
            .collect();
        assert!(too_much(&format!("<p>{font}{}", "</p><p>x".repeat(1_000))));
    }

    #[test]
    fn a_tag_crowded_with_attributes_is_refused_wherever_it_hides() {
        let many: String = (0..400).map(|i| format!(" a{i}")).collect();
        for hidden in [
            format!("<a{many}>x</a>"),
            format!("</a{many}>"),
            format!("<a{}>", many.replace(' ', "/")),
            format!("<a{}>", many.replacen(' ', "/", 1).replace(' ', "=\"\"")),
            format!("<a{}>", many.replacen(' ', "/", 1).replace(' ', "='>' ")),
            format!("<a x=\">\"{many}>"),
            format!("<!-- <a x=\" --><b{many}>"),
            format!("<style><a x='</style><b{many}>"),
            format!("<a{many}"),
        ] {
            assert!(crowded_tag(&hidden), "{}", &hidden[..40]);
        }
        let some: String = (0..200).map(|i| format!(" a{i}=\"1\"")).collect();
        assert!(!crowded_tag(&format!("<a{some}>").repeat(50)));
        assert!(!crowded_tag(&"a < b and c </ d \" ' = ".repeat(1_000)));
    }
}

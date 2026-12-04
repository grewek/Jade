//! The block parser against pulldown-cmark (#141, #133): the same kinds and
//! source ranges for the blocks both build, on the places where SPEC.md
//! agrees with CommonMark.
//!
//! What is compared: the blocks directly in the document. A paragraph, a
//! heading and a thematic break must be the same kind with the same range;
//! every other construct is `Other` on both sides (its own type comes with
//! its stage), but must still cover the same lines, since a paragraph is cut
//! by what comes after it. Ranges are compared on whole lines, without
//! trailing white space.
//!
//! Where Jade deliberately differs, the text is left out of the generated
//! cases and the difference is pinned by a test of its own below:
//! - K35 / I-HTML-1: a raw HTML line is text, CommonMark opens an HTML block.
//! - K10 / K34 / B-TAG-*: container tag lines end a paragraph and an
//!   unfinished `$$`; CommonMark reads them as HTML.
//! - B-MATH-*: `$$` blocks are not CommonMark.
//! - Quotes, lists, tables and reference definitions are not delimited yet
//!   (step 141-2b, which brings its own differential cases), so the generated
//!   lines contain none of them.

#![allow(clippy::unwrap_used)]

use jade_layout::blocks::Kind;
use jade_layout::parse::parse;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

#[derive(Debug, PartialEq, Eq)]
enum Shape {
    Paragraph,
    Heading,
    ThematicBreak,
    Other,
}

type Found = Vec<(Shape, usize, usize)>;

/// `start..end` moved to whole lines, without trailing white space.
fn whole_lines(text: &str, start: usize, end: usize) -> (usize, usize) {
    let start = text[..start].rfind('\n').map_or(0, |i| i + 1);
    (start, start + text[start..end].trim_end().len())
}

fn jade(text: &str) -> Found {
    let tree = parse(text);
    assert!(tree.is_exact_for(text), "{text:?}: {tree:?}");
    tree.blocks()
        .iter()
        .map(|b| {
            let shape = match b.kind {
                Kind::Paragraph => Shape::Paragraph,
                Kind::Heading => Shape::Heading,
                Kind::ThematicBreak => Shape::ThematicBreak,
                Kind::Deferred(_) => Shape::Other,
            };
            let (start, end) = whole_lines(text, b.range.start, b.range.end);
            (shape, start, end)
        })
        .collect()
}

fn commonmark(text: &str) -> Found {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    let (mut found, mut depth) = (Vec::new(), 0);
    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        let shape = match &event {
            Event::Start(tag) if depth == 0 => Some(match tag {
                Tag::Paragraph => Shape::Paragraph,
                Tag::Heading { .. } => Shape::Heading,
                _ => Shape::Other,
            }),
            Event::Rule if depth == 0 => Some(Shape::ThematicBreak),
            _ => None,
        };
        match event {
            Event::Start(_) => depth += 1,
            Event::End(TagEnd::Item) | Event::End(_) => depth -= 1,
            _ => {}
        }
        if let Some(shape) = shape {
            let (start, end) = whole_lines(text, range.start, range.end);
            found.push((shape, start, end));
        }
    }
    found
}

fn assert_agree(text: &str) {
    assert_eq!(jade(text), commonmark(text), "{text:?}");
}

#[test]
fn the_three_block_types_agree_on_the_examples() {
    for text in [
        "foo\n",
        "foo\nbar\n\nbaz",
        "# a\n## b ##\n#c\n",
        "   # indented\n    # code\n",
        "foo\n---\n",
        "foo\nbar\n===\n\nbaz\n",
        "foo\n\n---\n\nbar",
        "- - -\n***\n_ _ _\n",
        "foo\n***\nbar",
        "foo\n    continues\n",
        "foo\n```\ncode\n```\nbar\n",
        "~~~\nopen fence\n# not a heading\n",
        "    code\n\n    more\n\nfoo\n",
        "a\r\nb\r\n\r\n# h\r\n",
    ] {
        assert_agree(text);
    }
}

/// A small deterministic generator (xorshift), so a failure repeats.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Lines both parsers read the same way. Left out on purpose: `<`, `$$`, and what
/// the header lists.
const LINES: &[&str] = &[
    "",
    "",
    "foo",
    "bar baz",
    "# h",
    "## h ##",
    "#hash",
    "  # i",
    "---",
    "***",
    "- - -",
    "===",
    "  ===",
    "-- -",
    "_ _ _",
    "   ***",
    "```",
    "~~~",
    "```rs",
    "  ```",
    "~~~ x",
    "``` a`b",
    "```` x",
    "~~~~",
    "````",
    "    code",
    "\tcode",
    "  para",
    "text `c`",
    "***bold***",
    "Foo  ",
    "=",
];

#[test]
fn generated_notes_agree_with_commonmark() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..40_000 {
        let count = 1 + rng.below(8);
        let lines: Vec<&str> = (0..count).map(|_| LINES[rng.below(LINES.len())]).collect();
        assert_agree(&lines.join("\n"));
    }
}

#[test]
fn k35_a_raw_html_line_is_text_that_does_not_swallow_the_markdown_after_it() {
    let text = "<div>\n# h\n";
    assert_eq!(
        jade(text),
        [(Shape::Paragraph, 0, 5), (Shape::Heading, 6, 9)]
    );
    assert_eq!(commonmark(text), [(Shape::Other, 0, 9)]);
}

#[test]
fn k10_k34_a_container_tag_line_ends_a_paragraph_commonmark_reads_it_as_html() {
    let text = "foo\n<jade-columns>\nbar\n";
    let own = jade(text);
    assert_eq!(own.len(), 3, "{own:?}");
    assert_ne!(own, commonmark(text));
}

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
//! - pulldown-cmark mishandles a lone CR inside a code block (a fence or
//!   indented-code line): such notes are generated with LF and CRLF only.
//! - pulldown-cmark does not close a fence on a closer followed by a tab,
//!   which CommonMark 0.31.2 allows (classify.rs tests pin Jade's side).
//! - Quotes, lists, tables and reference definitions are not delimited yet
//!   (step 141-2b, which brings its own differential cases), so the generated
//!   lines contain none of them.

#![allow(clippy::unwrap_used)]

use jade_layout::blocks::Kind;
use jade_layout::parse::parse;
use pulldown_cmark::{Event, Options, Parser, Tag};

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
    let start = text[..start].rfind(['\n', '\r']).map_or(0, |i| i + 1);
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
            Event::End(_) => depth -= 1,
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

/// Whether `line` opens a fence, whatever its indentation.
fn fence_line(line: &str) -> bool {
    line.trim_start().starts_with(['`', '~'])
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
    "**",
    "__",
    "```\u{a0}",
    "---\u{a0}",
    "===\u{3000}",
    "#\theading",
    "\t```",
    "\u{a0}",
    "foo\u{a0}",
    "# \u{a0}",
    "***\t",
];

const BREAKS: &[&str] = &["\n", "\n", "\n", "\r\n", "\r"];

#[test]
fn generated_notes_agree_with_commonmark() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..40_000 {
        let count = 1 + rng.below(8);
        let mut text = String::new();
        for i in 0..count {
            if i > 0 {
                text.push_str(BREAKS[rng.below(BREAKS.len())]);
            }
            text.push_str(LINES[rng.below(LINES.len())]);
        }
        // pulldown-cmark mishandles a lone CR inside a code block; the
        // same notes are covered with LF and CRLF only.
        if text
            .split(['\r', '\n'])
            .any(|l| fence_line(l) || l.starts_with("    ") || l.starts_with('\t'))
        {
            text = text
                .replace("\r\n", "\u{1}")
                .replace('\r', "\n")
                .replace('\u{1}', "\r\n");
        }
        assert_agree(&text);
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
fn k10_k34_a_container_tag_line_is_a_block_of_its_own_commonmark_reads_it_as_html() {
    // Under a paragraph line CommonMark reads it as inline HTML of the paragraph.
    let text = "foo\n<jade-columns>\nbar\n";
    assert_eq!(
        jade(text),
        [
            (Shape::Paragraph, 0, 3),
            (Shape::Other, 4, 18),
            (Shape::Paragraph, 19, 22)
        ]
    );
    assert_eq!(commonmark(text), [(Shape::Paragraph, 0, 22)]);
    // At a block start it opens an HTML block that takes the next line.
    let text = "<jade-columns>\nbar\n";
    assert_eq!(
        jade(text),
        [(Shape::Other, 0, 14), (Shape::Paragraph, 15, 18)]
    );
    assert_eq!(commonmark(text), [(Shape::Other, 0, 18)]);
}

//! The full parse: kinds and exact source ranges (#141, step 141-2).

use jade_layout::blocks::{Construct, Kind};
use jade_layout::parse::parse;

/// Kind and source text of every block.
fn blocks(text: &str) -> Vec<(Kind, &str)> {
    let tree = parse(text);
    assert!(tree.is_exact_for(text), "{tree:?}");
    tree.blocks()
        .iter()
        .map(|b| (b.kind, &text[b.range.clone()]))
        .collect()
}

const DEFERRED: fn(Construct) -> Kind = Kind::Deferred;

#[test]
fn an_empty_or_blank_note_has_no_blocks() {
    for text in ["", "\n", "  \n\t\n\n"] {
        assert!(parse(text).blocks().is_empty(), "{text:?}");
    }
}

#[test]
fn a_block_range_runs_from_its_first_line_start_to_its_last_line_end() {
    let text = "  indented\nsecond  \n\n\n# h\n---";
    assert_eq!(
        blocks(text),
        [
            (Kind::Paragraph, "  indented\nsecond  "),
            (Kind::Heading, "# h"),
            (Kind::ThematicBreak, "---"),
        ]
    );
}

#[test]
fn ranges_hold_for_a_note_without_a_final_line_break_and_for_crlf() {
    assert_eq!(blocks("a\nb"), [(Kind::Paragraph, "a\nb")]);
    assert_eq!(
        blocks("a\r\nb\r\n\r\n# h\r\n"),
        [(Kind::Paragraph, "a\r\nb"), (Kind::Heading, "# h")]
    );
}

#[test]
fn b_head_2_dashes_under_a_paragraph_make_a_heading_and_after_a_blank_line_a_break() {
    assert_eq!(blocks("foo\nbar\n---"), [(Kind::Heading, "foo\nbar\n---")]);
    assert_eq!(
        blocks("foo\n===\nbaz"),
        [(Kind::Heading, "foo\n==="), (Kind::Paragraph, "baz")]
    );
    assert_eq!(
        blocks("foo\n\n---"),
        [(Kind::Paragraph, "foo"), (Kind::ThematicBreak, "---")]
    );
}

#[test]
fn b_code_2_an_indented_line_continues_a_paragraph_and_after_a_blank_line_is_code() {
    assert_eq!(blocks("foo\n    bar"), [(Kind::Paragraph, "foo\n    bar")]);
    assert_eq!(
        blocks("foo\n\n    bar\n\n\n    baz\nqux"),
        [
            (Kind::Paragraph, "foo"),
            (DEFERRED(Construct::IndentedCode), "    bar\n\n\n    baz"),
            (Kind::Paragraph, "qux"),
        ]
    );
}

#[test]
fn b_code_3_an_open_fence_takes_everything_to_the_end_of_the_note() {
    assert_eq!(
        blocks("a\n```\n# not a heading\n---\n"),
        [
            (Kind::Paragraph, "a"),
            (DEFERRED(Construct::FencedCode), "```\n# not a heading\n---"),
        ]
    );
    assert_eq!(
        blocks("~~~\nx\n~~~\n# h"),
        [
            (DEFERRED(Construct::FencedCode), "~~~\nx\n~~~"),
            (Kind::Heading, "# h")
        ]
    );
}

#[test]
fn b_math_2_a_closed_formula_block_is_one_block_and_a_one_line_formula_too() {
    assert_eq!(
        blocks("a\n$$\nx\n# y\n$$\nb"),
        [
            (Kind::Paragraph, "a"),
            (DEFERRED(Construct::Formula), "$$\nx\n# y\n$$"),
            (Kind::Paragraph, "b"),
        ]
    );
    assert_eq!(
        blocks("$$ x $$"),
        [(DEFERRED(Construct::Formula), "$$ x $$")]
    );
}

#[test]
fn b_math_3_an_opener_without_a_closer_is_text() {
    // A blank line, a fence, a tag line (K34) or the lookahead ends the search.
    for text in ["$$\nx\n\n$$", "$$\nx\n```\n$$", "$$\nx\n</jade-column>\n$$"] {
        assert_eq!(blocks(text)[0].0, Kind::Paragraph, "{text:?}");
    }
    let far = format!("$$\n{}$$", "x\n".repeat(256));
    assert_eq!(blocks(&far)[0].0, Kind::Paragraph, "closer on line 258");
    let near = format!("$$\n{}$$", "x\n".repeat(255));
    assert_eq!(
        blocks(&near),
        [(DEFERRED(Construct::Formula), near.as_str())]
    );
}

#[test]
fn a_formula_opener_with_a_closer_ends_a_paragraph_and_one_without_does_not() {
    assert_eq!(blocks("a\n$$\nx\n$$").len(), 2);
    assert_eq!(
        blocks("a\n$$\nx\n\nb"),
        [(Kind::Paragraph, "a\n$$\nx"), (Kind::Paragraph, "b")]
    );
}

#[test]
fn b_tag_1_a_container_tag_line_is_a_block_of_its_own_that_ends_a_paragraph() {
    assert_eq!(
        blocks("a\n<jade-columns>\nb\n</jade-columns>"),
        [
            (Kind::Paragraph, "a"),
            (DEFERRED(Construct::ContainerTag), "<jade-columns>"),
            (Kind::Paragraph, "b"),
            (DEFERRED(Construct::ContainerTag), "</jade-columns>"),
        ]
    );
}

#[test]
fn i_html_1_raw_html_is_text() {
    assert_eq!(
        blocks("<div>\n# h"),
        [(Kind::Paragraph, "<div>"), (Kind::Heading, "# h")]
    );
    assert_eq!(
        blocks("<!-- c -->\nb"),
        [(Kind::Paragraph, "<!-- c -->\nb")]
    );
}

#[test]
fn constructs_without_a_block_type_cover_their_lines() {
    assert_eq!(
        blocks("> a\nlazy\n\n- b\n  c\n- d\n\n| a |\n|---|\n| 1 |\n\n[x]: /u\n\ntext"),
        [
            (DEFERRED(Construct::Quote), "> a\nlazy"),
            (DEFERRED(Construct::List), "- b\n  c\n- d"),
            (DEFERRED(Construct::Table), "| a |\n|---|\n| 1 |"),
            (DEFERRED(Construct::ReferenceDefinition), "[x]: /u"),
            (Kind::Paragraph, "text"),
        ]
    );
}

#[test]
fn a_very_deep_quote_or_list_neither_overflows_nor_loops() {
    let quote = format!("{}a\nb", "> ".repeat(100_000));
    assert_eq!(blocks(&quote).len(), 1);
    let list = format!("{}a\nb", "- ".repeat(100_000));
    assert_eq!(blocks(&list).len(), 1);
}

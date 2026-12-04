//! One test group per line kind of `blocks::classify` (SPEC.md §3).

use jade_layout::blocks::classify::*;

#[test]
fn atx_heading_needs_one_to_six_hashes_and_a_space_and_at_most_three_spaces_of_indent() {
    assert!(
        atx_heading("# a") && atx_heading("###### a") && atx_heading("   ## a") && atx_heading("#")
    );
    assert!(!atx_heading("####### a") && !atx_heading("#a") && !atx_heading("    # a"));
}

#[test]
fn b_head_2_a_dashes_line_is_a_setext_underline_and_also_a_thematic_break() {
    // Which one it is depends on the line above; each function answers for
    // the line alone, and the paragraph reader asks the underline first.
    assert!(setext_underline("---") && thematic_break("---"));
    assert!(setext_underline("==") && !thematic_break("=="));
    assert!(setext_underline("--") && !thematic_break("--"));
    assert!(!setext_underline("- -") && !setext_underline("=-") && !setext_underline("    ==="));
}

#[test]
fn thematic_break_takes_three_of_one_character_with_spaces_between() {
    for line in ["***", "- - -", " _ _ _ ", "-----"] {
        assert!(thematic_break(line), "{line:?}");
    }
    for line in ["**", "*-*", "--- a", "    ---", "==="] {
        assert!(!thematic_break(line), "{line:?}");
    }
}

#[test]
fn b_code_1_four_columns_make_a_code_line() {
    assert!(indented_code("    a") && indented_code("\ta") && indented_code("  \t a"));
    assert!(!indented_code("   a") && !indented_code("      "));
    // The other kinds do not see such a line at all.
    assert!(!atx_heading("    # a") && fence_opener("    ```").is_none());
    assert!(formula_line("    $$").is_none() && list_marker("    - a").is_none());
    assert!(quote_content("    > a").is_none() && !thematic_break("    ***"));
}

#[test]
fn fences_open_with_three_and_close_with_as_many_of_the_same_character() {
    let open = fence_opener("```rust").unwrap();
    assert_eq!(open, Fence { byte: b'`', len: 3 });
    assert!(fence_closer("```", open) && fence_closer("  ````  ", open));
    assert!(
        !fence_closer("~~~", open) && !fence_closer("``", open) && !fence_closer("``` a", open)
    );
    assert!(fence_opener("``` a`b").is_none() && fence_opener("~~~ a`b").is_some());
    assert!(fence_opener("``").is_none());
}

#[test]
fn a_fence_inside_a_fence_is_text_until_its_closer() {
    let open = fence_after(None, "```");
    assert_eq!(fence_after(open, "~~~~"), open);
    assert_eq!(fence_after(open, "```"), None);
}

#[test]
fn b_math_1_a_formula_line_starts_with_two_dollars_after_at_most_three_spaces() {
    assert_eq!(formula_line("$$"), Some(Formula::Opener));
    assert_eq!(formula_line("   $$ x"), Some(Formula::Opener));
    assert_eq!(formula_line("    $$"), None);
}

#[test]
fn b_math_2_a_line_that_is_all_dollars_pairs_is_a_one_line_formula() {
    assert_eq!(formula_line("$$ x^2 $$"), Some(Formula::OneLine));
    // Inline display math in text, and an empty pair, are text.
    assert_eq!(formula_line("$$x$$ and more"), None);
    assert_eq!(formula_line("$$$$"), None);
    assert_eq!(formula_line(r"$$ \$$ x"), Some(Formula::Opener));
}

#[test]
fn quote_content_strips_every_marker_and_one_space() {
    assert_eq!(quote_content("> a"), Some("a"));
    assert_eq!(quote_content(">> > a"), Some("a"));
    assert_eq!(quote_content("   >a"), Some("a"));
    assert_eq!(quote_content("a > b"), None);
    assert_eq!(quote_content("    > a"), None);
    // B-NEST-3: a 7th `>` is text.
    assert_eq!(quote_content(">>>>>>> a"), Some("> a"));
}

#[test]
fn list_markers_and_what_may_interrupt_a_paragraph() {
    let bullet = list_marker("- a").unwrap();
    assert!(bullet.interrupts && bullet.column == 2 && bullet.content == 2);
    assert!(list_marker("1. a").unwrap().interrupts);
    assert!(!list_marker("2. a").unwrap().interrupts);
    assert!(!list_marker("-").unwrap().interrupts);
    assert!(list_marker("12345678901. a").is_none() && list_marker("-a").is_none());
    assert!(
        list_marker("- - -").is_none(),
        "a thematic break is no item"
    );
    assert_eq!(list_marker("1) a").unwrap().delimiter, b')');
}

#[test]
fn a_table_needs_a_header_and_a_delimiter_row_with_the_same_number_of_cells() {
    assert_eq!(table_row("| a | b |"), Some(2));
    assert_eq!(table_row("a | b | c"), Some(3));
    assert_eq!(table_row(r"| a \| b |"), Some(1));
    assert_eq!(table_row("a"), None);
    assert_eq!(table_row("|"), None);
    assert_eq!(table_delimiter("|:--|--:|"), Some(2));
    assert_eq!(table_delimiter("--- | ---"), Some(2));
    assert_eq!(table_delimiter("---"), None);
    assert_eq!(table_delimiter("| a |"), None);
}

#[test]
fn a_reference_definition_is_a_label_a_destination_and_an_optional_title() {
    assert!(reference_definition("[a]: /url"));
    assert!(reference_definition("  [a b]: /url \"title\""));
    assert!(!reference_definition("[a]:"), "several lines: step 141-4");
    assert!(!reference_definition("[a]: /url trailing"));
    assert!(!reference_definition("[^note]: text") && !reference_definition("[]: /url"));
}

#[test]
fn b_tag_1_a_tag_line_is_the_whole_line_from_column_0_in_strict_form() {
    for line in [
        "<jade-columns>",
        "</jade-columns>",
        "<jade-column>",
        "<jade-aside side=\"left\" width=\"40%\">",
        "</jade-float>",
        "<jade-columns ratio=\"60/40\" x-y=\"\">",
    ] {
        assert!(container_tag(line), "{line:?}");
    }
    for line in [
        " <jade-columns>",
        "<jade-columns> x",
        "<jade-other>",
        "<jade-aside side='left'>",
        "<jade-aside  side=\"left\">",
        "<jade-aside side=left>",
        "</jade-aside side=\"left\">",
        "<jade-columns",
        "<div>",
    ] {
        assert!(!container_tag(line), "{line:?}");
    }
}

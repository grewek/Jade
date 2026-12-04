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
    assert!(formula_line("    $$").is_none() && !thematic_break("    ***"));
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
fn b_math_1_a_formula_line_starts_with_two_dollars_after_at_most_three_spaces() {
    assert_eq!(formula_line("$$"), Some(Formula::Opener { rest: "" }));
    assert_eq!(
        formula_line("   $$ x"),
        Some(Formula::Opener { rest: " x" })
    );
    assert_eq!(formula_line("    $$"), None);
}

#[test]
fn b_math_2_a_line_that_is_all_dollars_pairs_is_a_one_line_formula() {
    assert_eq!(formula_line("$$ x^2 $$"), Some(Formula::OneLine));
    // Inline display math in text, and an empty pair, are text.
    assert_eq!(formula_line("$$x$$ and more"), None);
    assert_eq!(formula_line("$$$$"), None);
    // B-MATH-5: nothing but blank space between the pair is no formula.
    assert_eq!(formula_line("$$   $$"), None);
    assert_eq!(
        formula_line(r"$$ \$$ x"),
        Some(Formula::Opener { rest: r" \$$ x" })
    );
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

#[test]
fn only_space_and_tab_are_white_space_never_unicode_white_space() {
    let open = fence_opener("```").unwrap();
    assert!(!fence_closer("```\u{a0}", open) && fence_closer("``` \t", open));
    assert!(!setext_underline("---\u{a0}") && !setext_underline("===\u{3000}"));
    assert_eq!(
        formula_line("$$\u{a0}$$"),
        Some(Formula::OneLine),
        "not blank, so a formula"
    );
    assert!(!thematic_break("***\u{a0}") && !atx_heading("#\u{a0}a"));
}

#[test]
fn b_tag_2_an_attribute_name_starts_with_a_letter_else_the_line_is_text() {
    assert!(container_tag("<jade-aside side=\"left\">") && container_tag("<jade-aside a-1=\"\">"));
    assert!(!container_tag("<jade-aside ä=\"1\">") && !container_tag("<jade-aside a.b=\"1\">"));
    assert!(!container_tag("<jade-aside -=\"\">") && !container_tag("<jade-aside 1a=\"\">"));
}

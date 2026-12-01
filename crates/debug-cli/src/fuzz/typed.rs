//! Typed text arrives whole. A character lost in the middle of a typed text
//! still changes the note, so the reply to the input does not show it.

use std::ops::Range;

/// Why `typed` is not to go into the note byte for byte; `None` where it is.
/// Only what a `SPEC.md` rule rewrites is left out.
pub(super) fn left_out(typed: &str, in_table_cell: bool) -> Option<&'static str> {
    if typed.contains('\n') {
        Some("a line break is the Enter key (SPEC P-OPEN-1a, E-7)")
    } else if typed.contains('\t') {
        Some("a tab is a key of its own (SPEC E-5, E-7)")
    } else if in_table_cell && typed.contains('|') {
        Some("a pipe in a table cell is written escaped (SPEC E-7)")
    } else {
        None
    }
}

/// What is wrong after typing `typed` with `replaced` of `before` selected;
/// an empty range is the caret.
pub(super) fn fault(
    (before, replaced): (&str, Range<usize>),
    typed: &str,
    (after, caret_after): (&str, usize),
) -> Option<&'static str> {
    let whole = before
        .get(..replaced.start)
        .zip(before.get(replaced.end..))
        .is_some_and(|(head, tail)| {
            after
                .strip_prefix(head)
                .and_then(|rest| rest.strip_prefix(typed))
                == Some(tail)
        });
    if !whole {
        Some("the text is not the old text with the typed text in place")
    } else if caret_after != replaced.start + typed.len() {
        Some("the caret is not right after the typed text")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_typed_bytes_stand_at_the_caret_and_nothing_else_changed() {
        let before = || ("aé z", 3..3);
        assert_eq!(fault(before(), "word", ("aéword z", 7)), None);
        let broken = [
            ("aéwrd z", 6),   // a character lost in the middle
            ("aé wordz", 7),  // in the wrong place
            ("aéword ", 7),   // other text lost
            ("aéword zz", 7), // more than the typed bytes
            ("aé z", 3),      // nothing arrived
        ];
        for after in broken {
            assert!(fault(before(), "word", after).is_some(), "{after:?}");
        }
        assert_eq!(
            fault(before(), "word", ("aéword z", 3)),
            Some("the caret is not right after the typed text")
        );
        assert!(fault(("é", 1..1), "a", ("é", 1)).is_some(), "inside a char");
    }

    #[test]
    fn the_typed_text_takes_the_place_of_the_selection() {
        let selected = || ("one two", 0..3);
        assert_eq!(fault(selected(), "1", ("1 two", 1)), None);
        for after in [("1one two", 1), ("1two", 1), ("one two1", 1)] {
            assert!(fault(selected(), "1", after).is_some(), "{after:?}");
        }
    }

    #[test]
    fn only_what_a_spec_rule_rewrites_is_left_out() {
        let marks = "([{<>}]) \"' `$ [[ <br> é 漢字 # - * _ ~ \\";
        for in_cell in [false, true] {
            assert_eq!(left_out(marks, in_cell), None);
            assert!(left_out("a\n", in_cell).is_some());
            assert!(left_out("\t", in_cell).is_some());
        }
        assert_eq!(left_out("a|b", false), None);
        assert!(left_out("a|b", true).is_some());
    }
}

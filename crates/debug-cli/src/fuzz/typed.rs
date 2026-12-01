//! Typed text arrives whole. A character lost in the middle of a typed text
//! still changes the note, so the reply to the input does not show it.

use std::ops::Range;

/// A typed text with one of these is not checked: they are keys of their own
/// (`\n`, `\t`), or an editor may close or rewrite them (brackets, quotes,
/// code and formula marks). In a table cell, `SPEC.md` E-7 rewrites the pipe,
/// line breaks and tabs; all of them are listed.
const REWRITTEN: &[char] = &[
    '\n', '\t', '(', ')', '[', ']', '{', '}', '<', '>', '"', '\'', '`', '$', '|',
];

/// Whether `typed` is to go into a plain paragraph byte for byte.
pub(super) fn is_literal(typed: &str) -> bool {
    !typed.is_empty() && !typed.contains(REWRITTEN)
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
    fn texts_that_may_be_rewritten_are_left_out() {
        assert!(is_literal("two words é 漢字 # - * _ ~ \\"));
        for text in ["", "a\n", "\t", "[[", "$", "`", "a|b", "<br>", "(", "\""] {
            assert!(!is_literal(text), "{text:?}");
        }
    }
}

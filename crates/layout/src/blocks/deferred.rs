//! Where the constructs without a block type yet end. A line inside one is
//! never a paragraph or a heading.

use super::classify::{
    FORMULA_LOOKAHEAD, Fence, Formula, container_tag, fence_closer, fence_opener, find_dollars,
    formula_line, indented_code,
};
use crate::lines::{Lines, is_blank};

/// An open fence runs to its closer, or to the end of the note (B-CODE-3).
pub fn fenced_code(lines: &mut Lines<'_>, open: Fence) -> usize {
    let mut k = 1;
    while let Some(line) = lines.line(k) {
        k += 1;
        if fence_closer(line.text, open) {
            break;
        }
    }
    k
}

/// Indented code goes on over blank lines while the next code line is
/// indented (B-CODE-1).
pub fn indented_code_run(lines: &mut Lines<'_>) -> usize {
    let mut k = 1;
    while let Some(line) = lines.line(k) {
        if !is_blank(line.text) && !indented_code(line.text) {
            break;
        }
        k += 1;
    }
    k
}

/// The lines of the `$$` block that opens at line `k`, if a closer follows
/// (B-MATH-2). A blank line, a code fence or a container tag line before it
/// makes the opener text (B-MATH-3, K34).
pub fn formula(lines: &mut Lines<'_>, k: usize) -> Option<usize> {
    let first = lines.line(k)?.text;
    let Some(Formula::Opener { rest }) = formula_line(first) else {
        return None;
    };
    for ahead in 1..=FORMULA_LOOKAHEAD {
        let text = lines.line(k + ahead)?.text;
        if is_blank(text) || fence_opener(text).is_some() || container_tag(text) {
            return None;
        }
        if let Some(close) = find_dollars(text) {
            // Only the first line can still be empty (B-MATH-5).
            let empty = ahead == 1 && is_blank(rest) && is_blank(&text[..close]);
            return (!empty).then_some(ahead + 1);
        }
    }
    None
}

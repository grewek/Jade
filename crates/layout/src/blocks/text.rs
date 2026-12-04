//! Paragraphs and setext headings (SPEC.md §3.2).

use super::classify::setext_underline;
use super::{Kind, deferred, interrupts};
use crate::lines::{Lines, is_blank};

/// A paragraph that starts at line 0, or the setext heading it turns into.
pub fn read(lines: &mut Lines<'_>) -> (Kind, usize) {
    let mut k = 1;
    while let Some(line) = lines.line(k) {
        if is_blank(line.text) {
            break;
        }
        // Before `interrupts`: a `---` here is an underline (B-HEAD-2).
        if setext_underline(line.text) {
            return (Kind::Heading, k + 1);
        }
        if interrupts(lines, k) || deferred::table_starts(lines, k) {
            break;
        }
        k += 1;
    }
    (Kind::Paragraph, k)
}

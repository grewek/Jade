//! Where the constructs without a block type yet end. They are read as far as
//! the three built types need: a line inside one is never a paragraph or a
//! heading.

use super::classify::{
    FORMULA_LOOKAHEAD, Fence, MAX_QUOTE_DEPTH, atx_heading, container_tag, fence_after,
    fence_closer, fence_opener, find_dollars, indented_code, list_marker, quote_content,
    setext_underline, table_delimiter, table_row, thematic_break,
};
use super::interrupts;
use crate::lines::{Lines, indent_of, is_blank, strip_indent};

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
    for ahead in 1..=FORMULA_LOOKAHEAD {
        let text = lines.line(k + ahead)?.text;
        if is_blank(text) || fence_opener(text).is_some() || container_tag(text) {
            return None;
        }
        if find_dollars(text).is_some() {
            return Some(ahead + 1);
        }
    }
    None
}

/// Whether line `k` is a table's header row and the next its delimiter row.
pub fn table_starts(lines: &mut Lines<'_>, k: usize) -> bool {
    // The delimiter row first: most lines are not one.
    let Some(delimiter) = lines.line(k + 1).and_then(|l| table_delimiter(l.text)) else {
        return false;
    };
    lines.line(k).and_then(|l| table_row(l.text)) == Some(delimiter)
}

/// A table goes on until a blank line or the start of another block; as it is
/// no paragraph, any list marker starts one.
pub fn table(lines: &mut Lines<'_>) -> usize {
    let mut k = 2;
    while let Some(line) = lines.line(k) {
        if is_blank(line.text) || list_marker(line.text).is_some() || interrupts(lines, k) {
            break;
        }
        k += 1;
    }
    k
}

/// The paragraph a container's content lines leave open, if any: the only
/// thing a line without the container's marker may continue (lazy
/// continuation).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Paragraph {
    Closed,
    /// A table's rows: they never take a lazy line.
    Table,
    /// Directly in the container: a setext underline would end it.
    Plain,
    /// In a container within it, or continued lazily: lines are only text.
    Nested,
}

/// The text of a line after every quote and list marker, and whether there
/// was one.
fn innermost(mut content: &str) -> (&str, bool) {
    let mut nested = false;
    // Quotes and lists nest to 6 each (B-NEST-2, B-NEST-3).
    for _ in 0..2 * MAX_QUOTE_DEPTH {
        if let Some(rest) = quote_content(content) {
            content = rest;
        } else if let Some(marker) = list_marker(content) {
            content = &content[marker.content..];
        } else {
            break;
        }
        nested = true;
    }
    (content, nested)
}

/// The paragraph open after content line `content`, given the one before it.
/// A lazy line is paragraph text and never an underline.
fn paragraph_after(
    before: Paragraph,
    previous: &str,
    content: &str,
    fence: Option<Fence>,
    lazy: bool,
) -> Paragraph {
    let (text, nested) = innermost(content);
    let underline = before == Paragraph::Plain && !nested && !lazy && setext_underline(text);
    if fence.is_some()
        || fence_opener(text).is_some()
        || is_blank(text)
        || indented_code(text)
        || atx_heading(text)
        || thematic_break(text)
        || underline
    {
        Paragraph::Closed
    } else if before == Paragraph::Table
        || (before != Paragraph::Closed && !lazy && starts_table(previous, text))
    {
        Paragraph::Table
    } else if nested || before == Paragraph::Nested {
        Paragraph::Nested
    } else {
        Paragraph::Plain
    }
}

/// Whether `row` is the delimiter row of a table headed by `header`.
fn starts_table(header: &str, row: &str) -> bool {
    table_delimiter(row).is_some() && table_delimiter(row) == table_row(innermost(header).0)
}

/// Whether line `k`, which has no marker of its container, continues the open
/// paragraph. Unlike for a paragraph, any list marker ends it: the paragraph
/// is not the innermost block the line meets (CommonMark).
fn is_lazy_line(lines: &mut Lines<'_>, k: usize, open: Paragraph) -> bool {
    let Some(line) = lines.line(k) else {
        return false;
    };
    matches!(open, Paragraph::Plain | Paragraph::Nested)
        && !is_blank(line.text)
        && list_marker(line.text).is_none()
        && !interrupts(lines, k)
}

/// A quote goes on over lines with a marker and over lazy continuation lines.
pub fn quote(lines: &mut Lines<'_>) -> usize {
    let (mut k, mut fence, mut open, mut previous) = (0, None, Paragraph::Closed, "");
    while let Some(line) = lines.line(k) {
        let (content, lazy) = match quote_content(line.text) {
            Some(content) => (content, false),
            None if is_lazy_line(lines, k, open) => (line.text.trim_start(), true),
            None => break,
        };
        fence = fence_after(fence, content);
        open = paragraph_after(open, previous, content, fence, lazy);
        previous = content;
        k += 1;
    }
    k
}

/// The lines of the item whose marker is on line `k`, and the line after it.
fn item(lines: &mut Lines<'_>, k: usize) -> usize {
    let Some(first) = lines.line(k) else {
        return k + 1;
    };
    let Some(marker) = list_marker(first.text) else {
        return k + 1;
    };
    let head = &first.text[marker.content..];
    let mut fence = fence_after(None, head);
    let mut open = paragraph_after(Paragraph::Closed, "", head, fence, false);
    let mut previous = head;
    let (mut j, mut after_blank) = (k + 1, false);
    while let Some(line) = lines.line(j) {
        let (content, lazy) = if is_blank(line.text) {
            // An item that starts empty ends at the first blank line.
            if j == k + 1 && head.is_empty() {
                break;
            }
            after_blank = true;
            ("", false)
        } else if indent_of(line.text) >= marker.column {
            after_blank = false;
            (strip_indent(line.text, marker.column), false)
        } else if !after_blank && is_lazy_line(lines, j, open) {
            (line.text.trim_start(), true)
        } else {
            break;
        };
        fence = fence_after(fence, content);
        open = paragraph_after(open, previous, content, fence, lazy);
        previous = content;
        j += 1;
    }
    // Blank lines at the end belong to no item.
    while j > k + 1 && lines.line(j - 1).is_some_and(|l| is_blank(l.text)) {
        j -= 1;
    }
    j
}

/// A list goes on over items with the same marker, blank lines between them
/// included.
pub fn list(lines: &mut Lines<'_>) -> usize {
    let (mut k, mut end, mut delimiter) = (0, 0, None);
    while let Some(line) = lines.line(k) {
        if is_blank(line.text) {
            k += 1;
            continue;
        }
        let Some(marker) = list_marker(line.text) else {
            break;
        };
        if *delimiter.get_or_insert(marker.delimiter) != marker.delimiter {
            break;
        }
        end = item(lines, k);
        k = end;
    }
    end
}

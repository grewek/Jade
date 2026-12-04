//! One function per kind of line (SPEC.md §3). Each takes the raw line,
//! indentation included, so two callers can never judge different parts of
//! the same line. Anything that needs to ask whether a line is of a kind asks
//! here.

use crate::lines::{indent_of, is_blank};

/// How many quote markers a line has (B-NEST-3); a further `>` is text.
pub const MAX_QUOTE_DEPTH: usize = 6;

/// How far a `$$` opener looks for its closer (B-MATH-2).
pub const FORMULA_LOOKAHEAD: usize = 256;

/// The line after at most 3 columns of indentation; `None` from 4 on.
fn unindented(line: &str) -> Option<&str> {
    (indent_of(line) <= 3).then(|| line.trim_start_matches([' ', '\t']))
}

pub fn atx_heading(line: &str) -> bool {
    let Some(rest) = unindented(line) else {
        return false;
    };
    let hashes = rest.bytes().take_while(|&b| b == b'#').count();
    (1..=6).contains(&hashes) && matches!(rest.as_bytes().get(hashes), None | Some(b' ' | b'\t'))
}

/// A `=` or `-` line that turns the paragraph above it into a heading
/// (B-HEAD-2: a `---` under a paragraph is this, not a thematic break).
pub fn setext_underline(line: &str) -> bool {
    let Some(rest) = unindented(line).map(str::trim_end) else {
        return false;
    };
    !rest.is_empty() && (rest.bytes().all(|b| b == b'=') || rest.bytes().all(|b| b == b'-'))
}

pub fn thematic_break(line: &str) -> bool {
    let Some(rest) = unindented(line) else {
        return false;
    };
    let Some(&first) = rest.as_bytes().first() else {
        return false;
    };
    let mut count = 0;
    for byte in rest.bytes() {
        match byte {
            b if b == first && matches!(b, b'-' | b'*' | b'_') => count += 1,
            b' ' | b'\t' => {}
            _ => return false,
        }
    }
    count >= 3
}

/// An indented code line (B-CODE-1): 4 or more columns, and not blank.
pub fn indented_code(line: &str) -> bool {
    indent_of(line) >= 4 && !is_blank(line)
}

/// An open code fence: its character and the length of its run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fence {
    pub byte: u8,
    pub len: usize,
}

pub fn fence_opener(line: &str) -> Option<Fence> {
    let rest = unindented(line)?;
    let byte = *rest
        .as_bytes()
        .first()
        .filter(|b| matches!(b, b'`' | b'~'))?;
    let len = rest.bytes().take_while(|&b| b == byte).count();
    // A backtick fence's info string cannot hold a backtick.
    (len >= 3 && (byte == b'~' || !rest[len..].contains('`'))).then_some(Fence { byte, len })
}

pub fn fence_closer(line: &str, open: Fence) -> bool {
    let Some(rest) = unindented(line).map(str::trim_end) else {
        return false;
    };
    rest.len() >= open.len && rest.bytes().all(|b| b == open.byte)
}

/// The fence state after `line`, given the state before it.
pub fn fence_after(state: Option<Fence>, line: &str) -> Option<Fence> {
    match state {
        Some(open) if fence_closer(line, open) => None,
        Some(open) => Some(open),
        None => fence_opener(line),
    }
}

/// What a line starting with `$$` is (B-MATH-1, B-MATH-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Formula {
    /// The whole line is `$$…$$`.
    OneLine,
    /// An opener; whether a closer follows is for the lines below to say.
    Opener,
}

/// The first unescaped `$$` in `text`, as a byte offset.
pub fn find_dollars(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'$' if bytes.get(i + 1) == Some(&b'$') => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

pub fn formula_line(line: &str) -> Option<Formula> {
    let rest = unindented(line)?.strip_prefix("$$")?;
    match find_dollars(rest) {
        None => Some(Formula::Opener),
        Some(body) if body > 0 && rest[body + 2..].trim().is_empty() => Some(Formula::OneLine),
        // `$$…$$` inside text is inline display math (§5), `$$$$` is text.
        Some(_) => None,
    }
}

/// The text of a line of a quote, with its `>` markers taken off, at most
/// [`MAX_QUOTE_DEPTH`] of them; `None` if the line is no quote line.
pub fn quote_content(line: &str) -> Option<&str> {
    let mut content = line;
    let mut depth = 0;
    while depth < MAX_QUOTE_DEPTH {
        let Some(rest) = unindented(content).and_then(|r| r.strip_prefix('>')) else {
            break;
        };
        content = rest.strip_prefix(' ').unwrap_or(rest);
        depth += 1;
    }
    (depth > 0).then_some(content)
}

/// A list marker and where its item's content starts.
#[derive(Clone, Copy, Debug)]
pub struct Marker {
    /// The bullet, or the ordered delimiter `.` or `)`.
    pub delimiter: u8,
    /// Whether the item may interrupt a paragraph: not empty, and a bullet or
    /// numbered 1.
    pub interrupts: bool,
    /// The column and byte offset where the item's content starts.
    pub column: usize,
    pub content: usize,
}

pub fn list_marker(line: &str) -> Option<Marker> {
    let indent = indent_of(line);
    let bytes = line.as_bytes();
    let start = bytes
        .iter()
        .take_while(|&&b| b == b' ' || b == b'\t')
        .count();
    if indent > 3 || thematic_break(line) {
        return None;
    }
    let first = *bytes.get(start)?;
    let (delimiter, width, numbered_one) = if matches!(first, b'-' | b'+' | b'*') {
        (first, 1, true)
    } else {
        let digits = bytes[start..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        let delimiter = *bytes.get(start + digits)?;
        if !(1..=9).contains(&digits) || !matches!(delimiter, b'.' | b')') {
            return None;
        }
        (delimiter, digits + 1, &line[start..start + digits] == "1")
    };
    let after = start + width;
    if !matches!(bytes.get(after), None | Some(b' ' | b'\t')) {
        return None;
    }
    let spaces = bytes[after..]
        .iter()
        .take_while(|&&b| b == b' ' || b == b'\t')
        .count();
    let empty = after + spaces == bytes.len();
    let used = if empty || spaces > 4 { 1 } else { spaces };
    Some(Marker {
        delimiter,
        interrupts: !empty && numbered_one,
        column: indent + width + used,
        content: (after + used).min(bytes.len()),
    })
}

/// The number of cells of a table row (GFM); `None` if the line is indented
/// like code.
pub fn table_row(line: &str) -> Option<usize> {
    let row = unindented(line)?.trim_end();
    // A row without a pipe, or with a lone one, has no cells.
    if !row.contains('|') || row == "|" {
        return None;
    }
    let row = row.strip_prefix('|').unwrap_or(row);
    let (mut count, mut escaped) = (1, false);
    for (i, byte) in row.bytes().enumerate() {
        if byte == b'|' && !escaped && i + 1 < row.len() {
            count += 1;
        }
        escaped = byte == b'\\' && !escaped;
    }
    Some(count)
}

/// The cell count of a table's delimiter row (`---`, `:--`, `--:`, `:-:`).
pub fn table_delimiter(line: &str) -> Option<usize> {
    let row = unindented(line)?;
    let dashes = row
        .bytes()
        .all(|b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t'));
    (dashes && row.contains('-') && row.contains('|'))
        .then(|| table_row(line))
        .flatten()
}

/// A reference definition on one line, `[label]: destination "title"`.
/// Definitions that go over several lines are #141's fourth step.
pub fn reference_definition(line: &str) -> bool {
    let Some(rest) = unindented(line) else {
        return false;
    };
    let Some(label_end) = rest.strip_prefix('[').and_then(|r| r.find("]:")) else {
        return false;
    };
    let label = &rest[1..=label_end];
    let after = rest[label_end + 3..].trim();
    let title = after.find([' ', '\t']).map_or("", |i| after[i..].trim());
    !label.trim().is_empty()
        && !label.contains('[')
        && !label.starts_with('^')
        && !after.is_empty()
        && (title.is_empty() || title.starts_with(['"', '\'', '(']))
}

/// Whether `line` is a container tag line in strict form (B-TAG-1, B-TAG-2).
/// Whether its container exists is for the container stage to say.
pub fn container_tag(line: &str) -> bool {
    let Some(body) = line.strip_prefix('<').and_then(|l| l.strip_suffix('>')) else {
        return false;
    };
    let (closing, body) = body.strip_prefix('/').map_or((false, body), |b| (true, b));
    let Some(body) = body.strip_prefix("jade-") else {
        return false;
    };
    let name_len = body.bytes().take_while(u8::is_ascii_lowercase).count();
    let attributes = &body[name_len..];
    matches!(&body[..name_len], "columns" | "column" | "aside" | "float")
        && if closing {
            attributes.is_empty()
        } else {
            attributes_ok(attributes)
        }
}

/// Zero or more ` name="value"` (B-TAG-2).
fn attributes_ok(mut rest: &str) -> bool {
    while !rest.is_empty() {
        let Some((name, after)) = rest.strip_prefix(' ').and_then(|r| r.split_once("=\"")) else {
            return false;
        };
        let Some((_, after)) = after.split_once('"') else {
            return false;
        };
        let word = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
        if name.is_empty() || !name.bytes().all(word) {
            return false;
        }
        rest = after;
    }
    true
}

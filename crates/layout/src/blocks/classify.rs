//! One function per kind of line (SPEC.md §3). Each takes the raw line,
//! indentation included, so two callers can never judge different parts of
//! the same line. Anything that needs to ask whether a line is of a kind asks
//! here.

use crate::lines::{indent_of, is_blank, trim_end};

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
    let Some(rest) = unindented(line).map(trim_end) else {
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
    let Some(rest) = unindented(line).map(trim_end) else {
        return false;
    };
    rest.len() >= open.len && rest.bytes().all(|b| b == open.byte)
}

/// What a line starting with `$$` is (B-MATH-1, B-MATH-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Formula<'a> {
    /// The whole line is `$$…$$`.
    OneLine,
    /// An opener, with the rest of its line; whether a closer follows is for
    /// the lines below to say.
    Opener { rest: &'a str },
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

pub fn formula_line(line: &str) -> Option<Formula<'_>> {
    let rest = unindented(line)?.strip_prefix("$$")?;
    match find_dollars(rest) {
        None => Some(Formula::Opener { rest }),
        Some(body) if !is_blank(&rest[..body]) && is_blank(&rest[body + 2..]) => {
            Some(Formula::OneLine)
        }
        // `$$…$$` inside text is inline display math (§5); an empty pair is
        // text (B-MATH-5, the one place that rule is applied to one line).
        Some(_) => None,
    }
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
        // SPEC is silent on names: they start with a letter.
        let word = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) || !name.bytes().all(word) {
            return false;
        }
        rest = after;
    }
    true
}

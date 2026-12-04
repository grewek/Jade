//! The lines of a note, read on demand from where a block starts.

/// One line: where it starts, its text without the line break, and where the
/// next line starts.
#[derive(Clone, Copy, Debug)]
pub struct Line<'a> {
    pub at: usize,
    pub text: &'a str,
    pub next: usize,
}

/// The line starting at `at`, which is inside `text`.
fn line_at(text: &str, at: usize) -> Line<'_> {
    assert!(at < text.len());
    // `\n`, `\r\n` and a lone `\r` each end a line (B-LINE-1).
    let bytes = text.as_bytes();
    let end = (at..bytes.len())
        .find(|&i| matches!(bytes[i], b'\n' | b'\r'))
        .unwrap_or(bytes.len());
    let crlf = bytes.get(end) == Some(&b'\r') && bytes.get(end + 1) == Some(&b'\n');
    Line {
        at,
        text: &text[at..end],
        next: (end + if crlf { 2 } else { 1 }).min(bytes.len()),
    }
}

/// The lines from one start offset on, kept so a block that looks ahead and
/// back reads each line once.
pub struct Lines<'a> {
    text: &'a str,
    from: usize,
    read: Vec<Line<'a>>,
}

impl<'a> Lines<'a> {
    pub fn new(text: &'a str) -> Self {
        Lines {
            text,
            from: 0,
            read: Vec::with_capacity(64),
        }
    }

    /// Makes line 0 the line that starts at `from`.
    pub fn restart(&mut self, from: usize) {
        assert!(from <= self.text.len());
        self.from = from;
        self.read.clear();
    }

    /// Line `k` after the start, or `None` past the end of the note.
    pub fn line(&mut self, k: usize) -> Option<Line<'a>> {
        while self.read.len() <= k {
            let at = self.read.last().map_or(self.from, |l| l.next);
            if at >= self.text.len() {
                return None;
            }
            self.read.push(line_at(self.text, at));
        }
        Some(self.read[k])
    }
}

/// Only space and tab are white space for the Markdown grammar, never
/// Unicode white space such as U+00A0.
pub fn is_blank(line: &str) -> bool {
    trim_end(line).is_empty()
}

/// `line` without trailing spaces and tabs.
pub fn trim_end(line: &str) -> &str {
    line.trim_end_matches([' ', '\t'])
}

/// The width of the leading white space in columns; a tab goes to the next
/// multiple of 4.
pub fn indent_of(line: &str) -> usize {
    let mut width = 0;
    for byte in line.bytes() {
        match byte {
            b' ' => width += 1,
            b'\t' => width += 4 - width % 4,
            _ => break,
        }
    }
    width
}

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
    let (end, next) = match text[at..].find('\n') {
        Some(i) => (at + i, at + i + 1),
        None => (text.len(), text.len()),
    };
    let line = text[at..end].strip_suffix('\r').unwrap_or(&text[at..end]);
    Line {
        at,
        text: line,
        next,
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

pub fn is_blank(line: &str) -> bool {
    line.bytes().all(|b| matches!(b, b' ' | b'\t'))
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

/// `line` without up to `cols` columns of leading white space.
pub fn strip_indent(line: &str, cols: usize) -> &str {
    let (mut width, mut bytes) = (0, 0);
    for byte in line.bytes() {
        if width >= cols || !matches!(byte, b' ' | b'\t') {
            break;
        }
        width += if byte == b'\t' { 4 - width % 4 } else { 1 };
        bytes += 1;
    }
    &line[bytes..]
}

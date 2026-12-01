//! Whether typed text goes into the note as it is, for the debug socket's
//! text-state query.

use super::Editor;
use super::preview::{LineContext, LineRole};

/// Whether `line`, taken alone, can be a line of a paragraph. It errs towards
/// "no": the fuzzer then checks one typed text less.
fn reads_as_paragraph(line: &str) -> bool {
    let trimmed = line.trim_start();
    // Indented: a list item's text or code.
    if trimmed.is_empty() || trimmed.len() != line.len() {
        return false;
    }
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    let ordered = digits > 0 && trimmed[digits..].starts_with(['.', ')']);
    // Headings, quotes, list markers, rules and underlines, table rows, tags,
    // formula and directive lines.
    !ordered && !trimmed.starts_with(['#', '>', '-', '+', '*', '_', '=', '|', '<', '$', ':'])
}

impl Editor {
    /// The caret is in a plain paragraph, with no selection and no IME
    /// composition.
    pub(crate) fn types_literally(&self) -> bool {
        if self.buffer.has_selection() || self.marked_range.is_some() {
            return false;
        }
        let doc = self.document_cache.borrow();
        let line = doc.line_at(self.buffer.cursor());
        let within = |start: usize, end: usize| (start..end).contains(&line);
        let text = &self.buffer.text()[doc.line_start_byte(line)..doc.line_end_byte(line)];
        doc.line_roles()[line] == LineRole::Plain
            && doc.block_contexts()[line] == LineContext::Plain
            && !doc
                .tables()
                .iter()
                .any(|t| within(t.start_line, t.end_line))
            && !doc
                .callouts()
                .iter()
                .any(|c| within(c.start_line, c.end_line))
            && doc.math_block_at(line).is_none()
            && doc.region_index_at(line).is_none()
            && reads_as_paragraph(text)
    }
}

#[cfg(test)]
mod tests {
    use super::reads_as_paragraph;

    #[test]
    fn only_a_line_that_can_be_paragraph_text_counts() {
        for line in ["word", "é and more", "1984 was a year", "a - b | c"] {
            assert!(reads_as_paragraph(line), "{line:?}");
        }
        let others = [
            "",
            "  ",
            "  indented",
            "\tcode",
            "# h",
            "> q",
            "- item",
            "+ item",
            "* item",
            "1. item",
            "2) item",
            "---",
            "===",
            "| a |",
            "<jade-columns>",
            "$$",
            "::: columns",
        ];
        for line in others {
            assert!(!reads_as_paragraph(line), "{line:?}");
        }
    }
}

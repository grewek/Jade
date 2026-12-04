//! The block types (#130 §6.1, §6.2): which block starts at a line and how
//! many lines it takes.
//!
//! Only code in this module may name a block type; shared code reaches a type
//! through the `Block` interface (`CLAUDE.md`, "Block types").
//!
//! Stage 2 builds three types: paragraph, heading and thematic break. Every
//! other construct of `SPEC.md` is delimited here, so these three end where
//! the spec says, but is only a [`Kind::Deferred`] block until its stage.

pub mod classify;
mod deferred;
mod text;

use classify::{
    Formula, atx_heading, container_tag, fence_opener, formula_line, indented_code, list_marker,
    quote_content, reference_definition, thematic_break,
};

use crate::lines::Lines;

/// The type of a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Paragraph,
    /// ATX or setext.
    Heading,
    ThematicBreak,
    /// A construct that has no block type yet (P-4: shown as text until its
    /// stage). Its lines are delimited as `SPEC.md` says.
    Deferred(Construct),
}

/// What a [`Kind::Deferred`] block is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Construct {
    FencedCode,
    IndentedCode,
    /// A `$$` block, including the one-line form (B-MATH-2).
    Formula,
    /// A blockquote, or a callout, which only differs in its first line.
    Quote,
    List,
    Table,
    ReferenceDefinition,
    /// A container tag line in strict form (B-TAG-1). Provisional: whether
    /// its container exists (B-TAG-6, B-TAG-7) is for the container stage.
    ContainerTag,
}

/// The block that starts at line 0 (not blank) and the number of lines it
/// takes, trailing blank lines possibly included.
pub fn read(lines: &mut Lines<'_>) -> (Kind, usize) {
    let Some(first) = lines.line(0) else {
        return (Kind::Paragraph, 1);
    };
    let text = first.text;
    let deferred = |construct, count| (Kind::Deferred(construct), count);
    if indented_code(text) {
        return deferred(Construct::IndentedCode, deferred::indented_code_run(lines));
    }
    if container_tag(text) {
        return deferred(Construct::ContainerTag, 1);
    }
    match formula_line(text) {
        Some(Formula::OneLine) => return deferred(Construct::Formula, 1),
        Some(Formula::Opener) => {
            if let Some(count) = deferred::formula(lines, 0) {
                return deferred(Construct::Formula, count);
            }
        }
        None => {}
    }
    if let Some(fence) = fence_opener(text) {
        return deferred(Construct::FencedCode, deferred::fenced_code(lines, fence));
    }
    if atx_heading(text) {
        return (Kind::Heading, 1);
    }
    if thematic_break(text) {
        return (Kind::ThematicBreak, 1);
    }
    if quote_content(text).is_some() {
        return deferred(Construct::Quote, deferred::quote(lines));
    }
    if list_marker(text).is_some() {
        return deferred(Construct::List, deferred::list(lines));
    }
    if deferred::table_starts(lines, 0) {
        return deferred(Construct::Table, deferred::table(lines));
    }
    if reference_definition(text) {
        return deferred(Construct::ReferenceDefinition, 1);
    }
    text::read(lines)
}

/// Whether line `k` ends a paragraph, a lazy continuation or a table row it
/// would otherwise continue: it starts a block that may interrupt.
fn interrupts(lines: &mut Lines<'_>, k: usize) -> bool {
    let Some(line) = lines.line(k) else {
        return false;
    };
    let text = line.text;
    container_tag(text)
        || quote_content(text).is_some()
        || atx_heading(text)
        || fence_opener(text).is_some()
        || thematic_break(text)
        || list_marker(text).is_some_and(|m| m.interrupts)
        || (formula_line(text) == Some(Formula::Opener) && deferred::formula(lines, k).is_some())
}

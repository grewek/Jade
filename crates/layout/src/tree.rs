//! The block tree of a note: its blocks in source order, each with the exact
//! range it covers.

use std::ops::Range;

use crate::blocks::Kind;
use crate::lines::is_blank;

/// A block and its source range: from the start of its first line to the end
/// of its last non-blank line, without the line break.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub kind: Kind,
    pub range: Range<usize>,
}

/// The blocks of a note, in order, never overlapping, never empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tree {
    blocks: Vec<Block>,
}

impl Tree {
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    pub fn push(&mut self, block: Block) {
        assert!(block.range.start < block.range.end, "an empty block");
        let after = self.blocks.last().map_or(0, |b| b.range.end);
        assert!(block.range.start >= after, "blocks out of order");
        self.blocks.push(block);
    }

    /// Whether every range is on whole lines of `text`: it starts a line and
    /// ends before a line break, and neither of its end lines is blank.
    pub fn is_exact_for(&self, text: &str) -> bool {
        self.blocks.iter().all(|b| {
            let Range { start, end } = b.range;
            let Some(body) = text.get(start..end) else {
                return false;
            };
            (start == 0 || matches!(text.as_bytes()[start - 1], b'\n' | b'\r'))
                && matches!(text.as_bytes().get(end), None | Some(b'\n' | b'\r'))
                && body.split('\n').next().is_some_and(|l| !is_blank(l))
                && body.rsplit('\n').next().is_some_and(|l| !is_blank(l))
        })
    }
}

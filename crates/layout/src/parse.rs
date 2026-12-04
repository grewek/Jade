//! The full parse: a note's text to its block tree.

use crate::blocks;
use crate::lines::{Lines, is_blank};
use crate::tree::{Block, Tree};

pub fn parse(text: &str) -> Tree {
    let mut tree = Tree::default();
    let mut lines = Lines::new(text);
    let mut pos = 0;
    while pos < text.len() {
        lines.restart(pos);
        let Some(first) = lines.line(0) else { break };
        if is_blank(first.text) {
            pos = first.next;
            continue;
        }
        let (kind, count) = blocks::read(&mut lines);
        assert!(count >= 1, "a block takes at least its first line");
        // Trailing blank lines belong to no block.
        let Some(last) = (0..count)
            .rev()
            .filter_map(|k| lines.line(k))
            .find(|l| !is_blank(l.text))
        else {
            unreachable!("a block holds a non-blank line");
        };
        let end = last.at + last.text.len();
        tree.push(Block {
            kind,
            range: first.at..end,
        });
        let Some(final_line) = lines.line(count - 1) else {
            unreachable!("a block's lines exist");
        };
        pos = final_line.next;
    }
    tree
}

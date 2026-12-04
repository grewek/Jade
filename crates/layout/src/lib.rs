//! The GPUI-free layout core of the editor (#130 §6.1): block tree, height
//! map and geometry. It must build without GPUI's system libraries.

pub mod blocks;
pub mod lines;
pub mod parse;
pub mod tree;

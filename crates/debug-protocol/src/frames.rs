//! Editor frame times.

use serde::{Deserialize, Serialize};

/// Frames the app remembers for `Query::FrameTimes`.
pub const FRAME_HISTORY: usize = 240;
/// 60 fps, the per-frame ceiling (`CLAUDE.md` Performance).
pub const FRAME_BUDGET_US: u32 = 16_660;

/// One editor frame: building it (`render_us`, layout and measuring) plus
/// painting it (`paint_us`). `interval_us` is the time since the previous
/// frame started, so a long gap means the window was idle, not slow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FrameSample {
    pub frame: u64,
    pub render_us: u32,
    pub paint_us: u32,
    pub interval_us: u32,
}

impl FrameSample {
    pub fn total_us(&self) -> u32 {
        self.render_us.saturating_add(self.paint_us)
    }
}

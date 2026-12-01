//! Moving a headless app's clock on, which does not move by itself.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use jade_debug_protocol::Answer;

/// The longest one command moves the clock on.
const MAX_STEP_MS: u32 = 60_000;

/// The step asked for and not yet taken. Moving the clock runs what becomes
/// due at once, which needs the app: a command, holding it, cannot do that.
static ASKED_MS: AtomicU32 = AtomicU32::new(0);

/// Only the test platform's clock can be moved; a live one panics.
fn can_move() -> bool {
    // The module is there with the feature only; tests need neither.
    #[cfg(feature = "debug-socket")]
    if super::headless::requested() {
        return true;
    }
    cfg!(test)
}

pub(super) fn request(ms: u32) -> Answer {
    let message = match (can_move(), ms > MAX_STEP_MS) {
        (false, _) => "only a headless app's clock can be moved".to_owned(),
        (true, true) => format!("at most {MAX_STEP_MS} ms at once, got {ms}"),
        (true, false) => {
            ASKED_MS.store(ms, Ordering::Release);
            return Answer::Ok;
        }
    };
    Answer::Error { message }
}

/// The step to take now, by whoever runs the app's loop.
pub(super) fn take_step() -> Option<Duration> {
    let ms = ASKED_MS.swap(0, Ordering::AcqRel);
    (ms > 0).then(|| Duration::from_millis(ms.into()))
}

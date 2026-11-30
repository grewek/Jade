//! How Jade's own handlers say they used an input. GPUI's propagation flag
//! alone cannot: the editor's key and pointer handlers act without stopping
//! the event, and stopping it would change what runs after them.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static CLAIMED: AtomicBool = AtomicBool::new(false);
static UNCHANGED: Mutex<Option<&'static str>> = Mutex::new(None);

/// The calling handler used the input being dispatched.
pub(crate) fn input() {
    CLAIMED.store(true, Ordering::Relaxed);
}

/// Whether anything claimed since the last call.
pub(super) fn take() -> bool {
    CLAIMED.swap(false, Ordering::Relaxed)
}

/// The calling handler leaves the text alone on purpose, because of `reason`.
/// Every such path says so, or the fuzzer reports an edit without effect.
pub(crate) fn unchanged(reason: &'static str) {
    if let Ok(mut said) = UNCHANGED.lock() {
        *said = Some(reason);
    }
}

/// The last reason given since the last call.
pub(super) fn take_reason() -> Option<&'static str> {
    UNCHANGED.lock().ok()?.take()
}

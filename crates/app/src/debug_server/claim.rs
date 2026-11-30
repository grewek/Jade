//! How Jade's own handlers say they used an input. GPUI's propagation flag
//! alone cannot: the editor's key and pointer handlers act without stopping
//! the event, and stopping it would change what runs after them.

use std::sync::atomic::{AtomicBool, Ordering};

static CLAIMED: AtomicBool = AtomicBool::new(false);

/// The calling handler used the input being dispatched.
pub(crate) fn input() {
    CLAIMED.store(true, Ordering::Relaxed);
}

/// Whether anything claimed since the last call.
pub(super) fn take() -> bool {
    CLAIMED.swap(false, Ordering::Relaxed)
}

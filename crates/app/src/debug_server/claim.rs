//! How Jade's own handlers say they used an input. GPUI's propagation flag
//! alone cannot: the editor's key and pointer handlers act without stopping
//! the event, and stopping it would change what runs after them.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static CLAIMED: AtomicBool = AtomicBool::new(false);
static UNCHANGED: Mutex<Option<&'static str>> = Mutex::new(None);
static WRITES: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
/// Kept while nothing asks. Names beyond it are dropped, which a client sees
/// as edits that nothing named.
const MAX_WRITES: usize = 64;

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

/// With `did`, the calling pointer control made one edit. Say it where that is
/// known: the fuzzer allows a pointer step to write only through a control
/// that names itself.
pub(crate) fn wrote(did: bool, control: &'static str) {
    if let Ok(mut writes) = WRITES.lock()
        && did
        && writes.len() < MAX_WRITES
    {
        writes.push(control);
    }
}

/// The controls named since the last call.
pub(super) fn take_writes() -> Vec<&'static str> {
    WRITES
        .lock()
        .map_or_else(|_| Vec::new(), |mut w| std::mem::take(&mut *w))
}

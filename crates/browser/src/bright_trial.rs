//! The `bright` trial of web/src/trials.ts: bright-trial.wgsl's switch.

use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);

/// Call before anything is built: pipelines keep the choice they were built with.
pub fn start_bright_trial() {
    ON.store(true, Ordering::Relaxed);
}

pub(crate) fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

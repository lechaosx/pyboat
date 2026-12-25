//! The `night` trial of web/src/trials.ts: night-trial.wgsl's switch.

use std::{
    borrow::Cow,
    sync::atomic::{AtomicBool, Ordering},
};

/// How far lamps light boats, as night-trial.wgsl has it, and at least as far as
/// they light water.
pub(crate) const NIGHT_TRIAL_REACH_M: f32 = 8.0;

static ON: AtomicBool = AtomicBool::new(false);

/// Call before anything is built: pipelines keep the choice they were built with.
pub fn start_night_trial() {
    ON.store(true, Ordering::Relaxed);
}

pub(crate) fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// `source` as this page builds it.
pub fn night_trial_shader(source: &str) -> Cow<'_, str> {
    if on() {
        source
            .replace(
                "override NIGHT_TRIAL: bool = false;",
                "override NIGHT_TRIAL: bool = true;",
            )
            .into()
    } else {
        source.into()
    }
}

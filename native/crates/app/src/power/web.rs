//! The power service in a browser: a page is told almost nothing about the machine, so each call
//! answers with what Chromium's powerMonitor answers when the platform gives it nothing, and the
//! ones that would need an event say why there is no event.
//!
//! What a browser *can* answer needs JavaScript, and there is no `host` seam for it yet: `navigator
//! .getBattery()` for the battery, `matchMedia('(prefers-reduced-motion)')` for the animations and
//! `matchMedia('(forced-colors: active)')` for high contrast. Each becomes a wasm arm of its own
//! when that seam lands; until then the answers below are the ones that change no behaviour rather
//! than the ones that would look plausible - no idle throttling, no battery saving, no screen lock.
//!
//! `powerSaveBlocker` keeps working as an id: `start` hands out one as Electron's does, and
//! `isPowerSaveBlockerStarted` answers for it, so the extension API is consistent. The OS-level
//! assertion itself is the page's own `WakeLock` API, which this module cannot take.

use futures::channel::mpsc::UnboundedSender;

use super::PowerEvent;

/// powerSaveBlocker's assertion. A page holds wake locks through JavaScript, so this is only the
/// handle the blocker ids are booked against.
pub struct Assertion;

pub fn create_assertion(_blocker_type: &str) -> Option<Assertion> {
    Some(Assertion)
}

pub fn release_assertion(_assertion: Assertion) {}

pub fn screen_locked() -> bool {
    false
}

pub fn system_idle_time() -> u64 {
    0
}

pub fn thermal_state() -> &'static str {
    "nominal"
}

pub fn on_battery_power() -> bool {
    false
}

pub fn animations_disabled() -> bool {
    false
}

pub fn screen_reader() -> bool {
    false
}

pub fn high_contrast() -> bool {
    false
}

pub fn watch(_events: UnboundedSender<PowerEvent>) {}

pub fn watch_accessibility_display(_changed: UnboundedSender<()>) {}

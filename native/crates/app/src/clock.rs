//! The monotonic clock. `crate::clock::Instant` is not implemented on `wasm32-unknown-unknown` - `now()` panics
//! there - so a page reads the clock GPUI's executor reads. That is `scheduler`'s, which is `web-time`'s:
//! `performance.now()` in a page and `crate::clock::Instant` everywhere else, the same type, method for method.
//!
//! One name for it means a stamp a view takes can be compared with `cx.background_executor().now()`, which is
//! what the wasm build's first hundred type errors were about.

/// `web-time`'s clock, which is `std`'s off wasm and `performance.now()`/`Date.now()` on it. `SystemTime` is here for
/// the same reason as `Instant`: `std::time::SystemTime::now()` is the unimplemented one in a page - it traps with
/// "time not implemented on this platform" - so a view that stamps a row reads the clock through this name instead.
/// `UNIX_EPOCH` comes with it, because `duration_since` needs the two to be the same `SystemTime`.
pub use web_time::{Instant, SystemTime, UNIX_EPOCH};

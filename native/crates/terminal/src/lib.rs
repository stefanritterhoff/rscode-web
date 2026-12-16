//! The terminal's engine: `alacritty_terminal` behind the small surface a GPUI grid needs, and the
//! keystroke-to-bytes table beside it.
//!
//! Nothing here knows about GPUI or about the page: bytes go in, cells and a cursor come out
//! (`web/terminal.md`, `web/decisions.md`).

pub mod keys;

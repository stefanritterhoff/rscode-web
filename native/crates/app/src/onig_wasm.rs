//! Oniguruma for the wasm build, as the call sites already name it.
//!
//! The engine itself is `crates/onig-wasm`: Oniguruma's API over the `regex` crate, with the dialect differences spelled
//! out in its own header. It lives in a crate rather than in this module because `crates/textmate` needs the same
//! engine for the same reason, and two copies of a regex shim drift.
//!
//! This module is the name the call sites use - `use crate::onig_wasm as onig;` in the twenty-five files that match
//! text with Oniguruma - so that switching them to the crate is a `Cargo.toml` change and not a sweep. The native build
//! keeps using `onig` itself.

pub use ::onig_wasm::*;

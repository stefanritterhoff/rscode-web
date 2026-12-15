//! TextMate tokenization, ported from vscode-textmate 9.3.2.
//!
//! Two halves, split by the `grammar` feature. The grammar side (`grammar`, `matcher`, `raw`, `rule`, `registry`) runs
//! Oniguruma through `onig_sys`, which builds Oniguruma's C and so needs a C toolchain for the target. The theme side
//! (`theme`, `scope`, `plist`) is plain Rust: a token's style is resolved against the theme's rules with no regex
//! engine.
//!
//! On wasm the grammar half is kept and the engine behind it is swapped: `onig_sys` builds C for the target and a
//! browser has no C toolchain, so `onig-wasm` supplies Oniguruma's API over the `regex` crate and is aliased back to
//! the name `onig` below. That is what keeps `rule.rs` and `grammar.rs` free of `cfg`.

#![forbid(unsafe_code)]

// The alias follows the feature that pulls the crate: `color_theme` links this crate without `grammar`,
// where there is no engine on either target.
#[cfg(all(target_family = "wasm", feature = "grammar"))]
extern crate onig_wasm as onig;

#[cfg(feature = "grammar")]
mod grammar;
#[cfg(feature = "grammar")]
mod matcher;
pub mod plist;
mod scope;
#[cfg(feature = "grammar")]
mod raw;
#[cfg(feature = "grammar")]
mod registry;
#[cfg(feature = "grammar")]
mod rule;
mod theme;

#[cfg(feature = "grammar")]
pub use grammar::{Grammar, State, Token};
#[cfg(feature = "grammar")]
pub use registry::Registry;
pub use scope::{ScopeStack, StandardTokenType};
pub use theme::{BOLD, FONT_STYLE_NOT_SET, ITALIC, STRIKETHROUGH, Style, Theme, UNDERLINE};

//! TextMate tokenization, ported from vscode-textmate 9.3.2.
//!
//! Two halves, split by the `grammar` feature. The grammar side (`grammar`, `matcher`, `raw`, `rule`, `registry`) runs
//! Oniguruma through `onig_sys`, which builds Oniguruma's C and so needs a C toolchain for the target. The theme side
//! (`theme`, `scope`, `plist`) is plain Rust: a token's style is resolved against the theme's rules with no regex
//! engine, so it builds where the grammar does not, such as wasm32-unknown-unknown
//! (`cargo check -p textmate --target wasm32-unknown-unknown --no-default-features`).

#![forbid(unsafe_code)]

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

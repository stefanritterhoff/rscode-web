//! The strings that name a view container or a quick-open provider. A browser build registers no terminal, so
//! nothing ever matches these, but the parts that remain - a part's default container, a storage id, the quick
//! access providers' prefixes - still name them, and a name is data.

/// terminal.ts `TERMINAL_VIEW_ID`: the panel's container.
pub(super) const TERMINAL_VIEW_ID: &str = "terminal";
/// terminalQuickAccess.ts `TERMINAL_PREFIX`: what `>term ` opens.
pub(super) const TERMINAL_PREFIX: &str = "term ";
/// terminalQuickAccess.ts `PLACEHOLDER`.
pub(super) const TERMINAL_PLACEHOLDER: &str = "Type the name of a terminal to open.";

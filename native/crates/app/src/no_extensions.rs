//! The web build has no extension host, so it has no scanned extensions. `keybindings` builds its
//! table from `&[ScannedExtension]` - the built-in contributions plus whatever a user installed - and
//! keeping that signature on both targets is cheaper than a second keybinding table without it. On
//! wasm the slice is always empty, `default_keybindings(&[])` is what runs, and this type exists so
//! the code that reads a contribution still compiles.
//!
//! The same shape `exthost::scan::ScannedExtension` has, minus the filesystem: `location` names the
//! folder a native scan read, and there is no folder here. The capability this stands for is
//! extensions, which the web build does not offer (`web/port-plan.md`), so nothing is silently
//! missing: an empty list is the honest answer.

use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Debug, Default)]
pub struct ScannedExtension {
    pub id: String,
    pub location: PathBuf,
    pub description: Arc<serde_json::Value>,
    pub is_builtin: bool,
}

impl ScannedExtension {
    /// `extensionsScannerService.ts`'s built-in flag: a contribution's order depends on it.
    pub fn is_builtin(&self) -> bool {
        self.is_builtin
    }

    pub fn has_code(&self) -> bool {
        self.description.get("main").is_some()
    }
}

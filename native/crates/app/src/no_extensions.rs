//! The web build has no extension host, so it has nothing installed. `keybindings` builds its table
//! from `&[ScannedExtension]` - the built-in contributions plus whatever a user installed - and
//! keeping that signature on both targets is cheaper than a second keybinding table without it. On
//! wasm the slice a caller passes is always empty, `default_keybindings(&[])` is what runs, and this
//! type exists so the code that reads a contribution still compiles.
//!
//! The same shape `exthost::scan::ScannedExtension` has, minus the filesystem: `location` names the
//! folder a native scan read, and there is no folder here. The capability this stands for is
//! extensions, which the web build does not offer (`web/plan.md`), so nothing is silently missing:
//! an empty list is the honest answer. The built-in extensions are not installed but *built in* -
//! `languages/web.rs` compiles their language and grammar contributions into the module, and they are
//! this type because they are what `Languages::new` registers, which is a scan's answer on a desktop.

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

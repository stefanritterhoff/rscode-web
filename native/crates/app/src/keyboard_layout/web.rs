//! What `keyboard_layout` answers in a browser: nothing, honestly.
//!
//! The native arms read the operating system's keyboard layout - xkbcommon and the X server on Linux,
//! `UCKeyTranslate` on macOS, `VkKeyScanEx` on Windows - because GPUI names the character a key
//! types, and the port needs the key itself. A browser has already done that work: `KeyboardEvent`
//! carries `key` (the character) and `code` (the layout-independent key), and `gpui_web` hands both
//! to the platform, so there is no raw mapping to translate and no layout table to read.
//!
//! `current_key_event` therefore answers `None` - the same answer the X11 arm gives when it cannot
//! read the layout - which makes the callers fall back to the DOM code, exactly what
//! `FallbackKeyboardMapper` does. `current_layout_info` says which layout it is so the debug dump is
//! not a lie; `current_raw_mapping` is empty because there is none.

use serde_json::{Value, json};

use super::KeyEvent;

pub fn current_key_event() -> Option<KeyEvent> {
    None
}

pub fn current_layout_info() -> Value {
    json!({ "name": "web", "id": "web", "layout": "web" })
}

pub fn current_raw_mapping() -> Value {
    json!({})
}

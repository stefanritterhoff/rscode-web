//! A keystroke to the bytes a terminal sends.

/// What the workbench knows about a keystroke, flattened so this crate needs no gpui dependency and can
/// be tested on the host.
pub struct Key<'a> {
    pub key: &'a str,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub platform: bool,
}

/// The modes that change what a key means: `TermMode::APP_CURSOR` sends `ESC O A` where the normal mode
/// sends `ESC [ A`, and bracketed paste wraps a paste in `ESC [ 200 ~` … `ESC [ 201 ~`.
pub struct Mode {
    pub application_cursor: bool,
    pub bracketed_paste: bool,
}

/// The bytes to write for `key`, or none when the keystroke is not the terminal's to send.
pub fn encode(key: &Key<'_>, mode: &Mode) -> Vec<u8> {
    let _ = (key, mode);
    Vec::new()
}

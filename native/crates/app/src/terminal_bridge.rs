//! The page's side of the terminal's byte stream: the two functions the page calls to put bytes on the
//! screen, and the two calls Rust makes to answer it (`web/terminal.md`).
//!
//! The queue is a `thread_local` because a `#[wasm_bindgen]` export cannot borrow the workbench: the page
//! writes, the workbench drains on the next frame - the shape `files::browser` already uses for its pick.

use std::cell::RefCell;

thread_local! {
    /// Bytes the page wrote and the workbench has not drained yet.
    static QUEUE: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    /// How the export wakes the workbench to drain them: set by the terminal view when it is built.
    static NOTIFY: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Everything the page has written since the last call.
pub(crate) fn take() -> Vec<u8> {
    QUEUE.with(|queue| std::mem::take(&mut *queue.borrow_mut()))
}

/// Where the export finds the workbench. The view sets this once; nothing else calls it.
pub(crate) fn set_notify(notify: impl Fn() + 'static) {
    NOTIFY.with(|slot| *slot.borrow_mut() = Some(Box::new(notify)));
}

/// One keystroke, already encoded, handed to the page's line editor.
pub(crate) fn send_key(_bytes: &[u8]) {}

/// A paste, handed to the page's line editor.
pub(crate) fn send_paste(_text: &str) {}

//! The terminal's bridge: the page writes every byte that reaches the grid, and reads the keystrokes back out.
//!
//! `web/terminal.md` freezes the seam, and it is four names in two directions. The page calls the module's two
//! exports - `rscode_term_write` for a command's output and its own prompt and echo, `rscode_term_done` when a
//! command it started has finished - and Rust calls the page's `globalThis.rscode.term.key(bytes)` for a keystroke,
//! already encoded to what a terminal sends by `terminal::keys`, and `.paste(text)` for a paste. Beside those four
//! sits one ask with no second way to make it: `rscode_toggle_terminal`, the page's `Ctrl+\`` reaching Rust, because
//! which key that chord is depends on the keyboard's layout and only the page sees the raw event.
//!
//! There is no pty in a page and nothing echoes input for us, so the line editor that owns the prompt, the echo,
//! the history and the completion stays in `web/app/terminal.js` and stops drawing: it writes bytes here and reads
//! keystrokes out. One keystroke travelling out and coming back as bytes looks like a detour and is what keeps the
//! echo honest - backspace, Ctrl+C's `^C`, an applet that switches to the alternate screen and one that redraws a
//! progress bar with `\r` are all the same path (`web/decisions.md`).
//!
//! The queue is why the page can write from a promise: `rscode_term_write` appends and wakes one handler, and the
//! frame that draws the grid drains the whole buffer with [`take`] - one `Vec` per frame, never one allocation per
//! byte and no work on the page's stack. A browser has one thread, so a `thread_local` is the whole of it.
//!
//! Nothing here is `unsafe` in the sense `docs/memory-safety.md` means: the one `unsafe extern` block is edition
//! 2024's spelling for *every* foreign declaration, and it declares no pointer, no `Send`/`Sync` impl and no
//! `unsafe fn`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

thread_local! {
    /// What the page wrote and no frame has consumed yet, in the order it wrote it.
    static QUEUE: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };

    /// What a write wakes: the window that draws the grid, which draws again on the next frame. `Rc` and not `Box`
    /// because it is cloned out of the cell before it runs - a handler that writes (or registers a handler) is then
    /// no re-entrant borrow of this cell.
    static NOTIFY: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };

    /// The exit code of the last command the page finished, waiting for the single frame that reads it.
    static FINISHED: Cell<Option<u32>> = const { Cell::new(None) };

    /// Whether the page's chord asked for the terminal since the last frame. A flag and not a count: two asks
    /// before the frame that flips the panel are one ask, and the terminal cannot be more or less shown.
    static TOGGLE: Cell<bool> = const { Cell::new(false) };
}

/// The bytes the page wrote since the last frame, and the queue emptied: the view feeds them to the engine, and a
/// frame with nothing to draw gets an empty `Vec` that allocated nothing.
pub fn take() -> Vec<u8> {
    QUEUE.with(|queue| std::mem::take(&mut *queue.borrow_mut()))
}

/// Registers what a write wakes. `notify` runs on the page's thread, once per `rscode_term_write` and once per
/// `rscode_term_done`; one window replaces the previous handler, because a page has one window and one grid, and a
/// replaced handler must not keep a closed window alive.
pub fn set_notify(notify: Rc<dyn Fn()>) {
    NOTIFY.with(|slot| *slot.borrow_mut() = Some(notify));
}

/// Drops the handler a window registered, so a closed window is not woken by a late write.
pub fn clear_notify() {
    NOTIFY.with(|slot| *slot.borrow_mut() = None);
}

/// Runs the registered handler, if there is one: the borrow is taken and dropped before the call, so a handler that
/// itself writes into this module does not meet its own `RefCell`.
fn notify() {
    let handler = NOTIFY.with(|slot| slot.borrow().clone());
    if let Some(handler) = handler {
        handler();
    }
}

/// The page's bytes for the grid: an applet's stdout, the prompt with its colour, the echo of a keystroke, a clear
/// sequence - everything on screen, since nothing in Rust draws a prompt of its own.
///
/// The workbench drains it on its next frame, which is the call `notify` makes; a page that writes a second time
/// before that frame appends to the same buffer rather than waking twice for nothing.
#[wasm_bindgen]
pub fn rscode_term_write(bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    QUEUE.with(|queue| queue.borrow_mut().extend_from_slice(bytes));
    notify();
}

/// The page's word that a command it started has finished, with the code the shell gave it - a page has no signal
/// to send and nothing outlives one command, so this is the only "done" there is.
///
/// It is the running indicator's off switch and nothing else: [`take_finished`] answers the code once, to the frame
/// that reads it.
#[wasm_bindgen]
pub fn rscode_term_done(code: u32) {
    FINISHED.with(|finished| finished.set(Some(code)));
    notify();
}

/// The exit code of the last finished command, consumed by the frame that reads it: `None` until a command finishes
/// and `None` again for every frame after the one that took it.
pub fn take_finished() -> Option<u32> {
    FINISHED.with(|finished| finished.take())
}

/// The page's ask to show or hide the terminal, from the chord it owns because the key depends on the keyboard's
/// layout: `Ctrl+\`` is `Backquote` on a US board and *shifted* `Equal` on a German one, so the page matches every
/// spelling a board produces and asks here. It cannot be a keybinding, because the workbench never sees the event.
#[wasm_bindgen]
pub fn rscode_toggle_terminal() {
    TOGGLE.with(|toggle| toggle.set(true));
    notify();
}

/// Whether the page asked for the terminal since the last frame, consumed by the frame that flips the panel's
/// `Terminal` tab: `false` until it asks and `false` again for every frame after the one that took it.
pub fn take_toggle() -> bool {
    TOGGLE.with(|toggle| toggle.replace(false))
}

/// The page's half of the seam, as `web/app/index.html` publishes it before the workbench asks for a keystroke.
///
/// Both are declared `catch`, so a page shell that predates this seam - or one whose line editor has not been built
/// yet, which is every frame before the terminal was first opened - reads as "the keystroke went nowhere" rather
/// than trapping in the middle of a frame.
#[wasm_bindgen]
unsafe extern "C" {
    /// One keystroke, as the bytes a terminal sends: printable UTF-8, `0x7f` for Backspace, `ESC[A` and its
    /// neighbours for the arrows, `0x03` for Ctrl+C.
    #[wasm_bindgen(js_namespace = ["globalThis", "rscode", "term"], js_name = key, catch)]
    fn page_key(bytes: &[u8]) -> std::result::Result<(), JsValue>;

    /// A paste, as the text the browser handed over: the page decides whether it lands in the line being edited or
    /// is dropped because a command is running.
    #[wasm_bindgen(js_namespace = ["globalThis", "rscode", "term"], js_name = paste, catch)]
    fn page_paste(text: &str) -> std::result::Result<(), JsValue>;
}

/// One keystroke out: what `terminal::keys::encode` answered for it, handed to the page. A keystroke the table does
/// not own encodes to no bytes, and one that encodes to nothing is not a crossing.
pub fn send_key(bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    let _ = page_key(bytes);
}

/// A paste out: the page inserts it at the caret, or drops it while a command is running.
pub fn send_paste(text: &str) {
    let _ = page_paste(text);
}

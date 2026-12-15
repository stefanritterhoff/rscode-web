//! The page's side of drag and drop, and the one way a browser event gets back into the render
//! loop.
//!
//! Two things here are the browser's rather than GPUI's:
//!
//! - A drop from the operating system. `gpui_web` cannot deliver `ExternalPaths` (its own
//!   `events.rs` says why: a browser never exposes a dropped file's path), so `index.html` reads
//!   the drop's `DataTransferItem.getAsFileSystemHandle()` instead - the same
//!   `FileSystemDirectoryHandle`/`FileSystemFileHandle` the folder picker hands the `fs` seam -
//!   and calls [`open_dropped`] once the new listing is in place. The overlay VS Code draws
//!   under a drag (`editorGroup.dropBackground`) is driven by [`drag_over`], also from the page.
//! - A wake-up for those calls. A browser event is not a GPUI event, so a page callback has no
//!   `&mut App` to notify with. The workbench leaves an [`AsyncApp`] and its own weak handle in
//!   [`BRIDGE`] when it is created (`Workbench::new`), and the two exported functions below use
//!   them to run one update on the app. `AsyncApp::update` is synchronous, so this stays a call
//!   from JavaScript into Rust rather than a future the page would have to await.
//!
//! The GPUI gesture that does not need any of this is the tab strip's own drag: `on_drag` and
//! `on_drop` in `gpui::elements::div` are pointer handling in core with no platform hook, so a
//! tab moves by GPUI's own events (`workbench.rs`'s `move_tab`) and the browser never hears
//! about it.

use std::cell::RefCell;

use gpui::{AsyncApp, Context, WeakEntity};
use wasm_bindgen::prelude::*;

use crate::workbench::Workbench;

thread_local! {
    /// The app and the workbench, kept so a page event can reach them. `None` until
    /// `Workbench::new` has run, and again once the workbench is gone.
    static BRIDGE: RefCell<Option<(AsyncApp, WeakEntity<Workbench>)>> = const { RefCell::new(None) };
}

/// Remembers the app and the view, so `rscodeOpenDropped` and `rscodeDragOver` have somewhere to
/// go. Called once, from `Workbench::new`.
pub(crate) fn remember(cx: &Context<Workbench>) {
    let bridge = (cx.to_async(), cx.weak_entity());
    BRIDGE.with(|slot| *slot.borrow_mut() = Some(bridge));
}

/// Runs `f` on the workbench, from outside the app: the one path from a browser event into the
/// render loop. Does nothing when the workbench is not up (the page before `init()`, or after
/// the window is gone), because a drop the app never sees must not panic the page.
fn update(f: impl FnOnce(&mut Workbench, &mut Context<Workbench>)) {
    BRIDGE.with(|slot| {
        let borrowed = slot.borrow();
        let Some((app, workbench)) = borrowed.as_ref() else {
            return;
        };
        app.update(|cx| {
            // A window that closed mid-drop leaves nothing to update.
            let _ = workbench.update(cx, |workbench, cx| f(workbench, cx));
        });
    });
}

/// The page opened something a drop brought: a directory, or a handful of files. `index.html`
/// has already replaced `globalThis.__rscodeFs` with the new listing, so this re-reads it
/// through the `fs` seam and rebuilds the workbench around it - the same state `init()` gives
/// a folder opened from the start screen.
#[wasm_bindgen(js_name = rscodeOpenDropped)]
pub fn open_dropped() {
    update(|workbench, cx| workbench.reload_folder(cx));
}

/// A drag carrying files entered (`true`) or left (`false`) the page: the editor column draws
/// VS Code's drop overlay while it is over.
#[wasm_bindgen(js_name = rscodeDragOver)]
pub fn drag_over(over: bool) {
    update(|workbench, cx| workbench.set_drop_active(over, cx));
}

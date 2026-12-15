//! A page shows no webview: the workbench's own canvas is the DOM, and a second page inside it would be an iframe
//! over a canvas the browser does not composite that way. `supported` answers false, which is the path the
//! workbench already takes where no webview can be placed - `webview_panels`, `extension_editor`, `notebook_editor`,
//! `editor_insets` and the walkthrough all check it before they make one - so the views exist and show nothing.
//!
//! If a page ever gets them, they are iframes over the canvas, and this is the module that places them.

use std::rc::Rc;

use gpui::{App, Bounds, Pixels, Window};

use super::{Resources, Webview};

/// Whether this build can show a webview.
pub fn supported() -> bool {
    false
}

/// Where a webview would be shown. Nothing is shown, so it carries nothing.
pub struct View;

/// The platform view behind a `Webview`: a page has no second frame to load the host page into, so it holds the
/// resources the parent would have served and never evaluates a script.
pub struct Native;

impl Native {
    pub(super) fn new(_window: &Window, _resources: Rc<Resources>, _url: String) -> Self {
        Native
    }

    pub(super) fn view(&self) -> View {
        View
    }

    pub(super) fn evaluate(&self, _script: &str) {}

    pub(super) fn hide(&self) {}

    pub(super) fn edit_command(&self, _command: &str) {}

    pub(super) fn take_keyboard(&self) {}

    pub(super) fn release_keyboard(&self) {}

    pub(super) fn has_keyboard(&self) -> bool {
        false
    }

    pub(super) fn open_inspector(&self) {}

    pub(super) fn native_element(&self) -> Option<gpui::NativeView> {
        None
    }

    pub(super) fn focus_handle(&self, _cx: &App) -> Option<gpui::FocusHandle> {
        None
    }
}

/// The shared owner of a `ClipView`; the desktops hold a framework object here.
pub use std::rc::Rc as Retained;

/// A webview clipped to a rectangle of GPUI's window: with no view to place, it clips nothing.
pub struct ClipView;

impl ClipView {
    pub fn new(_window: &Window, _webview: &Webview) -> Retained<Self> {
        Rc::new(ClipView)
    }

    pub fn hide(&self) {}

    pub fn remove(&self) {}

    #[allow(clippy::too_many_arguments, reason = "the desktops place into a frame, hit rects and a hole")]
    pub fn place(&self, _webview: &View, _window: &mut Window, _bounds: Bounds<Pixels>, _webview_frame: Bounds<Pixels>, _hit_rects: Vec<Bounds<Pixels>>, _hole: Option<Bounds<Pixels>>, _cx: &mut App) {}
}

/// Places a webview made by `Webview::new_element`; a page's views are elements already, so there is nothing to place.
pub fn place(_view: &View, _window: &mut Window, _bounds: Bounds<Pixels>, _cx: &mut App) {}

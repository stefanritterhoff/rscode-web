use std::borrow::Cow;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{App, Application, Bounds, WindowBounds, WindowOptions, px, size};
use gpui_web::{WebBackendPreference, WebPlatform};

mod a11y;
mod contextkey;
mod breadcrumbs;
mod diff_view;
// The page's drop seam: a browser drop cannot become a GPUI event, so the page calls in
// (`drop.rs`).
mod drop;
mod editor;
mod file_icons;
mod find;
mod fs;
mod icons;
mod json;
mod keybindings;
mod keys;
mod menu;
mod menubar;
mod menus;
mod metrics;
mod minimap;
mod palette;
mod search_view;
mod selection;
mod settings;
mod syntax;
mod tabstrip;
mod theme;
mod workbench;

use workbench::Workbench;

// The storage seam. The page opens the folder and reads its files before `init()`, so
// these four are the only places that reach it: `load_text`/`load_index` read the listing
// the page prepared, `save_text` writes one buffer back through its file handle. There is
// no index to keep any more - the folder listing is the index - so `save_index` stays as
// the call site it always had and does nothing.
pub(crate) fn save_text(name: &str, text: &str) {
    fs::write(name, text);
}

pub(crate) fn load_text(name: &str) -> Option<String> {
    fs::read(name)
}

pub(crate) fn save_index(_names: &[String]) {}

pub(crate) fn load_index() -> Option<Vec<String>> {
    fs::names()
}

fn main() {
    console_error_panic_hook::set_once();
    gpui_web::init_logging();
    let platform = Rc::new(WebPlatform::new_with_backend(
        false,
        WebBackendPreference::Auto,
    ));
    let handle = Application::with_platform(platform).run_embedded(|cx: &mut App| {
        cx.text_system()
            .add_fonts(vec![
                Cow::Borrowed(include_bytes!(
                    "../../../../native/vendor/gpui-fast/assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf"
                )),
                Cow::Borrowed(include_bytes!(
                    "../../../../native/vendor/gpui-fast/assets/fonts/lilex/Lilex-Regular.ttf"
                )),
                // VS Code's own icon font, copied out of VSCODE_SRC by build.rs: the pane
                // icons and the strip's overflow button draw with it.
                Cow::Borrowed(include_bytes!(concat!(env!("OUT_DIR"), "/codicon.ttf"))),
                // The Seti file-icon font, converted from the theme's woff and committed
                // beside build.rs: the explorer's rows, the tabs and the breadcrumbs draw with it.
                Cow::Borrowed(include_bytes!(concat!(env!("OUT_DIR"), "/seti.ttf"))),
            ])
            .expect("add fonts");
        let bounds = Bounds::centered(None, size(px(1100.), px(720.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| cx.new(Workbench::new),
        )
        .expect("open_window");
        cx.activate(true);
    });
    std::mem::forget(handle);
}

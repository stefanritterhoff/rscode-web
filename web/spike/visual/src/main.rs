use std::borrow::Cow;
use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt, App, Application, Bounds, BoxShadow, Context, IntoElement, Render,
    Window, WindowBounds, WindowOptions, div, hsla, px, rgb, size,
};
use gpui_web::{WebBackendPreference, WebPlatform};

const SQUARE: (f32, f32) = (120., 120.);
const SQUARE_SIZE: f32 = 200.;
const FADE: (f32, f32) = (520., 120.);
const FADE_SIZE: f32 = 200.;
const FADE_MS: u64 = 4000;

struct Probe;

impl Render for Probe {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0xffffff))
            .child(
                div()
                    .absolute()
                    .left(px(SQUARE.0))
                    .top(px(SQUARE.1))
                    .w(px(SQUARE_SIZE))
                    .h(px(SQUARE_SIZE))
                    .bg(rgb(0x3366cc))
                    .shadow(vec![
                        BoxShadow::new(px(0.), px(24.), hsla(0., 0., 0., 0.55))
                            .blur_radius(px(40.)),
                    ]),
            )
            .child(
                div()
                    .id("fade")
                    .absolute()
                    .left(px(FADE.0))
                    .top(px(FADE.1))
                    .w(px(FADE_SIZE))
                    .h(px(FADE_SIZE))
                    .bg(rgb(0x000000))
                    .with_animation(
                        "fade",
                        Animation::new(Duration::from_millis(FADE_MS)).repeat(),
                        |element, delta| element.opacity(delta),
                    ),
            )
    }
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
            ])
            .expect("add fonts");
        let bounds = Bounds::centered(None, size(px(1000.), px(760.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| cx.new(|_| Probe),
        )
        .expect("open_window");
        cx.activate(true);
    });
    std::mem::forget(handle);
}

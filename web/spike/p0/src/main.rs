use std::borrow::Cow;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, Application, Bounds, Context, FocusHandle, KeyDownEvent, Render, Window, WindowBounds,
    WindowOptions, div, px, rgb, size,
};
use gpui_web::{WebBackendPreference, WebPlatform};

struct Editor {
    text: String,
    cursor: usize,
    focus: FocusHandle,
}

impl Editor {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            text: String::from("fn main() {\n    // type here\n}\n"),
            cursor: 0,
            focus: cx.focus_handle(),
        }
    }

    fn insert(&mut self, s: &str, cx: &mut Context<Self>) {
        self.text.insert_str(self.cursor, s);
        self.cursor += s.len();
        cx.notify();
    }

    fn backspace(&mut self, cx: &mut Context<Self>) {
        if self.cursor == 0 {
            return;
        }
        let prev = self.text[..self.cursor]
            .char_indices()
            .last()
            .map(|(i, _)| i)
            .unwrap_or(0);
        self.text.replace_range(prev..self.cursor, "");
        self.cursor = prev;
        cx.notify();
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        if forward {
            if let Some((i, c)) = self.text[self.cursor..].char_indices().next() {
                self.cursor += i + c.len_utf8();
            }
        } else if self.cursor > 0 {
            self.cursor = self.text[..self.cursor]
                .char_indices()
                .last()
                .map(|(i, _)| i)
                .unwrap_or(0);
        }
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let key = keystroke.key.as_str();
        match key {
            "backspace" => self.backspace(cx),
            "left" => self.step(false, cx),
            "right" => self.step(true, cx),
            "enter" => self.insert("\n", cx),
            "tab" => self.insert("    ", cx),
            "space" => self.insert(" ", cx),
            _ => {
                if let Some(ch) = &keystroke.key_char {
                    if !keystroke.modifiers.control && !keystroke.modifiers.platform {
                        self.insert(ch, cx);
                    }
                }
            }
        }
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
        let before = &self.text[..self.cursor];
        let line = before.matches('\n').count();
        let column = before.rsplit('\n').next().map(|s| s.chars().count()).unwrap_or(0);
        let (text, cursor) = (self.text.clone(), self.cursor);

        div()
            .id("editor")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x1e1e1e))
            .text_color(rgb(0xd4d4d4))
            .font_family("Lilex")
            .text_sm()
            .child(
                div()
                    .flex_1()
                    .p_4()
                    .flex()
                    .flex_col()
                    .children(text.split('\n').enumerate().map(|(i, line_text)| {
                        let rendered = if i + 1 == line + 1 {
                            let at = column.min(line_text.chars().count());
                            let (head, tail): (String, String) =
                                line_text.chars().enumerate().fold(
                                    (String::new(), String::new()),
                                    |(mut head, mut tail), (index, ch)| {
                                        if index < at {
                                            head.push(ch);
                                        } else {
                                            tail.push(ch);
                                        }
                                        (head, tail)
                                    },
                                );
                            let caret = tail.chars().next().map(|c| c.to_string()).unwrap_or(" ".into());
                            let rest: String = tail.chars().skip(1).collect();
                            div()
                                .flex()
                                .child(head)
                                .child(div().bg(rgb(0x264f78)).child(caret))
                                .child(rest)
                        } else {
                            div().child(line_text.to_string())
                        };
                        div().h(px(20.)).child(rendered)
                    })),
            )
            .child(
                div()
                    .h(px(24.))
                    .px_3()
                    .flex()
                    .items_center()
                    .bg(rgb(0x007acc))
                    .text_color(rgb(0xffffff))
                    .child(format!("Ln {}, Col {}  |  {} chars", line + 1, column + 1, cursor)),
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
                Cow::Borrowed(include_bytes!("../../../../native/vendor/gpui-fast/assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf")),
                Cow::Borrowed(include_bytes!("../../../../native/vendor/gpui-fast/assets/fonts/lilex/Lilex-Regular.ttf")),
            ])
            .expect("add fonts");
        let bounds = Bounds::centered(None, size(px(900.), px(600.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| cx.new(Editor::new),
        )
        .expect("open_window");
        cx.activate(true);
    });
    std::mem::forget(handle);
}

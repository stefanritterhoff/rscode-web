//! The workbench shell: the buffers the tabs open, the activity bar, the explorer, the tabs,
//! the status bar, and the `Render` that stacks them.

use gpui::prelude::*;
use gpui::{AnyElement, Context, FocusHandle, MouseButton, Render, Window, div, px, rgb};

use crate::editor::Buffer;
use crate::fs;
use crate::icons;
use crate::load_index;
use crate::load_text;
use crate::menu::{Menu, Target};
use crate::palette::Palette;
use crate::save_index;
use crate::selection::Selection;
use crate::theme::*;

pub(crate) struct Workbench {
    pub(crate) files: Vec<Buffer>,
    pub(crate) active: usize,
    pub(crate) focus: FocusHandle,
    pub(crate) scroll_top: usize,
    pub(crate) saved: bool,
    pub(crate) palette: Option<Palette>,
    /// The one context menu that can be open, and the surface it was opened on.
    pub(crate) menu: Option<Menu>,
    /// Where the last shift-click or shift-arrow left the anchor, if one is
    /// still being extended.
    pub(crate) selection: Option<Selection>,
    /// Set between a press on the editor and the button coming back up, so a
    /// pointer move in between extends the selection like a drag.
    pub(crate) dragging: bool,
}

impl Workbench {
    pub(crate) fn defaults() -> Vec<Buffer> {
        vec![
            Buffer::new(
                "main.rs",
                "fn main() {\n    // one canvas, one text system\n    let greeting = \"rscode on gpui_web\";\n    let answer = 42;\n    println!(\"{greeting} {answer}\");\n}\n",
            ),
            Buffer::new(
                "buffer.rs",
                "pub struct Buffer {\n    text: String,\n    cursor: usize,\n}\n\nimpl Buffer {\n    pub fn len(&self) -> usize {\n        self.text.len()\n    }\n}\n",
            ),
            Buffer::new(
                "README.md",
                "# rscode-web\n\nThe web target of RSCode, ported from `native/` to the browser.\n\n<!-- three buffers, one canvas, one set of colours -->\n\n- [x] P0: a view on a canvas\n- [x] tabs, explorer and a gutter\n- [x] edits survive a reload\n- [x] command palette\n- [ ] open a real folder\n",
            ),
            Buffer::new(
                "Cargo.toml",
                "[package]\nname = \"rscode-web-p0\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n# one canvas through WebGL2\n[dependencies]\nwasm-bindgen = \"0.2\"\n\n[profile.release]\nopt-level = \"s\"\nlto = true\ncodegen-units = 1\n",
            ),
        ]
    }

    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let files = match load_index() {
            Some(names) => names
                .iter()
                .map(|name| Buffer::new(name, &load_text(name).unwrap_or_default()))
                .collect::<Vec<_>>(),
            None => {
                let defaults = Self::defaults();
                for file in &defaults {
                    file.persist();
                }
                save_index(&defaults.iter().map(|file| file.name.clone()).collect::<Vec<_>>());
                defaults
            }
        };
        Self {
            files,
            active: 0,
            focus: cx.focus_handle(),
            scroll_top: 0,
            saved: true,
            palette: None,
            menu: None,
            selection: None,
            dragging: false,
        }
    }

    pub(crate) fn buffer(&self) -> &Buffer {
        &self.files[self.active]
    }

    pub(crate) fn buffer_mut(&mut self) -> &mut Buffer {
        &mut self.files[self.active]
    }

    pub(crate) fn persist(&self) {
        for file in &self.files {
            file.persist();
        }
        save_index(&self.files.iter().map(|file| file.name.clone()).collect::<Vec<_>>());
    }

    pub(crate) fn open(&mut self, index: usize, cx: &mut Context<Self>) {
        self.active = index.min(self.files.len().saturating_sub(1));
        self.saved = true;
        self.scroll_top = 0;
        self.selection = None;
        cx.notify();
    }

    pub(crate) fn tab(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let active = index == self.active;
        let name = self.files[index].name.clone();
        div()
            .id(("tab", index))
            .h_full()
            .px_3()
            .flex()
            .items_center()
            .bg(rgb(if active { BG_TAB_ACTIVE } else { BG_TAB_IDLE }))
            .text_color(rgb(if active { FG } else { FG_DIM }))
            .text_xs()
            .cursor_pointer()
            .border_t_1()
            .when(active, |element| element.border_color(rgb(ACCENT)))
            .when(!active, |element| element.border_color(rgb(BG_TAB_IDLE)))
            .child(name)
            .on_click(cx.listener(move |workbench, _event, _window, cx| {
                workbench.open(index, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |workbench, event: &gpui::MouseDownEvent, window, cx| {
                    // A right click opens this tab's menu without activating it, so the rows
                    // act on the tab they were opened on, the way VS Code's do.
                    window.focus(&workbench.focus, cx);
                    workbench.open_menu(Target::Tab(index), event.position, window, cx);
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
    }

    pub(crate) fn file_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let active = index == self.active;
        let name = self.files[index].name.clone();
        div()
            .id(("file", index))
            .h(px(22.))
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .text_xs()
            .text_color(rgb(if active { FG } else { FG_DIM }))
            .when(active, |element| element.bg(rgb(BG_ACTIVE_ROW)))
            .cursor_pointer()
            .hover(|element| element.bg(rgb(0x2a2d2e)))
            .child(icons::codicon(icons::FILE, 14., if active { FG } else { FG_DIM }))
            .child(name)
            .on_click(cx.listener(move |workbench, _event, window, cx| {
                window.focus(&workbench.focus, cx);
                workbench.open(index, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |workbench, event: &gpui::MouseDownEvent, window, cx| {
                    window.focus(&workbench.focus, cx);
                    workbench.open_menu(Target::File(index), event.position, window, cx);
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
    }

    /// Closes one buffer: its tab and its explorer row go away and the window falls back to
    /// the nearest one left. The file itself stays on disk, and the spike's tabs are the
    /// folder's files, so a reload lists it again; closing does not save, so unsaved edits in
    /// the buffer go with it.
    ///
    /// The last buffer is never closed: `render` reads `files[active]` unconditionally, and
    /// this spike has no empty-editor state to fall back to. The menu greys the close rows out
    /// when that guard would swallow the command.
    pub(crate) fn close(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.files.len() || self.files.len() <= 1 {
            return;
        }
        self.files.remove(index);
        if index < self.active {
            self.active -= 1;
        } else if self.active >= self.files.len() {
            self.active = self.files.len() - 1;
        }
        self.selection = None;
        self.scroll_top = 0;
        self.saved = true;
        cx.notify();
    }

    /// Every buffer but `index`, closed from the end so the indices below stay valid.
    pub(crate) fn close_others(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.files.len() {
            return;
        }
        for other in (0..self.files.len()).rev() {
            if other != index {
                self.close(other, cx);
            }
        }
    }

    /// Every buffer but the first, which the window keeps for the reason `close` gives.
    pub(crate) fn close_all(&mut self, cx: &mut Context<Self>) {
        for index in (1..self.files.len()).rev() {
            self.close(index, cx);
        }
    }

    /// One cell of the activity bar: a codicon in the icon font, the way VS Code draws its
    /// own bar - the text fonts here have no glyph for these codepoints, so a character drew
    /// a .notdef box instead.
    pub(crate) fn icon(&self, glyph: char, active: bool) -> AnyElement {
        div()
            .w(px(48.))
            .h(px(44.))
            .flex()
            .items_center()
            .justify_center()
            .when(active, |element| element.border_l_2())
            .when(active, |element| element.border_color(rgb(FG)))
            .child(icons::codicon(glyph, 24., if active { FG } else { FG_DIM }))
            .into_any_element()
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }

        let (line, column) = self.buffer().line_column();
        let name = self.buffer().name.clone();
        let language = self.buffer().language();
        let characters = self.buffer().text.chars().count();
        let saved = self.saved;

        let mut files: Vec<AnyElement> = Vec::new();
        for index in 0..self.files.len() {
            files.push(self.file_row(index, cx));
        }
        let mut tabs: Vec<AnyElement> = Vec::new();
        for index in 0..self.files.len() {
            tabs.push(self.tab(index, cx));
        }
        let editor = self.editor(window, cx);
        let palette = self.palette_overlay();
        let menu = self.menu_overlay(cx);

        div()
            .id("workbench")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|workbench, _event, _window, _cx| workbench.dragging = false),
            )
            // A right click on the chrome - the tab strip's background, the activity bar, the
            // status bar - opens nothing; it only dismisses a menu. The three surfaces that
            // have one bind this themselves and stop the press before it reaches here.
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|workbench, _event: &gpui::MouseDownEvent, _window, cx| {
                    workbench.menu = None;
                    cx.notify();
                }),
            )
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BG))
            .text_color(rgb(FG))
            .font_family("Lilex")
            .child(
                div()
                    .h(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgb(0x3c3c3c))
                    .text_xs()
                    .text_color(rgb(FG_DIM))
                    .child("rscode-web — P0 spike"),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .child(
                        div()
                            .w(px(48.))
                            .h_full()
                            .flex()
                            .flex_col()
                            .bg(rgb(BG_BAR))
                            .child(self.icon(icons::FILES, true))
                            .child(self.icon(icons::SEARCH, false))
                            .child(self.icon(icons::SOURCE_CONTROL, false))
                            .child(self.icon(icons::DEBUG, false)),
                    )
                    .child(
                        div()
                            .w(px(190.))
                            .h_full()
                            .flex()
                            .flex_col()
                            .bg(rgb(BG_SIDE))
                            .child(
                                div()
                                    .h(px(26.))
                                    .px_3()
                                    .flex()
                                    .items_center()
                                    .text_xs()
                                    .text_color(rgb(FG_DIM))
                                    .child("EXPLORER"),
                            )
                            .child(
                                div()
                                    .h(px(22.))
                                    .px_3()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_xs()
                                    .text_color(rgb(FG))
                                    .child(icons::codicon(icons::FOLDER, 14., FG))
                                    .child(fs::folder().to_uppercase()),
                            )
                            .children(files),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(div().h(px(30.)).flex().bg(rgb(BG_SIDE)).children(tabs))
                            .child(editor),
                    ),
            )
            .child(
                div()
                    .h(px(22.))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_4()
                    .bg(rgb(ACCENT))
                    .text_color(rgb(0xffffff))
                    .text_xs()
                    .child(format!("{} {}", if saved { "✓" } else { "●" }, name))
                    .child(format!("Ln {}, Col {}", line + 1, column + 1))
                    .child(format!("{} chars", characters))
                    .child(language)
                    .child(fs::describe()),
            )
            .children(palette)
            // The context menu is the last child, so it draws over the palette's scrim and
            // over the chrome; only one of the two is ever open.
            .children(menu)
    }
}

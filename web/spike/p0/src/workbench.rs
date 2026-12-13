//! The workbench shell: the buffers the tabs open, the activity bar, the explorer, the tabs,
//! the status bar, and the `Render` that stacks them.

use gpui::prelude::*;
use gpui::{AnyElement, Context, FocusHandle, MouseButton, Render, Window, div, px, rgb};
use wasm_bindgen::prelude::*;

use crate::diff_view::DiffView;
use crate::editor::{Buffer, CaretBlink, Scrolling};
use crate::find::Find;
use crate::fs;
use crate::icons;
use crate::keybindings::{Keymap, ShortcutsView};
use crate::load_index;
use crate::load_text;
use crate::menu::{Menu, Target};
use crate::minimap;
use crate::palette::Palette;
use crate::save_index;
use crate::search_view::SearchView;
use crate::selection::Selection;
use crate::settings::{Settings, SettingsView};
use crate::theme::*;

/// Which view the sidebar shows. The explorer keeps its state while the search view is up - the
/// folder's files are the workbench's, not the view's - so switching back lists the same rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sidebar {
    Explorer,
    Search,
}

impl Sidebar {
    /// The name the probe's seam reports.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Sidebar::Explorer => "explorer",
            Sidebar::Search => "search",
        }
    }
}

pub(crate) struct Workbench {
    /// Every file of the open folder, in listing order: what the explorer lists.
    pub(crate) files: Vec<Buffer>,
    /// Whether each file of `files` has a tab open, index for index. Closing a tab flips
    /// this flag; it never touches the file on disk and never removes it from the folder,
    /// so the explorer still lists a closed file and a click on it opens the tab again.
    pub(crate) open: Vec<bool>,
    /// The index into `files` of the tab that is drawn and edited. It can name a closed
    /// file, which is what the workbench holds once the last tab is closed: nothing is
    /// open, so `has_tab` is false and the editor draws empty instead of that buffer's row.
    pub(crate) active: usize,
    pub(crate) focus: FocusHandle,
    pub(crate) scroll_top: usize,
    pub(crate) saved: bool,
    pub(crate) palette: Option<Palette>,
    /// The command ids the palette has run, most recent first: `CommandsHistory` in VS Code, which
    /// ranks commands that scored the same (`palette.rs`).
    pub(crate) recent: Vec<String>,
    /// The find widget: the query, its matches and the replace input. It holds the last search
    /// even while it is off screen, so a closed search is one you can reopen.
    pub(crate) find: Find,
    /// The one context menu that can be open, and the surface it was opened on.
    pub(crate) menu: Option<Menu>,
    /// Where the last shift-click or shift-arrow left the anchor, if one is
    /// still being extended.
    pub(crate) selection: Option<Selection>,
    /// Set between a press on the editor and the button coming back up, so a
    /// pointer move in between extends the selection like a drag.
    pub(crate) dragging: bool,
    /// The caret's blink: whether the bar is hidden this frame, and the task that toggles it.
    pub(crate) caret_blink: CaretBlink,
    /// The viewport's own state: the caret the view was last scrolled to, the wheel distance not
    /// yet spent on a line, and the scrollbar thumb's drag (`editor.rs`'s `Scrolling`).
    pub(crate) scrolling: Scrolling,
    /// The minimap's own: whether the pointer is over it (which is when `editor.minimap.showSlider`'s
    /// "mouseover" draws the slider), whether it is over the slider, a drag of it, and the last
    /// frame's slider (`minimap.rs`).
    pub(crate) minimap: minimap::State,
    /// The diff view, while "Compare Active File with Saved" is open: the comparison it drew
    /// and the rows both panes are aligned to. Escape closes it (`diff_view.rs`).
    pub(crate) diff: Option<DiffView>,
    /// The typed settings registry and the values `settings.json` set - what the editor's font
    /// size, tab size, word wrap and caret blinking, and the find widget's loop, read every frame.
    pub(crate) config: Settings,
    /// Keystroke to command (`keybindings.rs`), with the user's `keybindings.json` resolved over
    /// the defaults. The only path from a key press to a command.
    pub(crate) keymap: Keymap,
    /// The settings editor, while it is open. It takes the editor's column, like the diff view.
    pub(crate) settings_view: Option<SettingsView>,
    /// The keybindings editor, likewise.
    pub(crate) keyboard_view: Option<ShortcutsView>,
    /// Which view the sidebar's drawer shows: the explorer's rows or `search_view.rs`.
    pub(crate) sidebar: Sidebar,
    /// The Search view: the query, its two toggles, whether its box has the keyboard, and the hits
    /// the folder's files hold. It keeps its results while the explorer is shown, so switching back
    /// is one click and not a search.
    pub(crate) search: SearchView,
}

// The probe's seam, and the only reason it exists: the workbench draws on one canvas, so a
// browser test has no DOM tree to read the tab strip from. `rscodeTabs` hands the folder's
// listing, the open tabs and the active one to the page, which keeps them only when a test
// installed `globalThis.__rscodeTabSink`; a page without one pays one property read per open
// or close. The same `inline_js` bridge `fs.rs` uses, so the spike needs no new dependency.
#[wasm_bindgen(inline_js = r#"
const sink = () => (typeof globalThis.__rscodeTabSink === "function" ? globalThis.__rscodeTabSink : null);
export function rscodeTabs(files, open, active) {
  const target = sink();
  if (target) target({ files: files.slice(), open: open.slice(), active });
}
"#)]
unsafe extern "C" {
    #[wasm_bindgen(js_name = rscodeTabs)]
    fn rscode_tabs(files: Vec<String>, open: Vec<String>, active: String);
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
        // The two configuration files live in the open folder, so a reload reads them through the
        // same `fs` seam every other file comes through.
        let config = Settings::load(load_text(crate::settings::FILE).as_deref());
        let keymap = Keymap::load(load_text(crate::keybindings::FILE).as_deref());
        let workbench = Self {
            open: vec![true; files.len()],
            files,
            active: 0,
            focus: cx.focus_handle(),
            scroll_top: 0,
            saved: true,
            palette: None,
            recent: Vec::new(),
            find: Find::closed(),
            menu: None,
            selection: None,
            dragging: false,
            caret_blink: CaretBlink::default(),
            scrolling: Scrolling::default(),
            minimap: minimap::State::default(),
            diff: None,
            config,
            keymap,
            settings_view: None,
            keyboard_view: None,
            sidebar: Sidebar::Explorer,
            search: SearchView::new(),
        };
        workbench.publish_tabs();
        workbench
    }

    /// The buffer the workbench edits. Every file stays loaded, so this is the folder entry
    /// `active` names even when its tab is closed; the call sites that draw or edit check
    /// [`Workbench::has_tab`] first, because an empty workbench has no buffer to show.
    pub(crate) fn buffer(&self) -> &Buffer {
        &self.files[self.active.min(self.files.len().saturating_sub(1))]
    }

    pub(crate) fn buffer_mut(&mut self) -> &mut Buffer {
        let index = self.active.min(self.files.len().saturating_sub(1));
        &mut self.files[index]
    }

    /// Whether the file at `index` has a tab open.
    pub(crate) fn is_open(&self, index: usize) -> bool {
        self.open.get(index).copied().unwrap_or(false)
    }

    /// The open files in folder order: the tab strip, left to right.
    pub(crate) fn tabs(&self) -> Vec<usize> {
        (0..self.files.len()).filter(|index| self.is_open(*index)).collect()
    }

    /// Whether any tab is open at all. False is the defined empty state: no tab, an empty
    /// editor and no buffer to type into, until the explorer opens one.
    pub(crate) fn has_tab(&self) -> bool {
        self.open.iter().any(|open| *open)
    }

    /// Hands the tab strip to the page's test sink, when the page installed one.
    fn publish_tabs(&self) {
        let names = |indices: &[usize]| {
            indices
                .iter()
                .map(|index| self.files[*index].name.clone())
                .collect::<Vec<_>>()
        };
        let active = if self.is_open(self.active) {
            self.files[self.active].name.clone()
        } else {
            String::new()
        };
        let files: Vec<usize> = (0..self.files.len()).collect();
        rscode_tabs(names(&files), names(&self.tabs()), active);
    }

    pub(crate) fn persist(&self) {
        for file in &self.files {
            file.persist();
        }
        save_index(&self.files.iter().map(|file| file.name.clone()).collect::<Vec<_>>());
    }

    /// Selects the file at `index` and makes sure its tab is open: what a click on a tab and
    /// a click on its explorer row both do, and how a closed file comes back.
    pub(crate) fn open(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.files.len() {
            self.open[index] = true;
        }
        self.active = index.min(self.files.len().saturating_sub(1));
        self.saved = true;
        self.scroll_top = 0;
        self.selection = None;
        // The file is what the keyboard is for now: the search box, if it had it, gives it up.
        self.search.focused = false;
        self.publish_tabs();
        cx.notify();
    }

    /// Closes the tab at `index`. The file stays in the folder and in the explorer and its
    /// text stays loaded, so nothing is written and reopening it costs a click. The active
    /// tab hands over to its right neighbour, else its left; closing the last tab leaves the
    /// workbench with no tab at all, which the editor draws as an empty editor.
    pub(crate) fn close(&mut self, index: usize, cx: &mut Context<Self>) {
        if !self.is_open(index) {
            return;
        }
        self.open[index] = false;
        if index == self.active {
            let right = (index + 1..self.files.len()).find(|next| self.is_open(*next));
            let left = (0..index).rev().find(|next| self.is_open(*next));
            if let Some(next) = right.or(left) {
                self.active = next;
                self.saved = true;
                self.scroll_top = 0;
                self.selection = None;
            }
        }
        self.publish_tabs();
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
            .gap_2()
            .bg(rgb(if active { BG_TAB_ACTIVE } else { BG_TAB_IDLE }))
            .text_color(rgb(if active { FG } else { FG_DIM }))
            .text_xs()
            .cursor_pointer()
            .border_t_1()
            .when(active, |element| element.border_color(rgb(ACCENT)))
            .when(!active, |element| element.border_color(rgb(BG_TAB_IDLE)))
            .child(name)
            .child(self.tab_close(index, cx))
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

    /// The tab's close button: the codicon X at the tab's text size, dimmed until the pointer
    /// is over it. `on_click` fires on the way up the tree, so a click on this button would
    /// also reach the row's own handler - which reopens or re-activates the tab it just
    /// closed. The handler stops the event here instead.
    pub(crate) fn tab_close(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id(("tab-close", index))
            .w(px(16.))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .cursor_pointer()
            .font_family(icons::FAMILY)
            .text_size(px(FONT_SIZE))
            .text_color(rgb(FG_DIM))
            .hover(|element| element.text_color(rgb(FG)))
            .child(icons::CLOSE.to_string())
            .on_click(cx.listener(move |workbench, _event, _window, cx| {
                cx.stop_propagation();
                workbench.close(index, cx);
            }))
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

    /// Every tab but `index`, closed from the end so the indices below stay valid, and `index`
    /// left active: what the tab menu's "Close Others" does.
    pub(crate) fn close_others(&mut self, index: usize, cx: &mut Context<Self>) {
        for other in (0..self.files.len()).rev() {
            if other != index {
                self.close(other, cx);
            }
        }
        self.open(index, cx);
    }

    /// Every tab. The editor is left with no tab at all, which it draws as an empty editor
    /// rather than the last buffer: the empty state exists, so nothing has to be kept back.
    pub(crate) fn close_all(&mut self, cx: &mut Context<Self>) {
        for index in (0..self.files.len()).rev() {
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

    /// One activity-bar cell that switches the sidebar's drawer. The active entry is drawn the way the
    /// explorer's cell always was - the bright glyph and the 2px left border of
    /// `activityBar.activeBorder`, which the dark theme defaults to `activityBar.foreground`, so the
    /// border is the foreground's white rather than the accent blue.
    pub(crate) fn drawer(&self, glyph: char, entry: Sidebar, id: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let active = self.sidebar == entry;
        div()
            .id(id)
            .w(px(48.))
            .h(px(44.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .when(active, |element| element.border_l_2())
            .when(active, |element| element.border_color(rgb(FG)))
            .child(icons::codicon(glyph, 24., if active { FG } else { FG_DIM }))
            .on_click(cx.listener(move |workbench, _event, _window, cx| match entry {
                Sidebar::Explorer => workbench.open_explorer(cx),
                Sidebar::Search => workbench.open_search(cx),
            }))
            .into_any_element()
    }

    /// The sidebar's drawer: the explorer's rows, or the Search view - one of them at a time, and the
    /// one that is not drawn keeps its state, because the explorer lists `files`, which the workbench
    /// owns rather than the view.
    fn sidebar_drawer(&mut self, files: Vec<AnyElement>, cx: &mut Context<Self>) -> AnyElement {
        if self.sidebar == Sidebar::Search {
            return self.search_sidebar(cx);
        }
        div()
            .h_full()
            .flex()
            .flex_col()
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
            .children(files)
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
        for index in (0..self.files.len()).filter(|index| self.is_open(*index)) {
            tabs.push(self.tab(index, cx));
        }
        // The status bar and the editor describe a buffer only while one has a tab. Closing
        // the last one leaves the workbench empty rather than showing the row of a file that
        // is no longer open.
        let status: Vec<String> = if self.is_open(self.active) {
            vec![
                format!("{} {}", if saved { "✓" } else { "●" }, name),
                format!("Ln {}, Col {}", line + 1, column + 1),
                format!("{} chars", characters),
                language.to_string(),
            ]
        } else {
            vec!["No open file".to_string()]
        };
        // The diff seam follows the view: the comparison while it is open, null while it is
        // closed - published here, not where the view draws, so closing it is published too.
        crate::diff_view::publish(self.diff.as_ref(), self.scroll_top, window);
        // The two configuration seams are published on every frame for the same reason: the
        // settings in force and the bindings in force outlive the editors that show them.
        crate::settings::publish(&self.config, self.settings_view.as_ref());
        crate::keybindings::publish(&self.keymap, self.keyboard_view.as_ref());
        // The accessible mirror of the document, and the announcements that go with it: what a
        // screen reader gets instead of the canvas (`a11y.rs`). Published here rather than where
        // the editor draws, so a closed tab and the views that take the editor's column say "no
        // editor" instead of leaving the last file's text in the accessibility tree.
        crate::a11y::publish(self);
        // The Search view's state, published on every frame for the same reason: the drawer it draws
        // in is one of two, and a search that is not on screen still has results.
        crate::search_view::publish(&self.search, self.sidebar, &self.files);

        // The diff view takes the editor's place while it is open, on the same column, so the
        // tab strip, the explorer and the status bar stay where they are.
        // The two editors of the preferences take the editor's column, the way the diff view
        // does: the tabs, the explorer and the status bar stay where they are. Only one of the
        // four is ever open - each `open_*` closes the others.
        let editor = if self.settings_view.is_some() {
            crate::editor::publish_hidden();
            self.settings_editor(window, cx)
        } else if self.keyboard_view.is_some() {
            crate::editor::publish_hidden();
            self.keyboard_editor(window)
        } else if self.diff.is_some() {
            crate::editor::publish_hidden();
            self.diff_view(window)
        } else if self.has_tab() {
            self.editor(window, cx)
        } else {
            crate::editor::publish_hidden();
            div().id("editor").flex_1().overflow_hidden().bg(rgb(BG)).into_any_element()
        };
        let palette = self.palette_overlay(cx);
        let find = self.find_overlay(window, cx);
        let menu = self.menu_overlay(cx);

        div()
            .id("workbench")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|workbench, _event, _window, cx| {
                    workbench.dragging = false;
                    // The minimap's slider stops following the pointer here when the release happened
                    // outside the minimap, which the minimap's own handler cannot see.
                    workbench.end_minimap_drag(cx);
                }),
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
                    .h(px(TITLE_HEIGHT))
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
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .bg(rgb(BG_BAR))
                            .child(self.drawer(icons::FILES, Sidebar::Explorer, "activity-explorer", cx))
                            .child(self.drawer(icons::SEARCH, Sidebar::Search, "activity-search", cx))
                            .child(self.icon(icons::SOURCE_CONTROL, false))
                            .child(self.icon(icons::DEBUG, false)),
                    )
                    .child(
                        div()
                            .w(px(190.))
                            .h_full()
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .bg(rgb(BG_SIDE))
                            .child(self.sidebar_drawer(files, cx)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(div().h(px(TAB_STRIP_HEIGHT)).flex().bg(rgb(BG_SIDE)).children(tabs))
                            .child(self.breadcrumbs(window, cx))
                            .child(editor),
                    ),
            )
            .child(
                div()
                    .h(px(STATUS_HEIGHT))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_4()
                    .bg(rgb(ACCENT))
                    .text_color(rgb(0xffffff))
                    .text_xs()
                    .children(status)
                    .child(fs::describe()),
            )
            .children(palette)
            .children(find)
            // The context menu is the last child, so it draws over the palette's scrim and
            // over the chrome; only one of the two is ever open.
            .children(menu)
    }
}

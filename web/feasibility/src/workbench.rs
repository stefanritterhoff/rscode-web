//! The workbench shell: the buffers the tabs open, the activity bar, the explorer, the tabs,
//! the status bar, and the `Render` that stacks them.

use gpui::prelude::*;
use gpui::{
    AnyElement, BoxShadow, Context, FocusHandle, MouseButton, Render, Window, div, hsla, px, rgb,
};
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
use crate::menubar::Menubar;
use crate::menus::MenuItem;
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
    /// The tab strip's own order, as indices into `files` - every file once, open or not, the
    /// way `EditorGroupModel` keeps its editors apart from the folder that lists them. A drag
    /// on the strip moves one entry here and the explorer does not move with it.
    pub(crate) tab_order: Vec<usize>,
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
    /// Whether the tab strip's overflow button has its list of open editors open - VS Code's "show
    /// more" (`multiEditorTabsControl.ts`), which is how a tab that did not fit is reached.
    pub(crate) show_more: bool,
    /// The menu model: every `MenuId` registration of `menus.rs`, parsed once when the workbench
    /// starts, the way the native port builds its own registry. The menu bar, and the three context
    /// menus, ask it what to show and what is enabled.
    pub(crate) menus: Vec<MenuItem>,
    /// The menu bar's own state: whether it has the keyboard, which title that is, and where each
    /// title was painted, which is what places a menu under it (`menubar.rs`).
    pub(crate) menubar: Menubar,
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
    /// Whether the sidebar is drawn. `workbench.action.toggleSidebarVisibility` flips it, and so does
    /// pressing the activity bar's icon of the container that is already showing - upstream's
    /// `workbench.activityBar.iconClickBehavior`, whose default is `toggle`.
    pub(crate) sidebar_visible: bool,
    /// The Search view: the query, its two toggles, whether its box has the keyboard, and the hits
    /// the folder's files hold. It keeps its results while the explorer is shown, so switching back
    /// is one click and not a search.
    pub(crate) search: SearchView,
    /// Whether a drag from the operating system is over the page, so the editor column draws
    /// VS Code's drop overlay under it (`index.html`'s `dragover` and `dragleave`).
    pub(crate) drop_active: bool,
}

/// What a tab carries while it is dragged: the index of the file it shows. `on_drag` hands this
/// to whichever tab the pointer comes up over (`move_tab`), which is the whole of the strip's
/// drag and drop - no payload leaves the tab strip.
struct DraggedTab {
    index: usize,
    name: String,
}

/// The tab a drag draws under the pointer: VS Code's tab being carried, as a copy of the label.
struct DragTab {
    name: String,
}

impl Render for DragTab {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .h(px(30.))
            .px_3()
            .flex()
            .items_center()
            .bg(rgb(BG_TAB_ACTIVE))
            .text_color(rgb(FG))
            .text_xs()
            .font_family("Lilex")
            .opacity(0.85)
            .child(self.name.clone())
    }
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
                "[package]\nname = \"rscode-web-feasibility\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n# one canvas through WebGL2\n[dependencies]\nwasm-bindgen = \"0.2\"\n\n[profile.release]\nopt-level = \"s\"\nlto = true\ncodegen-units = 1\n",
            ),
        ]
    }

    /// Every file of the open folder, in listing order, as loaded at boot: reused when a drop
    /// replaces the folder (`reload_folder`), so the two behave the same.
    fn load() -> Vec<Buffer> {
        match load_index() {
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
        }
    }

    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let files = Self::load();
        // The two configuration files live in the open folder, so a reload reads them through the
        // same `fs` seam every other file comes through.
        let config = Settings::load(load_text(crate::settings::FILE).as_deref());
        let keymap = Keymap::load(load_text(crate::keybindings::FILE).as_deref());
        let workbench = Self {
            open: vec![true; files.len()],
            tab_order: (0..files.len()).collect(),
            files,
            active: 0,
            focus: cx.focus_handle(),
            scroll_top: 0,
            saved: true,
            palette: None,
            recent: Vec::new(),
            find: Find::closed(),
            menu: None,
            show_more: false,
            menus: crate::menus::workbench_menus(),
            menubar: Menubar::default(),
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
            sidebar_visible: true,
            search: SearchView::new(),
            drop_active: false,
        };
        workbench.publish_tabs();
        // The drop's way back in: a browser event is not a GPUI event, so the page's handler
        // needs the app and this view to run one update (`drop.rs`).
        crate::drop::remember(cx);
        workbench
    }

    /// Takes the folder the page has just opened, replacing everything the last one held: the
    /// files, the tab strip and the order it was dragged into, the views that take the editor's
    /// column, the selection and the scroll position. What a drop from the operating system does
    /// once `index.html` has the new listing in place, so a dropped folder opens on the same
    /// state a folder opened at the start screen does.
    pub(crate) fn reload_folder(&mut self, cx: &mut Context<Self>) {
        fs::refresh();
        let files = Self::load();
        self.open = vec![true; files.len()];
        self.tab_order = (0..files.len()).collect();
        self.files = files;
        self.active = 0;
        self.scroll_top = 0;
        self.saved = true;
        self.selection = None;
        self.palette = None;
        self.menu = None;
        self.show_more = false;
        self.find = Find::closed();
        self.diff = None;
        self.settings_view = None;
        self.keyboard_view = None;
        self.sidebar = Sidebar::Explorer;
        self.sidebar_visible = true;
        self.search = SearchView::new();
        self.config = Settings::load(load_text(crate::settings::FILE).as_deref());
        self.keymap = Keymap::load(load_text(crate::keybindings::FILE).as_deref());
        self.publish_tabs();
        cx.notify();
    }

    /// Whether a drag carrying files is over the page: the editor column draws VS Code's
    /// `editorGroup.dropBackground` while it is (`index.html` calls `rscodeDragOver`).
    pub(crate) fn set_drop_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.drop_active == active {
            return;
        }
        self.drop_active = active;
        cx.notify();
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

    /// The open files in tab order: the tab strip, left to right. That is the folder's order
    /// until a tab is dragged, and then it is whatever the last drag left (`move_tab`).
    pub(crate) fn tabs(&self) -> Vec<usize> {
        self
            .tab_order
            .iter()
            .copied()
            .filter(|index| *index < self.files.len() && self.is_open(*index))
            .collect()
    }

    /// Moves the tab of file `from` to where the tab of file `to` is drawn, which is what a
    /// drag on the strip does when it is dropped on another tab: `EditorTabsControl`'s
    /// `moveEditor` in VS Code, with the drop taking the target's slot rather than its
    /// neighbour's. A drag to the right lands after the tab it was dropped on, a drag to the
    /// left before it, so the dragged tab ends up where the pointer left it.
    pub(crate) fn move_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from == to || from >= self.files.len() || to >= self.files.len() {
            return;
        }
        let strip = self.tabs();
        let (Some(source), Some(target)) = (
            strip.iter().position(|index| *index == from),
            strip.iter().position(|index| *index == to),
        ) else {
            // Both ends of the drag have to be open tabs: a drop on a closed file's slot, which
            // the strip never draws, moves nothing.
            return;
        };
        self.tab_order.retain(|index| *index != from);
        let Some(anchor) = self.tab_order.iter().position(|index| *index == to) else {
            return;
        };
        let at = if target > source { anchor + 1 } else { anchor };
        self.tab_order.insert(at, from);
        self.publish_tabs();
        cx.notify();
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
        // The file is what the keyboard is for now: the search box, if it had it, gives it up, and
        // so does the tab strip's list of open editors - the tab it names is on screen now.
        self.search.focused = false;
        self.show_more = false;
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

    /// One tab at `width` pixels, which `tabstrip::layout` decided: a tab wider than its label needs
    /// is a `fit` or `fixed` bar padding it out, and a narrower one truncates.
    pub(crate) fn tab(&self, index: usize, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let active = index == self.active;
        let name = self.files[index].name.clone();
        div()
            .id(("tab", index))
            .w(px(width))
            .h_full()
            .flex_shrink_0()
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
            // The file's icon, as the explorer draws it: `editorTabsControl` puts the same
            // `IconLabel` on a tab that an explorer row has.
            .child(icons::file(&name, self.files[index].language(), 14.))
            // `fit` can leave a tab narrower than its label, so the label is what gives: it clips
            // with an ellipsis and the close button keeps its 16px.
            .child(div().flex_1().overflow_hidden().truncate().child(name))
            .child(self.tab_close(index, cx))
            // A tab is dragged along the strip and dropped on another tab, which moves it there
            // (`move_tab`). `on_drag` is gpui's own gesture - a press plus a pointer move past
            // its threshold - so the browser is not involved, and the drop is the button coming
            // up over another tab. The dragged value carries the file index the drop needs, and
            // the tab being carried is drawn under the pointer by `DragTab`.
            .on_drag(
                DraggedTab {
                    index,
                    name: self.files[index].name.clone(),
                },
                |drag, _offset, _window, cx| {
                    cx.new(|_| DragTab {
                        name: drag.name.clone(),
                    })
                },
            )
            .on_drop::<DraggedTab>(cx.listener(
                move |workbench, drag: &DraggedTab, _window, cx| {
                    workbench.move_tab(drag.index, index, cx);
                },
            ))
            // VS Code activates a tab on the press, not on the release
            // (`multiEditorTabsControl.ts`, `EventType.MOUSE_DOWN`), so a drag of an inactive
            // tab carries the buffer the click would have opened. The `on_click` below stays:
            // a click is still what reopens a closed file's tab.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |workbench, _event: &gpui::MouseDownEvent, _window, cx| {
                    workbench.open(index, cx);
                }),
            )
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

    /// The strip's overflow button, which `multiEditorTabsControl.ts` puts on the bar when the tabs
    /// do not fit: a press opens the list of every open tab, and a second closes it.
    fn overflow_button(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("show-more")
            .w(px(crate::tabstrip::MORE))
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .font_family(icons::FAMILY)
            .text_size(px(FONT_SIZE))
            .text_color(rgb(if self.show_more { FG } else { FG_DIM }))
            .cursor_pointer()
            .hover(|element| element.text_color(rgb(FG)))
            .child(icons::ELLIPSIS.to_string())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|workbench, _event, _window, cx| {
                    // The press is the button's alone: without this it would also reach the workbench
                    // and a left press in the strip is how a tab is dragged.
                    cx.stop_propagation();
                    workbench.show_more = !workbench.show_more;
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    /// The list the overflow button opens: every open tab in strip order with the active one
    /// marked, which is how upstream's "open editors" reaches a tab that is not on the bar. It is a
    /// pointer surface; Escape closes it (`keys.rs`), and so does opening a tab.
    fn open_editors(&self, cx: &mut Context<Self>) -> AnyElement {
        let active = self.active;
        let rows: Vec<AnyElement> = self
            .tabs()
            .into_iter()
            .enumerate()
            .map(|(position, index)| {
                let name = self.files[index].name.clone();
                let current = index == active;
                div()
                    .id(("open-editor", position))
                    .h(px(22.))
                    .px_3()
                    .flex()
                    .items_center()
                    .bg(rgb(if current { MENU_SELECTED } else { MENU_BG }))
                    .text_color(rgb(if current { 0xffffff } else { FG }))
                    .text_xs()
                    .cursor_pointer()
                    .hover(|element| element.bg(rgb(MENU_HOVER)))
                    .truncate()
                    .child(name)
                    .on_click(cx.listener(move |workbench, _event, _window, cx| {
                        workbench.show_more = false;
                        workbench.open(index, cx);
                    }))
                    .into_any_element()
            })
            .collect();
        div()
            .id("open-editors")
            .absolute()
            .top(px(TAB_STRIP_HEIGHT))
            .right(px(8.))
            .w(px(240.))
            .py(px(4.))
            .flex()
            .flex_col()
            .bg(rgb(MENU_BG))
            .border_1()
            .border_color(rgb(MENU_BORDER))
            // `.context-view`'s lift, now that the page is known to paint one: `0 2px 8px rgba(0,0,0,.36)`.
            .shadow(vec![BoxShadow::new(px(0.), px(2.), hsla(0., 0., 0., 0.36)).blur_radius(px(8.))])
            .text_color(rgb(FG))
            .text_xs()
            .children(rows)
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
            .child(icons::file(&name, self.files[index].language(), 14.))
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
            // `ActivityAction.run`: the container that is already showing and visible is hidden, any
            // other press opens that container - which also brings the sidebar back when it is
            // hidden, the way a second press on the same icon does upstream.
            .on_click(cx.listener(move |workbench, _event, _window, cx| {
                if workbench.sidebar_visible && workbench.sidebar == entry {
                    workbench.toggle_sidebar(cx);
                    return;
                }
                match entry {
                    Sidebar::Explorer => workbench.open_explorer(cx),
                    Sidebar::Search => workbench.open_search(cx),
                }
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
        // The strip is drawn in the order a drag left it, which is `tabs()` - not the folder's
        // order, which is only what the strip starts as. How much of it the bar has room for is
        // `tabstrip::layout`'s answer, and the tabs it leaves out are behind the overflow button.
        let order = self.tabs();
        let labels: Vec<&str> = order.iter().map(|index| self.files[*index].name.as_str()).collect();
        let strip = crate::tabstrip::layout(
            self.config.tab_sizing(),
            &labels,
            crate::editor::advance(window, FONT_SIZE),
            (window.bounds().size.width.as_f32() - self.editor_x()).max(0.0),
        );
        let mut tabs: Vec<AnyElement> = Vec::new();
        for (position, index) in order.iter().take(strip.hidden).enumerate() {
            tabs.push(self.tab(*index, strip.widths[position], cx));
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
        crate::diff_view::publish(self.diff.as_ref(), self.scroll_top, window, self.editor_x());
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
            // The menu bar, in the band the spike's title row used to fill: the top row is the
            // bar's, as it is on VS Code's Windows and Linux windows (menubar.rs).
            .child(self.menu_bar(cx))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .child(
                        div()
                            .w(px(crate::metrics::METRICS.activity_bar_width))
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
                    // `workbench.action.toggleSidebarVisibility` takes the whole column, not the
                    // rows: the activity bar beside it stays, and the editor column grows into the
                    // 190px because the row is a flex row.
                    .children(self.sidebar_visible.then(|| {
                        div()
                            .w(px(crate::metrics::METRICS.sidebar_width))
                            .h_full()
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .bg(rgb(BG_SIDE))
                            .child(self.sidebar_drawer(files, cx))
                    }))
                    .child(
                        div()
                            .id("editor-column")
                            .relative()
                            .flex_1()
                            .h_full()
                            .flex()
                            .flex_col()
                            // `editortabscontrol.css` gives the whole title - the strip's empty
                            // area as well as its tabs - `cursor: pointer`.
                            .child(
                                div()
                                    .h(px(TAB_STRIP_HEIGHT))
                                    .flex()
                                    .bg(rgb(BG_SIDE))
                                    .cursor_pointer()
                                    .child(div().flex().flex_1().overflow_hidden().children(tabs))
                                    .children(strip.more.then(|| self.overflow_button(cx))),
                            )
                            // The breadcrumb band sits between the strip and the first line, where
                            // `breadcrumbsControl.ts` puts it: 22px, the editor's column.
                            .child(self.breadcrumbs(window, cx))
                            // The overflow button's list hangs under the strip, on this column, so it
                            // is placed against the same box the strip is drawn in.
                            .children(self.show_more.then(|| self.open_editors(cx)))
                            .child(editor)
                            // VS Code's overlay under a drag carrying files
                            // (`editorGroup.dropBackground`, over everything below the title bar of
                            // the group): shown while the page says a drag is over.
                            .children(self.drop_active.then(|| {
                                div()
                                    .id("drop-overlay")
                                    .absolute()
                                    .top(px(TAB_STRIP_HEIGHT + BREADCRUMBS_HEIGHT))
                                    .left_0()
                                    .right_0()
                                    .bottom_0()
                                    .bg(rgb(DROP_OVERLAY))
                                    .opacity(0.5)
                                    .into_any_element()
                            })),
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

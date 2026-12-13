//! The context menu: one popup, the model behind it and the keys it owns.
//!
//! VS Code has a context menu on three surfaces of this spike - a tab, a row in the explorer
//! and the editor body - and all three open the same thing, so the popup lives here once and
//! `Workbench::open_menu` is the only way to open one. `Menu` is plain data: the rows it
//! lists, which row Up/Down has on, and where it sits; `menu_overlay` draws it. Nothing in
//! this module edits a buffer. [`Command`] names what a row does and `run_command` calls the
//! same `Workbench` entry point the keyboard shortcut calls (`clip`, `paste`, `undo`,
//! `select_all`, `open`, `close`), so a menu item and its accelerator cannot drift apart.
//!
//! The page cannot see a canvas, so `publish` mirrors the open menu into
//! `globalThis.__rscodeMenu` for a probe to read - the same bridge `fs.rs` uses, one global
//! that follows the popup's own state instead of duplicating it.

use std::cell::RefCell;

use gpui::prelude::*;
use gpui::{AnyElement, Context, KeyDownEvent, MouseButton, Pixels, Point, Window, div, px, rgb};
use wasm_bindgen::prelude::*;

use crate::theme::*;
use crate::workbench::Workbench;

/// The popup's metrics: VS Code's menus are 13px UI text in 22px rows, over the sidebar's
/// background, inside a 1px border.
const TEXT: f32 = 13.0;
const ROW: f32 = 22.0;
/// The 4px the first and last row sit inside, `menu.padding` upstream.
const PAD: f32 = 4.0;
/// The 12px either side of a row's text.
const PAD_X: f32 = 12.0;
/// A separator is a 1px line with 4px either side of it.
const SEPARATOR: f32 = 9.0;
/// Rough advance of one character of 13px UI text. gpui only knows the exact width after a
/// layout pass, and the popup has to be placed - and clamped to the window - before it has
/// one, so the width is estimated from the longest label and its accelerator.
const ADVANCE: f32 = 7.0;
const MIN_WIDTH: f32 = 140.0;
const MAX_WIDTH: f32 = 360.0;

/// The surface a menu was opened on, and which buffer it acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// A tab row, by index into `Workbench::files`.
    Tab(usize),
    /// An explorer row, by index into `Workbench::files`.
    File(usize),
    /// The editor body: whatever the active buffer is.
    Editor,
}

impl Target {
    /// The name the page's `__rscodeMenu.surface` carries.
    fn surface(self) -> &'static str {
        match self {
            Target::Tab(_) => "tab",
            Target::File(_) => "file",
            Target::Editor => "editor",
        }
    }

    /// The buffer the menu acts on, or -1 for the editor body, which follows the active one.
    fn buffer(self) -> isize {
        match self {
            Target::Tab(index) | Target::File(index) => index as isize,
            Target::Editor => -1,
        }
    }
}

/// What running a row does. Every variant is also a key the editor handles - `Redo` is Ctrl or Cmd
/// with Y, and Shift+Z with either - and both call one function, so the menu is a second way to
/// reach a command rather than a second implementation of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Open(usize),
    Close(usize),
    CloseOthers(usize),
    CloseAll,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Undo,
    Redo,
}

/// One line of the popup.
pub(crate) enum Row {
    /// A command: its label, the accelerator drawn dim at the right edge, whether it can run,
    /// and what running it calls.
    Item {
        label: &'static str,
        accelerator: Option<&'static str>,
        enabled: bool,
        command: Command,
    },
    /// A 1px line that groups the rows above it from the rows below.
    Separator,
}

impl Row {
    pub(crate) fn item(
        label: &'static str,
        accelerator: Option<&'static str>,
        enabled: bool,
        command: Command,
    ) -> Self {
        Row::Item {
            label,
            accelerator,
            enabled,
            command,
        }
    }

    pub(crate) fn separator() -> Self {
        Row::Separator
    }

    fn enabled_item(&self) -> bool {
        matches!(self, Row::Item { enabled: true, .. })
    }
}

/// One open popup, as data.
pub(crate) struct Menu {
    target: Target,
    rows: Vec<Row>,
    /// The row Up/Down is on and Enter runs. It is always an enabled `Row::Item` when the menu
    /// has one, and points at the first of them when the menu opens - VS Code draws no
    /// highlight until the pointer or a key moves it, which this spike does not need.
    index: usize,
    /// Where the popup's top-left corner sits: the pointer, clamped to the window.
    at: Point<Pixels>,
    /// How wide to draw it, from the longest row.
    width: f32,
}

impl Menu {
    pub(crate) fn new(target: Target, rows: Vec<Row>, at: Point<Pixels>) -> Self {
        let index = rows.iter().position(Row::enabled_item).unwrap_or(0);
        let width = rows
            .iter()
            .filter_map(|row| match row {
                Row::Item {
                    label,
                    accelerator,
                    ..
                } => Some(
                    label.chars().count() as f32 * ADVANCE
                        + accelerator
                            .map(|text| text.chars().count() as f32 * ADVANCE + 24.0)
                            .unwrap_or_default(),
                ),
                Row::Separator => None,
            })
            .fold(0.0_f32, f32::max);
        Self {
            target,
            rows,
            index,
            at,
            width: (width + PAD_X * 2.0 + 2.0).clamp(MIN_WIDTH, MAX_WIDTH),
        }
    }

    /// The height the rows come to, for keeping the popup inside the window.
    pub(crate) fn height(&self) -> f32 {
        let rows: f32 = self
            .rows
            .iter()
            .map(|row| match row {
                Row::Item { .. } => ROW,
                Row::Separator => SEPARATOR,
            })
            .sum();
        rows + PAD * 2.0 + 2.0
    }

    pub(crate) fn width(&self) -> f32 {
        self.width
    }

    /// Where the popup's top-left corner goes, once it has been kept inside the window.
    pub(crate) fn at(&self) -> Point<Pixels> {
        self.at
    }

    pub(crate) fn place(&mut self, at: Point<Pixels>) {
        self.at = at;
    }

    /// Whether a row is the one Enter would run, which is the one drawn highlighted.
    fn highlighted(&self, position: usize) -> bool {
        position == self.index && self.rows.get(position).is_some_and(Row::enabled_item)
    }

    /// The command Up/Down left highlighted, if any row can run.
    fn selected(&self) -> Option<Command> {
        match self.rows.get(self.index) {
            Some(Row::Item {
                enabled: true,
                command,
                ..
            }) => Some(*command),
            _ => None,
        }
    }

    /// Moves the highlight one enabled row on, wrapping at either end the way VS Code's menus
    /// do, and stepping over separators and greyed rows.
    fn step(&mut self, forward: bool) {
        let count = self.rows.len();
        if count == 0 {
            return;
        }
        let mut at = self.index;
        for _ in 0..count {
            at = if forward {
                (at + 1) % count
            } else {
                (at + count - 1) % count
            };
            if self.rows[at].enabled_item() {
                self.index = at;
                return;
            }
        }
    }

    /// What the page reads as `globalThis.__rscodeMenu`: the surface, the buffer, the rows in
    /// drawing order (a separator as `{"separator":true}`) and the label Enter would run.
    fn describe(&self) -> String {
        let rows: Vec<String> = self
            .rows
            .iter()
            .map(|row| match row {
                Row::Separator => "{\"separator\":true}".to_string(),
                Row::Item {
                    label,
                    accelerator,
                    enabled,
                    ..
                } => format!(
                    "{{\"label\":\"{label}\",\"accelerator\":{},\"enabled\":{enabled}}}",
                    match accelerator {
                        Some(text) => format!("\"{text}\""),
                        None => "null".to_string(),
                    }
                ),
            })
            .collect();
        let selected = match self.rows.get(self.index) {
            Some(Row::Item {
                label,
                enabled: true,
                ..
            }) => format!("\"{label}\""),
            _ => "null".to_string(),
        };
        format!(
            "{{\"surface\":\"{}\",\"buffer\":{},\"selected\":{selected},\"rows\":[{}]}}",
            self.target.surface(),
            self.target.buffer(),
            rows.join(",")
        )
    }
}

// The page side of the bridge. A canvas has no DOM to inspect, so the open menu is mirrored
// into one global that a probe can read; `null` is a closed menu. Written as `inline_js` for
// the reason `fs.rs` gives: the whole boundary is one `extern` block, and the spike needs no
// new dependency to reach the page.
#[wasm_bindgen(inline_js = r#"
export function rscodePublishMenu(json) { globalThis.__rscodeMenu = JSON.parse(json); }
"#)]
unsafe extern "C" {
    #[wasm_bindgen(js_name = rscodePublishMenu)]
    fn rscode_publish_menu(json: &str);
}

thread_local! {
    /// The last payload handed to the page: the render loop calls `publish` on every frame,
    /// and crossing into JavaScript is only worth it when what is on screen changed.
    static PUBLISHED: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Mirrors the open menu into `globalThis.__rscodeMenu`, or null when none is open.
fn publish(menu: Option<&Menu>) {
    let payload = menu.map(Menu::describe).unwrap_or_else(|| "null".to_string());
    let changed = PUBLISHED.with(|last| {
        let mut last = last.borrow_mut();
        if last.as_deref() == Some(payload.as_str()) {
            return false;
        }
        *last = Some(payload.clone());
        true
    });
    if changed {
        rscode_publish_menu(&payload);
    }
}

impl Workbench {
    /// Opens the menu for one surface at `at`, closing the palette: a right click is a
    /// request for a menu, and only one overlay is open at a time.
    pub(crate) fn open_menu(
        &mut self,
        target: Target,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.palette = None;
        let mut menu = Menu::new(target, self.menu_rows(target), at);
        // VS Code flips a menu that would leave the window to the other side of the pointer;
        // this keeps it inside the window instead, which is enough while the popup is small.
        let bounds = window.bounds().size;
        let x = menu.at().x.as_f32().min((bounds.width.as_f32() - menu.width()).max(0.0));
        let y = menu.at().y.as_f32().min((bounds.height.as_f32() - menu.height()).max(0.0));
        menu.place(Point {
            x: px(x),
            y: px(y),
        });
        self.menu = Some(menu);
        cx.notify();
    }

    /// The rows one surface lists, and which of them are available right now.
    fn menu_rows(&self, target: Target) -> Vec<Row> {
        let selected = self.selection.is_some_and(|selection| !selection.is_empty());
        // Closing a tab never touches the file: the explorer keeps listing it and a click
        // opens it again (see `Workbench::close`), and the last tab leaves the defined empty
        // editor, so a close row is available wherever a tab is open.
        let tabs = self.tabs().len();
        let undoable = !self.buffer().undo.is_empty();
        // The redo side of the same stack, so the row is available exactly while an undo can be
        // given back - the way VS Code greys Redo when there is nothing redoable.
        let redoable = !self.buffer().redo.is_empty();
        let empty = self.buffer().text.is_empty();
        match target {
            Target::Tab(index) => vec![
                Row::item("Close", None, true, Command::Close(index)),
                Row::separator(),
                Row::item("Close Others", None, tabs > 1, Command::CloseOthers(index)),
                Row::item("Close All", None, tabs > 0, Command::CloseAll),
            ],
            Target::File(index) => vec![
                Row::item("Open", None, true, Command::Open(index)),
                Row::separator(),
                Row::item("Close", None, self.is_open(index), Command::Close(index)),
            ],
            Target::Editor => vec![
                Row::item("Cut", Some("Ctrl+X"), selected, Command::Cut),
                Row::item("Copy", Some("Ctrl+C"), selected, Command::Copy),
                Row::item("Paste", Some("Ctrl+V"), true, Command::Paste),
                Row::separator(),
                Row::item("Select All", Some("Ctrl+A"), !empty, Command::SelectAll),
                Row::separator(),
                Row::item("Undo", Some("Ctrl+Z"), undoable, Command::Undo),
                Row::item("Redo", Some("Ctrl+Y"), redoable, Command::Redo),
            ],
        }
    }

    /// Runs one row, through the entry point its shortcut uses.
    pub(crate) fn run_command(&mut self, command: Command, cx: &mut Context<Self>) {
        self.menu = None;
        match command {
            Command::Open(index) => self.open(index, cx),
            Command::Close(index) => self.close(index, cx),
            Command::CloseOthers(index) => self.close_others(index, cx),
            Command::CloseAll => self.close_all(cx),
            Command::Cut => self.clip(cx, true),
            Command::Copy => self.clip(cx, false),
            Command::Paste => self.paste(cx),
            Command::SelectAll => self.select_all(cx),
            Command::Undo => self.undo(cx),
            Command::Redo => self.redo(cx),
        }
        cx.notify();
    }

    /// The keys an open menu owns, the way the palette owns its own: Up and Down move,
    /// Enter runs the highlighted row, Escape closes, and nothing else reaches the editor.
    pub(crate) fn on_menu_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => {
                self.menu = None;
                cx.notify();
            }
            "up" => {
                if let Some(menu) = self.menu.as_mut() {
                    menu.step(false);
                }
                cx.notify();
            }
            "down" => {
                if let Some(menu) = self.menu.as_mut() {
                    menu.step(true);
                }
                cx.notify();
            }
            "enter" => {
                let command = self.menu.as_ref().and_then(Menu::selected);
                match command {
                    Some(command) => self.run_command(command, cx),
                    None => {
                        self.menu = None;
                        cx.notify();
                    }
                }
            }
            _ => {}
        }
    }

    /// The popup, drawn above everything else, plus the sheet that closes it on a click
    /// anywhere else. Absolute, so it sits over the chrome and the editor without moving them.
    pub(crate) fn menu_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        publish(self.menu.as_ref());
        let menu = self.menu.as_ref()?;

        let mut rows: Vec<AnyElement> = Vec::with_capacity(menu.rows.len());
        for (position, row) in menu.rows.iter().enumerate() {
            rows.push(match row {
                Row::Separator => div()
                    .h(px(1.))
                    .mx(px(PAD))
                    .my(px(PAD))
                    .bg(rgb(BORDER))
                    .into_any_element(),
                Row::Item {
                    label,
                    accelerator,
                    enabled,
                    command,
                } => {
                    let highlighted = menu.highlighted(position);
                    let command = *command;
                    let enabled = *enabled;
                    let label = *label;
                    let accelerator = *accelerator;
                    div()
                        .id(("menu-row", position))
                        .h(px(ROW))
                        .px(px(PAD_X))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_4()
                        .text_size(px(TEXT))
                        .when(highlighted, |element| element.bg(rgb(BG_SELECTED)))
                        .when(enabled && !highlighted, |element| {
                            element.hover(|element| element.bg(rgb(BG_ACTIVE_ROW)))
                        })
                        .text_color(rgb(if enabled { FG } else { FG_GUTTER }))
                        // actionWidget.css `.monaco-list-row { cursor: pointer }`: an enabled
                        // row runs its command, a disabled one does nothing and keeps the arrow.
                        .when(enabled, |element| element.cursor_pointer())
                        .child(label)
                        .child(match accelerator {
                            Some(text) => div()
                                .text_color(rgb(FG_DIM))
                                .child(text)
                                .into_any_element(),
                            None => div().into_any_element(),
                        })
                        .when(enabled, |element| {
                            element.on_click(cx.listener(
                                move |workbench, _event, _window, cx| {
                                    workbench.run_command(command, cx);
                                },
                            ))
                        })
                        .into_any_element()
                }
            });
        }

        let at = menu.at();
        Some(
            div()
                .id("menu-sheet")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                // A press anywhere else dismisses the menu and does not reach what is under
                // it, which is what VS Code's menus do.
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|workbench, _event: &gpui::MouseDownEvent, _window, cx| {
                        workbench.menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|workbench, _event: &gpui::MouseDownEvent, _window, cx| {
                        workbench.menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .id("menu")
                        .absolute()
                        .left(at.x)
                        .top(at.y)
                        .w(px(menu.width()))
                        .flex()
                        .flex_col()
                        .bg(rgb(BG_SIDE))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .text_color(rgb(FG))
                        .py(px(PAD))
                        // The rows are the only part of the popup that acts on a press; the
                        // padding around them must not let the press through to the sheet.
                        .occlude()
                        .children(rows),
                )
                .into_any_element(),
        )
    }
}

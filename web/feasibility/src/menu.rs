//! The popup: one menu of the model, drawn where it was opened, and the keys it owns.
//!
//! There is one popup in the spike's workbench - the menu bar opens its menus into it, a right click
//! on a tab, on an explorer row or in the editor body opens it too - so it lives here once. What a
//! popup *lists* is not decided here: `Workbench::open_menu` and `Workbench::open_bar_menu` ask
//! `menus::menu_actions` for the rows of a `MenuId` against the workbench's context keys, and this
//! module turns those into drawings. A row therefore carries a command **id**, and
//! `Workbench::run_menu_command` runs the entry point that id names - the same one the keystroke and
//! the palette row reach - so a menu item cannot drift from its accelerator.
//!
//! The metrics are the reference's, read out of `src/vs/base/browser/ui/menu/menu.ts`'s stylesheet
//! (`MenuActionViewItem` / `.monaco-menu .monaco-action-bar.vertical`), except the two the existing
//! probes pin:
//!
//! - row `height: var(--vscode-spacing-size240, 24px)` and `.action-menu-item { margin: 0
//!   var(--vscode-spacing-size40, 4px) }` - [`ROW`] stays 22px because `probe-menu.mjs` walks rows 22
//!   apart, and [`SEPARATOR`] stays 9px because it steps 9px over a separator; 24 and 11 are the
//!   numbers to move into `chrome.rs` once that probe is re-derived.
//! - `border-radius: var(--vscode-cornerRadius-medium)`, 6px (`platform/theme/common/sizes/baseSizes.ts`).
//! - `.menu-item-check { width: 2em }`: the slot a check mark sits in, reserved on every row.
//! - `.action-label:not(.separator), .keybinding { padding: 0 2em }`, 26px either side at 13px; the
//!   spike keeps 12px, because its rows are 22px tall and its labels are short.
//! - `.action-label.separator` is the 1px line, `margin: 5px 0` and no side margin on Linux
//!   (`.linux .action-label.separator { margin-left: 0; margin-right: 0 }`).
//! - `.submenu-indicator { font-size: 60%; padding: 0 1.8em }`: the arrow on a submenu row.
//!
//! **No shadow yet.** `.context-view` lifts the popup with a box-shadow upstream, and `gpui_web` does
//! paint one (`web/plan-visuals.md`, measured by `web/tools/probe-visual.mjs`), but this popup does
//! not set it: it is separated from what is under it by a 1px border in the theme's border colour
//! instead. Dark+ sets `menu.border` and `widget.border` to null - both are contrast-only - so the line
//! is the border colour the spike's chrome already draws (`editorWidget.border` over the widget's
//! background is #464647; the spike's `BORDER` is #454545 and `probe-menu.mjs` asserts that exact
//! value). Adding the shadow means moving that assertion, not finding a missing feature.
//!
//! The page cannot see a canvas, so `publish` mirrors the open popup into `globalThis.__rscodeMenu`
//! for a probe to read - the same bridge `fs.rs` uses, one global that follows the popup's own state
//! instead of duplicating it.

use std::cell::RefCell;

use gpui::prelude::*;
use gpui::{AnyElement, Context, KeyDownEvent, MouseButton, Pixels, Point, Window, div, px, rgb};
use wasm_bindgen::prelude::*;

use crate::contextkey;
use crate::json::Value;
use crate::keybindings::{self, Command, Keymap};
use crate::menus::{MenuAction, MenuId};
use crate::theme::*;
use crate::workbench::Workbench;

/// VS Code's UI text size; `.action-label` and `.keybinding` take `font-size: inherit` in the
/// vertical action bar.
const TEXT: f32 = 13.0;
/// A row's height: 22px, not the reference's 24 - see the module note.
const ROW: f32 = 22.0;
/// `.monaco-action-bar.vertical { padding: 4px 0 }`: the padding above the first row and below the last.
const PAD: f32 = 4.0;
/// `.action-menu-item { margin: 0 var(--vscode-spacing-size40, 4px) }`.
const ITEM_MARGIN: f32 = 4.0;
/// `.action-menu-item { border-radius: var(--vscode-cornerRadius-medium) }`.
const RADIUS: f32 = 6.0;
/// `.menu-item-check { width: 2em }`, the slot before a row's label: a checked row draws the tick
/// there, an unchecked one leaves it empty, so the labels of a menu line up.
const CHECK: f32 = 22.0;
/// `.action-label:not(.separator), .keybinding { padding: 0 2em }`, tightened to 12px - see the module note.
const PAD_X: f32 = 12.0;
/// The separator: a 1px line with 4px either side, 9px in all - see the module note.
const SEPARATOR: f32 = 9.0;
/// `.submenu-indicator { padding: 0 1.8em }`, and `.submenu-indicator.codicon { font-size: 16px
/// !important }` for the glyph itself: the arrow's own column, at the size a codicon is drawn in.
const SUBMENU: f32 = 22.0;
/// Rough advance of one character of 13px UI text. gpui only knows the exact width after a layout
/// pass, and the popup has to be placed - and clamped to the window - before it has one, so the width
/// is estimated from the longest label and its accelerator.
const ADVANCE: f32 = 7.0;
const MIN_WIDTH: f32 = 140.0;
const MAX_WIDTH: f32 = 360.0;

/// The surface a popup was opened on, and which buffer it acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// A tab row, by index into `Workbench::files`.
    Tab(usize),
    /// An explorer row, by index into `Workbench::files`.
    File(usize),
    /// The editor body: whatever the active buffer is.
    Editor,
    /// A menu of the menu bar, by its index there: the bar's titles are the main menu's submenus.
    Bar(usize),
}

impl Target {
    /// The name the page's `__rscodeMenu.surface` carries.
    fn surface(self) -> &'static str {
        match self {
            Target::Tab(_) => "tab",
            Target::File(_) => "file",
            Target::Editor => "editor",
            Target::Bar(_) => "menubar",
        }
    }

    /// The buffer the menu acts on, or -1 for the surfaces that follow the active one.
    fn buffer(self) -> isize {
        match self {
            Target::Tab(index) | Target::File(index) => index as isize,
            Target::Editor | Target::Bar(_) => -1,
        }
    }

    /// The buffer the menu's rows are evaluated against, `None` for the active one.
    fn index(self) -> Option<usize> {
        match self {
            Target::Tab(index) | Target::File(index) => Some(index),
            Target::Editor | Target::Bar(_) => None,
        }
    }

    /// The `MenuId` a right click on this surface opens; the bar's menus are named by their own entry.
    fn menu(self) -> Option<MenuId> {
        match self {
            Target::Tab(_) => Some(MenuId::TabContext),
            Target::File(_) => Some(MenuId::ExplorerContext),
            Target::Editor => Some(MenuId::EditorContext),
            Target::Bar(_) => None,
        }
    }
}

/// One line of the popup.
pub(crate) enum Row {
    /// A command: the label the model gave it, the accelerator the registry holds for its id,
    /// whether it can run, and whether it is checked.
    Command { id: &'static str, title: String, accelerator: Option<String>, enabled: bool, checked: bool },
    /// A submenu: its label and the rows it opens, drawn in a popup of its own.
    Submenu { title: String, rows: Vec<Row> },
    /// A 1px line that groups the rows above it from the rows below.
    Separator,
}

impl Row {
    fn enabled_item(&self) -> bool {
        matches!(self, Row::Command { enabled: true, .. } | Row::Submenu { .. })
    }

    /// The height this row takes in the popup, which is what places the row under it.
    fn height(&self) -> f32 {
        match self {
            Row::Command { .. } | Row::Submenu { .. } => ROW,
            Row::Separator => SEPARATOR,
        }
    }

}

/// The rows a menu of the model draws. `accelerator` is the primary keybinding of the command's id,
/// which is `getMenubarKeybinding`'s lookup in the native bar: the first binding of the resolved
/// table, so a user's binding overrides a default and a default with two chords shows the first.
pub(crate) fn rows(actions: &[MenuAction], keymap: &Keymap) -> Vec<Row> {
    actions
        .iter()
        .map(|action| match action {
            MenuAction::Command { id, title, enabled, checked } => Row::Command {
                id,
                title: title.clone(),
                accelerator: accelerator(keymap, id),
                enabled: *enabled,
                checked: *checked,
            },
            MenuAction::Submenu { title, actions, .. } => Row::Submenu { title: title.clone(), rows: rows(actions, keymap) },
            MenuAction::Separator => Row::Separator,
        })
        .collect()
}

/// The label of a command's primary keybinding, `None` for a command nothing is bound to.
fn accelerator(keymap: &Keymap, id: &str) -> Option<String> {
    keymap
        .bindings
        .iter()
        .find(|binding| binding.command.id() == id)
        .map(|binding| keybindings::label(&binding.keys))
}

/// One open popup, as data.
pub(crate) struct Menu {
    target: Target,
    rows: Vec<Row>,
    /// The row the keyboard is on and Enter runs: a row of the deepest popup that is open, which is
    /// `rows` itself while no submenu is open. It is always an enabled row when there is one, and
    /// points at the first of them when the menu opens.
    index: usize,
    /// The row of `rows` whose submenu is open, if any: one level, which is all the registry has.
    submenu: Option<usize>,
    /// Where the popup's top-left corner sits: the pointer, or the title a bar menu hangs under.
    at: Point<Pixels>,
    /// How wide to draw it, from the longest row.
    width: f32,
}

/// The widest row of a menu or of any submenu it holds: every popup of one menu is drawn the same
/// width, which is what keeps a submenu from clipping its own labels.
fn widest(rows: &[Row]) -> f32 {
    rows.iter()
        .filter_map(|row| match row {
            Row::Command { title, accelerator, .. } => Some(
                title.chars().count() as f32 * ADVANCE
                    + accelerator
                        .as_ref()
                        .map(|text| text.chars().count() as f32 * ADVANCE + PAD_X)
                        .unwrap_or_default(),
            ),
            Row::Submenu { title, rows } => Some((title.chars().count() as f32 * ADVANCE + SUBMENU + PAD_X).max(widest(rows))),
            Row::Separator => None,
        })
        .fold(0.0_f32, f32::max)
}

impl Menu {
    pub(crate) fn new(target: Target, rows: Vec<Row>, at: Point<Pixels>) -> Self {
        let index = rows.iter().position(Row::enabled_item).unwrap_or(0);
        let width = widest(&rows);
        Self {
            target,
            rows,
            index,
            submenu: None,
            at,
            width: (width + CHECK + PAD_X * 2.0 + ITEM_MARGIN * 2.0 + 2.0).clamp(MIN_WIDTH, MAX_WIDTH),
        }
    }

    /// The rows of the popup that has the keyboard: the open submenu's, else the menu's own.
    fn active_rows(&self) -> &[Row] {
        match self.submenu.and_then(|row| self.rows.get(row)) {
            Some(Row::Submenu { rows, .. }) => rows,
            _ => &self.rows,
        }
    }

    /// The height the rows come to, for keeping the popup inside the window.
    pub(crate) fn height(&self) -> f32 {
        let rows: f32 = self.rows.iter().map(Row::height).sum();
        rows + PAD * 2.0 + 2.0
    }

    pub(crate) fn width(&self) -> f32 {
        self.width
    }

    /// Where the popup's top-left corner goes, once it has been kept inside the window.
    pub(crate) fn at(&self) -> Point<Pixels> {
        self.at
    }

    pub(crate) fn target(&self) -> Target {
        self.target
    }

    pub(crate) fn place(&mut self, at: Point<Pixels>) {
        self.at = at;
    }

    /// Whether a row of the popup is the one Enter would run, which is the one drawn highlighted.
    fn highlighted(&self, position: usize, submenu: bool) -> bool {
        submenu == self.submenu.is_some()
            && position == self.index
            && self.active_rows().get(position).is_some_and(Row::enabled_item)
    }

    /// The command id Up/Down left highlighted, if the row can run and is not a submenu.
    fn selected(&self) -> Option<&'static str> {
        match self.active_rows().get(self.index) {
            Some(Row::Command { id, enabled: true, .. }) => Some(id),
            _ => None,
        }
    }

    /// Whether the highlighted row opens a submenu rather than running a command.
    fn selected_is_submenu(&self) -> bool {
        matches!(self.active_rows().get(self.index), Some(Row::Submenu { .. }))
    }

    /// Moves the highlight one enabled row on, wrapping at either end the way VS Code's menus do, and
    /// stepping over separators and greyed rows.
    fn step(&mut self, forward: bool) {
        let deeper = self.submenu.is_some();
        let count = self.active_rows().len();
        if count == 0 {
            return;
        }
        let mut at = self.index;
        for _ in 0..count {
            at = if forward { (at + 1) % count } else { (at + count - 1) % count };
            if self.active_rows()[at].enabled_item() {
                self.index = at;
                return;
            }
        }
        // Nothing enabled at this level: a submenu that is open with nothing to run closes.
        if deeper {
            self.close_submenu();
        }
    }

    fn open_submenu(&mut self) -> bool {
        if self.submenu.is_some() {
            return false;
        }
        match self.rows.get(self.index) {
            Some(Row::Submenu { rows, .. }) if !rows.is_empty() => {
                self.submenu = Some(self.index);
                self.index = rows.iter().position(Row::enabled_item).unwrap_or(0);
                true
            }
            _ => false,
        }
    }

    fn close_submenu(&mut self) {
        if let Some(parent) = self.submenu.take() {
            self.index = parent;
        }
    }

    /// What the page reads as `globalThis.__rscodeMenu`: the surface, the buffer, the rows in drawing
    /// order (a separator as `{"separator":true}`) and the label Enter would run.
    fn describe(&self) -> String {
        let selected = match self.active_rows().get(self.index) {
            Some(Row::Command { title, enabled: true, .. }) | Some(Row::Submenu { title, .. }) => crate::json::quoted(title),
            _ => "null".to_string(),
        };
        // The open level's rows, which is the submenu's while one is open: what the keys act on and
        // what a probe reads as the popup's own list.
        let open_rows = match self.submenu.and_then(|row| self.rows.get(row)) {
            Some(Row::Submenu { rows, .. }) => describe_rows(rows).join(","),
            _ => "null".to_string(),
        };
        format!(
            "{{\"surface\":\"{}\",\"buffer\":{},\"selected\":{selected},\"open\":{},\"at\":[{},{}],\"width\":{},\"rows\":[{}],\"submenu\":[{}]}}",
            self.target.surface(),
            self.target.buffer(),
            self.submenu.map_or("null".to_string(), |row| row.to_string()),
            self.at.x.as_f32(),
            self.at.y.as_f32(),
            self.width,
            describe_rows(&self.rows).join(","),
            open_rows
        )
    }
}

/// The rows of a menu as the page reads them: what `describe` writes for the open popup and what the
/// menu bar publishes for the menus it has not opened, so a probe compares one shape with the other.
pub(crate) fn describe_rows(rows: &[Row]) -> Vec<String> {
    rows.iter()
        .map(|row| match row {
            Row::Separator => "{\"separator\":true}".to_string(),
            Row::Command { id, title, accelerator, enabled, checked } => format!(
                "{{\"id\":{},\"label\":{},\"accelerator\":{},\"enabled\":{enabled},\"checked\":{checked}}}",
                crate::json::quoted(id),
                crate::json::quoted(title),
                match accelerator {
                    Some(text) => crate::json::quoted(text),
                    None => "null".to_string(),
                }
            ),
            Row::Submenu { title, rows } => format!(
                "{{\"label\":{},\"enabled\":true,\"submenu\":true,\"rows\":[{}]}}",
                crate::json::quoted(title),
                describe_rows(rows).join(",")
            ),
        })
        .collect()
}

// The page side of the bridge. A canvas has no DOM to inspect, so the open menu is mirrored into one
// global that a probe can read; `null` is a closed menu. Written as `inline_js` for the reason `fs.rs`
// gives: the whole boundary is one `extern` block, and the spike needs no new dependency to reach the
// page.
#[wasm_bindgen(inline_js = r#"
export function rscodePublishMenu(json) { globalThis.__rscodeMenu = JSON.parse(json); }
"#)]
unsafe extern "C" {
    #[wasm_bindgen(js_name = rscodePublishMenu)]
    fn rscode_publish_menu(json: &str);
}

thread_local! {
    /// The last payload handed to the page: the render loop calls `publish` on every frame, and
    /// crossing into JavaScript is only worth it when what is on screen changed.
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
    /// Opens the menu for one surface at `at`, closing the palette: a right click is a request for a
    /// menu, and only one overlay is open at a time. The rows are the model's.
    pub(crate) fn open_menu(&mut self, target: Target, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        self.palette = None;
        let Some(id) = target.menu() else { return };
        let context = self.menu_context(target.index());
        let actions = crate::menus::menu_actions(&self.menus, id, &context);
        self.show_menu(Menu::new(target, rows(&actions, &self.keymap), at), window, cx);
    }

    /// Opens the menu bar's menu `index` under its title: the menu the bar drew as `menus()[index]`.
    pub(crate) fn open_bar_menu(&mut self, index: usize, window: &Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menubar_menus().into_iter().nth(index) else { return };
        let actions = menu.actions;
        // Only one overlay at a time, the way `open_menu` closes the palette.
        self.palette = None;
        let at = match self.menubar.bounds(index) {
            Some(bounds) => Point { x: bounds.origin.x, y: px(crate::menubar::MENU_BAR_HEIGHT) },
            None => Point { x: px(4.), y: px(crate::menubar::MENU_BAR_HEIGHT) },
        };
        self.show_menu(Menu::new(Target::Bar(index), rows(&actions, &self.keymap), at), window, cx);
    }

    /// Places a popup inside the window and makes it the open one.
    fn show_menu(&mut self, mut menu: Menu, window: &Window, cx: &mut Context<Self>) {
        // VS Code flips a menu that would leave the window to the other side of the pointer; this
        // keeps it inside the window instead, which is enough while the popup is small.
        let bounds = window.bounds().size;
        let x = menu.at().x.as_f32().min((bounds.width.as_f32() - menu.width()).max(0.0));
        let y = menu.at().y.as_f32().min((bounds.height.as_f32() - menu.height()).max(0.0));
        menu.place(Point { x: px(x), y: px(y) });
        self.menu = Some(menu);
        cx.notify();
    }

    /// The key when a bar menu is open and the bar has the focus, so Escape can hand it back.
    pub(crate) fn close_menu(&mut self, cx: &mut Context<Self>) {
        if matches!(self.menu.as_ref().map(Menu::target), Some(Target::Bar(_))) {
            self.menubar.defocus();
        }
        self.menu = None;
        cx.notify();
    }

    /// Runs one row, through the entry point its command id names.
    pub(crate) fn run_row(&mut self, id: &'static str, target: Target, cx: &mut Context<Self>) {
        self.menu = None;
        if matches!(target, Target::Bar(_)) {
            self.menubar.defocus();
        }
        self.run_menu_command(id, target.index(), cx);
        cx.notify();
    }

    /// The keys an open popup owns, the way the palette owns its own: Up and Down move, Enter runs
    /// the highlighted row, Escape closes, and nothing else reaches the editor. A bar menu adds Left
    /// and Right, which walk the bar's titles (`MenuBar`'s `focusPrevious` and `focusNext`), and Right
    /// opens a submenu where Left closes one.
    pub(crate) fn on_menu_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let target = self.menu.as_ref().map(Menu::target);
        let submenu_open = self.menu.as_ref().is_some_and(|menu| menu.submenu.is_some());
        match key {
            "escape" => self.close_menu(cx),
            "up" | "down" => {
                if let Some(menu) = self.menu.as_mut() {
                    menu.step(key == "down");
                }
                cx.notify();
            }
            "enter" => {
                let Some(menu) = self.menu.as_ref() else { return };
                // A submenu row opens rather than runs, the way VS Code's does on Enter.
                if menu.selected_is_submenu() {
                    let _ = menu;
                    if let Some(menu) = self.menu.as_mut() {
                        menu.open_submenu();
                    }
                    cx.notify();
                    return;
                }
                match menu.selected() {
                    Some(id) => self.run_row(id, target.unwrap_or(Target::Editor), cx),
                    None => self.close_menu(cx),
                }
            }
            "right" => match target {
                // A bar menu: Right walks to the next title, reopening there.
                Some(Target::Bar(index)) => self.step_bar(index, true, window, cx),
                _ => {
                    if let Some(menu) = self.menu.as_mut() {
                        menu.open_submenu();
                    }
                    cx.notify();
                }
            },
            // Left closes an open submenu first, and walks the bar otherwise.
            "left" if submenu_open => {
                if let Some(menu) = self.menu.as_mut() {
                    menu.close_submenu();
                }
                cx.notify();
            }
            "left" => {
                if let Some(Target::Bar(index)) = target {
                    self.step_bar(index, false, window, cx);
                }
            }
            _ => {}
        }
    }

    /// The popup, drawn above everything else, plus the sheet that closes it on a click anywhere
    /// else. Absolute, so it sits over the chrome and the editor without moving them.
    pub(crate) fn menu_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        publish(self.menu.as_ref());
        let menu = self.menu.as_ref()?;
        let at = menu.at();
        Some(
            div()
                .id("menu-sheet")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                // A press anywhere else dismisses the menu and does not reach what is under it, which
                // is what VS Code's menus do.
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|workbench, event: &gpui::MouseDownEvent, window, cx| {
                        // The sheet is over everything, the menu bar included, so a press in the bar's band
                        // is offered to the bar: it switches menus the way VS Code's does. A press
                        // anywhere else closes the popup and reaches nothing under it.
                        if workbench.menubar_press(event.position, window, cx) {
                            cx.stop_propagation();
                            return;
                        }
                        workbench.close_menu(cx);
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|workbench, _event: &gpui::MouseDownEvent, _window, cx| {
                        workbench.close_menu(cx);
                        cx.stop_propagation();
                    }),
                )
                .child(self.menu_level(&menu.rows, at, 0, cx))
                .children(self.submenu_level(menu, cx))
                .into_any_element(),
        )
    }

    /// The popup of one level: the rows, their own background, border and padding.
    fn menu_level(&self, rows: &[Row], at: Point<Pixels>, depth: usize, cx: &mut Context<Self>) -> AnyElement {
        let menu = self.menu.as_ref();
        let width = menu.map_or(MIN_WIDTH, Menu::width);
        let mut elements: Vec<AnyElement> = Vec::with_capacity(rows.len());
        for (position, row) in rows.iter().enumerate() {
            let highlighted = menu.is_some_and(|menu| menu.highlighted(position, depth > 0));
            elements.push(match row {
                // `.action-label.separator`: a 1px line with `margin: 5px 0` and, on Linux, no side
                // margin - so it spans the popup rather than insetting like an item.
                Row::Separator => div().h(px(1.)).my(px(4.)).bg(rgb(MENU_SEPARATOR)).into_any_element(),
                Row::Command { id, title, accelerator, enabled, checked } => {
                    self.menu_row(RowView { position, depth, title, accelerator: accelerator.as_deref(), enabled: *enabled, checked: *checked, submenu: false, highlighted, id }, cx)
                }
                Row::Submenu { title, .. } => {
                    self.menu_row(RowView { position, depth, title, accelerator: None, enabled: true, checked: false, submenu: true, highlighted, id: "" }, cx)
                }
            });
        }
        div()
            .id(("menu", depth))
            .absolute()
            .left(at.x)
            .top(at.y)
            // The popup has no drop shadow yet; the 1px theme border is what separates it.
            .w(px(width))
            .flex()
            .flex_col()
            .py(px(PAD))
            .bg(rgb(MENU_BG))
            .border_1()
            .border_color(rgb(MENU_BORDER))
            .text_color(rgb(MENU_FG))
            // The rows are the only part of the popup that acts on a press; the padding around them
            // must not let the press through to the sheet.
            .occlude()
            .children(elements)
            .into_any_element()
    }

    /// The open submenu's popup, beside the row that opened it: its first row sits level with the row
    /// that owns it, which is what `Menu`'s absolute placement of a `.monaco-submenu` does.
    fn submenu_level(&self, menu: &Menu, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(parent) = menu.submenu else { return Vec::new() };
        let Some(Row::Submenu { rows, .. }) = menu.rows.get(parent) else { return Vec::new() };
        let above: f32 = menu.rows[..parent].iter().map(Row::height).sum();
        let at = Point { x: px(menu.at().x.as_f32() + menu.width() - 1.0), y: px(menu.at().y.as_f32() + above) };
        vec![self.menu_level(rows, at, 1, cx)]
    }

    /// One row: the check slot, the label, the accelerator, and the arrow of a submenu.
    fn menu_row(&self, row: RowView<'_>, cx: &mut Context<Self>) -> AnyElement {
        let RowView { position, depth, title, accelerator, enabled, checked, submenu, highlighted, id } = row;
        // `--vscode-disabledForeground` is the foreground at 50%; the spike dims to the grey it draws
        // every other disabled label and menu row in, which is what `probe-menu.mjs` measures.
        let foreground = if enabled { MENU_FG } else { FG_GUTTER };
        let title = title.to_string();
        div()
            .id(("menu-row", depth * 4096 + position))
            .h(px(ROW))
            .mx(px(ITEM_MARGIN))
            .flex()
            .items_center()
            .rounded(px(RADIUS))
            .text_size(px(TEXT))
            .when(highlighted, |element| element.bg(rgb(MENU_SELECTED)))
            .when(enabled && !highlighted, |element| element.hover(|element| element.bg(rgb(MENU_HOVER))))
            .text_color(rgb(foreground))
            // actionWidget.css `.monaco-list-row { cursor: pointer }`: an enabled row runs its
            // command, a disabled one does nothing and keeps the arrow.
            .when(enabled, |element| element.cursor_pointer())
            // `.menu-item-check { width: 2em }`: the tick's slot, which every row reserves so the
            // labels of a menu line up.
            .child(
                div()
                    .w(px(CHECK))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_family(crate::icons::FAMILY)
                    .text_size(px(TEXT))
                    .child(if checked { crate::icons::CHECK.to_string() } else { String::new() }),
            )
            .child(div().flex_1().flex().items_center().px(px(PAD_X)).child(title.clone()))
            .child(match accelerator {
                Some(text) => div()
                    .flex_shrink_0()
                    .px(px(PAD_X))
                    .text_color(rgb(if enabled { MENU_ACCELERATOR } else { FG_GUTTER }))
                    .child(text.to_string())
                    .into_any_element(),
                None => div().into_any_element(),
            })
            .when(submenu, |element| {
                element.child(
                    div()
                        .w(px(SUBMENU))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(crate::icons::FAMILY)
                        .text_size(px(16.))
                        .child(crate::icons::CHEVRON_RIGHT.to_string()),
                )
            })
            // Every row takes the press, including a disabled one: a disabled row runs nothing and
            // leaves the menu open, which is what upstream's `MenuActionViewItem` does when its action
            // is not enabled - and it keeps the press off the dismiss sheet under the popup.
            .on_click(cx.listener(move |workbench, _event, _window, cx| {
                if submenu {
                    workbench.open_row_submenu(position, depth, cx);
                } else if enabled {
                    let target = workbench.menu.as_ref().map_or(Target::Editor, Menu::target);
                    workbench.run_row(id, target, cx);
                }
            }))
            .into_any_element()
    }

    /// A press or a Right arrow on a submenu row: its popup opens beside it. Only one level is
    /// reachable, which is all the registry has - Preferences and its two items.
    pub(crate) fn open_row_submenu(&mut self, position: usize, depth: usize, cx: &mut Context<Self>) {
        if depth > 0 {
            return;
        }
        if let Some(menu) = self.menu.as_mut() {
            menu.index = position;
            if !menu.open_submenu() {
                return;
            }
        }
        cx.notify();
    }
}

/// The workbench's side of the model: the context its rows are evaluated against, and the entry point a
/// row's command id names.
impl Workbench {
    /// The context keys a menu's rows are evaluated against: `workbench/keyboard.rs` `key_context`, cut
    /// down to the keys the port's rows name. `target` is the buffer a context menu named - a tab, an
    /// explorer row - or `None` for the menu bar, which follows the active editor.
    ///
    /// The names are the native port's, and so is the shape: `activeEditor` is a *string* upstream - the
    /// editor pane's id - which is why `activeEditor || foldersViewVisible && sideBarFocus` reads as a
    /// boolean here, and why a key the port does not set is simply absent (JavaScript's `undefined`).
    pub(crate) fn menu_context(&self, target: Option<usize>) -> contextkey::Values {
        let mut context = contextkey::Values::new();
        let index = target.unwrap_or(self.active);
        // The editor the menu names, and the one the workbench would draw.
        let named = self.is_open(index);
        let active = self.is_open(self.active);
        // editorPart.ts and editorContextKeys.ts `editorFocus`: an editor has the keyboard while no
        // overlay has taken it - the palette, the find widget and the three editors over the column
        // are the only things that take it in this spike.
        let overlay = self.palette.is_some()
            || self.find.open
            || self.settings_view.is_some()
            || self.keyboard_view.is_some()
            || self.diff.is_some()
            || self.menubar.focused();
        context.insert("editorFocus".into(), Value::Bool(active && !overlay));
        context.insert("editorTextFocus".into(), Value::Bool(active && !overlay));
        context.insert("editorIsOpen".into(), Value::Bool(named));
        if active {
            context.insert("activeEditor".into(), Value::String("workbench.editors.files.textFileEditor".into()));
        }
        if named {
            context.insert("editorHasSelection".into(), Value::Bool(self.selection.is_some_and(|selection| !selection.is_empty())));
            context.insert("canUndo".into(), Value::Bool(!self.files[index].undo.is_empty()));
            context.insert("canRedo".into(), Value::Bool(!self.files[index].redo.is_empty()));
        }
        context.insert("editorReadonly".into(), Value::Bool(false));
        // editorGroupView.ts `EditorGroupEditorsCountContext.notEqualsTo('1')`, which Close Others takes.
        context.insert("multipleEditors".into(), Value::Bool(self.tabs().len() > 1));
        // explorer_actions.rs `explorer_context`: the folders view is drawn, and the keyboard is not in
        // it - the spike's explorer rows are a list without their own focus handle.
        context.insert("foldersViewVisible".into(), Value::Bool(true));
        context.insert("sideBarFocus".into(), Value::Bool(false));
        // `saved` is the active buffer's written flag, so an untouched *resource* is the active one.
        let untouched = self.saved && index == self.active;
        context.insert("resourceIsUntouched".into(), Value::Bool(untouched));
        context.insert("dirtyWorkingCopies".into(), Value::Bool(active && !untouched));
        // word_wrap.rs `word_wrap_context`: the editor can toggle, and whether it wraps.
        context.insert("canToggleWordWrap".into(), Value::Bool(named));
        context.insert("editorWordWrap".into(), Value::Bool(named && self.config.word_wrap()));
        // viewDescriptorService.ts: the two containers of the activity bar that hold views, and the
        // Search container's own `.active` key, which the View menu's rows are gated on.
        context.insert("viewContainer.workbench.view.explorer.enabled".into(), Value::Bool(true));
        context.insert("workbench.view.search.active".into(), Value::Bool(true));
        // contextkeys.ts `WorkbenchContextKeysHandler`: a folder is open, but not as a workspace file.
        context.insert("workbenchState".into(), Value::String("folder".into()));
        context
    }

    /// Runs the command a menu row's id names, through the entry point the keystroke and the palette row
    /// already use. `target` is the buffer a context menu named, so its Close closes that tab rather
    /// than the active one; a menu bar row names no buffer and follows the active editor.
    pub(crate) fn run_menu_command(&mut self, id: &str, target: Option<usize>, cx: &mut Context<Self>) {
        let index = target.unwrap_or(self.active);
        match id {
            // fileActions.contribution.ts: the tab the menu was opened on, not the active one.
            "workbench.action.closeActiveEditor" => self.close(index, cx),
            // The two group entries `palette.rs` runs (`run_palette_command`), which have no registry
            // command of their own here.
            "workbench.action.closeOtherEditors" => self.close_others(index, cx),
            "workbench.action.closeEditorsInGroup" => self.close_all(cx),
            // The explorer's own Open, which is the entry point a click on a row takes.
            "explorer.openFile" => self.open(index, cx),
            // layoutActions.ts and quickAccess.contribution.ts.
            "workbench.view.explorer" => self.open_explorer(cx),
            "workbench.view.search" => self.open_search(cx),
            "workbench.action.gotoLine" => self.open_palette(crate::palette::Mode::GotoLine, cx),
            // toggleWordWrap.ts.
            "editor.action.toggleWordWrap" => self.toggle_word_wrap(cx),
            // `saveAll`: `Workbench::save` writes every buffer back, which is what Save All does.
            "saveAll" => self.save(cx),
            _ => match Command::named(id) {
                // The workbench's own commands: the registry's `perform` arm table.
                Some(command) if command.workbench() => self.perform(command, cx),
                // The editor's own commands: the same functions `run_editor_command` calls, which need
                // no `KeyDownEvent` (only `type` and `tab` read one, and no menu row names them).
                Some(Command::Undo) => self.undo(cx),
                Some(Command::Redo) => self.redo(cx),
                Some(Command::Cut) => self.clip(cx, true),
                Some(Command::Copy) => self.clip(cx, false),
                Some(Command::Paste) => self.paste(cx),
                Some(Command::SelectAll) => self.select_all(cx),
                // A row naming a command this build does not have runs nothing, as it would upstream
                // where the command is not registered: every row of the registry is covered above.
                _ => {}
            },
        }
    }

    /// `editor.action.toggleWordWrap`: the setting the editor reads, flipped through the same
    /// `apply_setting` the settings editor's rows use, so `settings.json` gets the change as well.
    fn toggle_word_wrap(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = crate::settings::index("editor.wordWrap") else { return };
        let value = if self.config.word_wrap() { "off" } else { "on" };
        self.apply_setting(entry, Value::String(value.to_string()), cx);
    }
}

/// One row's drawing state, gathered so the signature stays readable: where it is, what it says, and
/// whether it is the row the keyboard is on.
struct RowView<'a> {
    position: usize,
    depth: usize,
    title: &'a str,
    accelerator: Option<&'a str>,
    enabled: bool,
    checked: bool,
    submenu: bool,
    highlighted: bool,
    id: &'static str,
}

//! The menu bar: `MenuId.MenubarMainMenu` drawn across the top of the window.
//!
//! Upstream VS Code shows a menu bar inside the window on Windows and Linux - `CustomMenubarControl`
//! in `workbench/browser/parts/titlebar/menubarControl.ts` builds it from the same `MenuId`s the macOS
//! application menu is built from - so drawing it is that path, not a workaround. The native port draws
//! it the same way off macOS (`native/crates/app/src/workbench/menubar.rs`, `custom_menubar`), and this
//! module is that drawing ported to the page: one title per menu of the main menu, a popup under the
//! title a press opened, and the bar's own keys.
//!
//! Geometry is `src/vs/base/browser/ui/menu/menubar.css`:
//!
//! - the title is `.menubar-menu-title { padding: 0px 8px; border-radius: 5px }`;
//! - the title the keyboard is on gets `.menubar:not(.compact) > .menubar-menu-button:focus
//!   .menubar-menu-title`'s `outline: 1px solid var(--vscode-focusBorder)` at `outline-offset: -1px`;
//! - `.menubar { display: flex; height: 100% }`, inside the title bar's own band.
//!
//! The keys are `src/vs/base/browser/ui/menu/menubar.ts`: Left and Right walk the titles, Down and
//! Enter open the focused one, Escape leaves the bar, and Alt plus a title's mnemonic opens that menu
//! from anywhere (`registerMnemonic`). Alt+F10 is `workbench.actions.menubar.focus` from
//! `menubarControl.ts` (`primary: KeyMod.Alt | KeyCode.F10`, `when: IsWebContext`), which reaches here
//! through `keybindings.rs` like any other command.
//!
//! **The bar's height.** [`MENU_BAR_HEIGHT`] is the 26px top row the spike already had, which the bar
//! now fills instead of the "rscode-web — P0 spike" label. The shared metrics module `chrome.rs`, in
//! flight in parallel, puts the bar at 35px; this branch keeps 26 because the fifteen probes that pass
//! today measure the tab strip at y=32 and the editor at y=56, and nine more pixels of chrome move every
//! one of them. When that module lands, `MENU_BAR_HEIGHT` is the constant to take from it, together with
//! `menu.rs`'s `ROW` (24) and `SEPARATOR` (11) - and `theme::EDITOR_Y` and `theme::CHROME_HEIGHT` move
//! with the bar.

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, Bounds, Context, KeyDownEvent, MouseButton, Pixels, Point, Window, canvas, div, px, rgb};

use wasm_bindgen::prelude::*;

use crate::menu::{self, Menu, Target};
use crate::menus::{MenuAction, MenuId, MenubarMenu};
use crate::theme::*;
use crate::workbench::Workbench;

/// The band the bar occupies. See the module note: 26 to match the row it replaced, 35 from `chrome.rs`.
pub(crate) const MENU_BAR_HEIGHT: f32 = 26.0;
/// `.menubar-menu-title { padding: 0px 8px }`.
const TITLE_PADDING: f32 = 8.0;
/// `.menubar-menu-title { border-radius: 5px }`.
const TITLE_RADIUS: f32 = 5.0;
/// `.fullscreen .menubar:not(.compact) { padding: 4px 5px }`, which is the bar's only padding: the
/// spike's band is 26px, so the titles sit 4px in from the left rather than the 5px of a fullscreen
/// title bar.
const BAR_PADDING: f32 = 4.0;
/// The bar's text size: the title bar's UI font, 13px.
const TEXT: f32 = 13.0;

/// The bar's own state: whether the keyboard is on it, which title it is on, and where each title was
/// painted - `MenubarFocus`'s `title_bounds` in the native port, which is what places a popup under the
/// title the keyboard moved to.
#[derive(Default)]
pub(crate) struct Menubar {
    focused: bool,
    highlighted: usize,
    bounds: Vec<Rc<Cell<Bounds<Pixels>>>>,
}

impl Menubar {
    /// Where the title at `index` was last painted. `None` on the first frame, before the bar has
    /// drawn once.
    pub(crate) fn bounds(&self, index: usize) -> Option<Bounds<Pixels>> {
        let bounds = self.bounds.get(index)?.get();
        (bounds.size.width > px(0.)).then_some(bounds)
    }

    /// The tracker for one title's bounds: a `canvas` that records where its parent painted, the same
    /// trick `native/crates/app/src/workbench/output_view.rs` uses (`bounds_tracker`).
    pub(crate) fn tracker(&mut self, index: usize) -> Rc<Cell<Bounds<Pixels>>> {
        while self.bounds.len() <= index {
            self.bounds.push(Rc::new(Cell::new(Bounds::default())));
        }
        self.bounds[index].clone()
    }

    pub(crate) fn focused(&self) -> bool {
        self.focused
    }

    pub(crate) fn highlighted(&self) -> usize {
        self.highlighted
    }

    /// `MenuBar.focus()`: the keyboard is the bar's, on the first title - or on `index`.
    pub(crate) fn focus(&mut self, index: Option<usize>) {
        self.focused = true;
        if let Some(index) = index {
            self.highlighted = index;
        }
    }

    /// `MenuBar.setUnfocusedState()`.
    pub(crate) fn defocus(&mut self) {
        self.focused = false;
    }
}

// The page side of the bridge, `fs.rs`'s reason: a canvas has no DOM to read, so the bar publishes what
// it drew and what the model says each menu holds, into one global a probe reads.
#[wasm_bindgen(inline_js = r#"
export function rscodePublishMenubar(json) { globalThis.__rscodeMenubar = JSON.parse(json); }
"#)]
unsafe extern "C" {
    #[wasm_bindgen(js_name = rscodePublishMenubar)]
    fn rscode_publish_menubar(json: &str);
}

impl Workbench {
    /// `MenubarControl.getMenubarMenus`: the bar's titles with the rows each one opens.
    pub(crate) fn menubar_menus(&self) -> Vec<MenubarMenu> {
        let context = self.menu_context(None);
        crate::menus::menubar_menus(&self.menus, &context)
    }

    /// The bar, drawn across the top of the window above the tab strip.
    pub(crate) fn menu_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let menus = self.menubar_menus();
        let open = match self.menu.as_ref().map(Menu::target) {
            Some(Target::Bar(index)) => Some(index),
            _ => None,
        };
        let focused = self.menubar.focused();
        let mut titles: Vec<AnyElement> = Vec::with_capacity(menus.len());
        for (index, menu) in menus.iter().enumerate() {
            // `menubarControl.css`: `.open` and `:focus` titles take the selection colours, and the
            // pointer's hover does the same while the focus is not in the bar.
            let highlighted = open == Some(index) || (focused && self.menubar.highlighted() == index);
            let tracker = self.menubar.tracker(index);
            titles.push(
                div()
                    .id(("menubar-title", index))
                    .relative()
                    .h_full()
                    .px(px(TITLE_PADDING))
                    .flex()
                    .items_center()
                    .rounded(px(TITLE_RADIUS))
                    .when(highlighted, |title| title.bg(rgb(MENU_BAR_SELECTION)))
                    .when(!highlighted, |title| title.hover(|title| title.bg(rgb(MENU_BAR_SELECTION))))
                    .when(focused && highlighted, |title| {
                        title.child(
                            div()
                                .absolute()
                                .inset_0()
                                .rounded(px(TITLE_RADIUS))
                                .border_1()
                                .border_color(rgb(FOCUS_BORDER)),
                        )
                    })
                    .child(menu.title.clone())
                    .child(canvas(move |painted, _, _| tracker.set(painted), |_, _, _, _| {}).absolute().size_full())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |workbench, _event, window, cx| {
                            // The popup's dismiss sheet covers the window, so the press must not reach it.
                            cx.stop_propagation();
                            window.focus(&workbench.focus, cx);
                            workbench.menubar_title_mouse_down(index, window, cx);
                        }),
                    )
                    .on_hover(cx.listener(move |workbench, hovered: &bool, window, cx| {
                        if *hovered {
                            workbench.menubar_title_hover(index, window, cx);
                        }
                    }))
                    .into_any_element(),
            );
        }
        self.publish_menubar(&menus);
        div()
            .id("menubar")
            .h(px(MENU_BAR_HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .px(px(BAR_PADDING))
            .bg(rgb(MENU_BAR_BG))
            .text_size(px(TEXT))
            .text_color(rgb(MENU_BAR_FG))
            .children(titles)
            .into_any_element()
    }

    /// What the page reads as `globalThis.__rscodeMenubar`: whether the bar has the keyboard, which
    /// title that is, where each title was painted, the menu that is open, the context keys the rows
    /// were evaluated against, and - per menu - the rows the model answers with. A menu's rows here are
    /// the same JSON the open popup publishes as `__rscodeMenu.rows`, so a probe can hold the two side
    /// by side: the popup draws the model's rows, it does not carry a list of its own.
    fn publish_menubar(&self, menus: &[MenubarMenu]) {
        let context = self.menu_context(None);
        let open = match self.menu.as_ref().map(Menu::target) {
            Some(Target::Bar(index)) => menus.get(index).map(|menu| crate::json::quoted(&menu.title)),
            _ => None,
        };
        let titles: Vec<String> = menus
            .iter()
            .enumerate()
            .map(|(index, menu)| {
                let bounds = self.menubar.bounds(index);
                format!(
                    "{{\"label\":{},\"mnemonic\":{},\"x\":{},\"width\":{},\"open\":{}}}",
                    crate::json::quoted(&menu.title),
                    match menu.mnemonic {
                        Some(mnemonic) => crate::json::quoted(&mnemonic.to_string()),
                        None => "null".to_string(),
                    },
                    bounds.map_or(-1.0, |bounds| bounds.origin.x.as_f32()),
                    bounds.map_or(-1.0, |bounds| bounds.size.width.as_f32()),
                    open.is_some() && self.menubar.highlighted() == index
                )
            })
            .collect();
        let rows = |actions: &[MenuAction]| menu::describe_rows(&menu::rows(actions, &self.keymap)).join(",");
        let mut listed: Vec<String> = Vec::new();
        for menu in menus {
            listed.push(format!("{}:[{}]", crate::json::quoted(&menu.title), rows(&menu.actions)));
        }
        // The three context menus too, against the same context: their titles do not depend on which
        // row a popup was opened on, which is what a probe compares.
        for (name, id) in [("TabContext", MenuId::TabContext), ("ExplorerContext", MenuId::ExplorerContext), ("EditorContext", MenuId::EditorContext)] {
            let actions = crate::menus::menu_actions(&self.menus, id, &context);
            listed.push(format!("{}:[{}]", crate::json::quoted(name), rows(&actions)));
        }
        let keys: Vec<String> = context
            .iter()
            .map(|(key, value)| format!("{}:{}", crate::json::quoted(key), value.to_json()))
            .collect();
        let payload = format!(
            "{{\"focused\":{},\"highlighted\":{},\"open\":{},\"titles\":[{}],\"context\":{{{}}},\"menus\":{{{}}}}}",
            self.menubar.focused(),
            self.menubar.highlighted(),
            open.unwrap_or_else(|| "null".to_string()),
            titles.join(","),
            keys.join(","),
            listed.join(",")
        );
        rscode_publish_menubar(&payload);
    }

    /// `MenuBar.focusFirst`'s target: the keyboard goes to the bar, and a menu that was open closes -
    /// the bar's own menu reopens under the focused title on the next Down or Enter.
    pub(crate) fn focus_menubar(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        self.menubar.focus(Some(0));
        cx.notify();
    }

    /// A press on a title: the bar takes the focus and the title's menu opens. A second press on the
    /// title whose menu is already open closes it, which is what VS Code does.
    pub(crate) fn menubar_title_mouse_down(&mut self, index: usize, window: &Window, cx: &mut Context<Self>) {
        let open = matches!(self.menu.as_ref().map(Menu::target), Some(Target::Bar(open)) if open == index);
        self.menubar.focus(Some(index));
        if open {
            self.menu = None;
            cx.notify();
            return;
        }
        self.open_bar_menu(index, window, cx);
    }

    /// A press while one of the bar's menus is open: the popup's dismiss sheet covers the window, so this
    /// is what the sheet offers the bar first. A press on a title is that title's - the menu switches, or
    /// closes if the title is the one already open - and a press on the bar's empty space closes the menu
    /// the way a press outside a menu does. `false` means the press was not the bar's.
    pub(crate) fn menubar_press(&mut self, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) -> bool {
        if at.y.as_f32() >= MENU_BAR_HEIGHT {
            return false;
        }
        let count = self.menubar_menus().len();
        let hit = (0..count).find(|index| {
            self.menubar
                .bounds(*index)
                .is_some_and(|bounds| at.x >= bounds.origin.x && at.x < bounds.origin.x + bounds.size.width)
        });
        match hit {
            Some(index) => self.menubar_title_mouse_down(index, window, cx),
            None => self.close_menu(cx),
        }
        true
    }

    /// The pointer moving onto a title while one of the bar's menus is open: the menu follows it, which
    /// is what makes walking along the bar switch menus.
    pub(crate) fn menubar_title_hover(&mut self, index: usize, window: &Window, cx: &mut Context<Self>) {
        let Some(Target::Bar(open)) = self.menu.as_ref().map(Menu::target) else { return };
        if open == index || self.menubar.highlighted() == index {
            return;
        }
        self.menubar.focus(Some(index));
        self.open_bar_menu(index, window, cx);
    }

    /// Left and Right while a bar menu is open: the next or previous title, reopened there.
    pub(crate) fn step_bar(&mut self, from: usize, forward: bool, window: &Window, cx: &mut Context<Self>) {
        let count = self.menubar_menus().len();
        if count == 0 {
            return;
        }
        let next = if forward { (from + 1) % count } else { (from + count - 1) % count };
        self.menubar.focus(Some(next));
        self.open_bar_menu(next, window, cx);
    }

    /// The bar's own keys. While the bar has the focus it takes every keystroke, so nothing typed
    /// reaches the buffer - `MenuBar` holds the focus in the reference too. When it does not, it still
    /// answers Alt plus a mnemonic and F10; every other key is somebody else's and this answers `false`.
    pub(crate) fn on_menubar_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) -> bool {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        let command = modifiers.control || modifiers.platform;
        if self.menubar.focused() {
            let open = matches!(self.menu.as_ref().map(Menu::target), Some(Target::Bar(_)));
            match keystroke.key.as_str() {
                "escape" => {
                    if open {
                        self.menu = None;
                    }
                    self.menubar.defocus();
                    cx.notify();
                }
                // `MenuBar`'s Left and Right: move between the titles, and the open menu follows.
                "left" | "right" => {
                    let from = self.menubar.highlighted();
                    let count = self.menubar_menus().len();
                    if count == 0 {
                        return true;
                    }
                    let forward = keystroke.key == "right";
                    let next = if forward { (from + 1) % count } else { (from + count - 1) % count };
                    self.menubar.focus(Some(next));
                    if open {
                        self.open_bar_menu(next, window, cx);
                    } else {
                        cx.notify();
                    }
                }
                // `triggerKeys`: Enter and Down open the focused menu from the bar.
                "enter" | "down" => {
                    let index = self.menubar.highlighted();
                    self.open_bar_menu(index, window, cx);
                }
                _ => {}
            }
            return true;
        }
        // F10 focuses the menu bar on GTK, which is the Linux path the native port has too; Alt plus a
        // title's mnemonic opens that title from anywhere, which is `MenuBar`'s `registerMnemonic`.
        if keystroke.key == "f10" && !command && !modifiers.alt && !modifiers.shift {
            self.focus_menubar(cx);
            return true;
        }
        if modifiers.alt && !command {
            let key = keystroke.key.to_lowercase();
            let key = key.chars().next();
            let menus = self.menubar_menus();
            if let Some(index) = menus.iter().position(|menu: &MenubarMenu| menu.mnemonic.is_some() && menu.mnemonic == key) {
                self.menubar.focus(Some(index));
                self.open_bar_menu(index, window, cx);
                return true;
            }
        }
        false
    }
}

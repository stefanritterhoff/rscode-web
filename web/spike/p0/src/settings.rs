//! Settings: the typed entries VS Code's configuration registry would hold, the `settings.json`
//! in the open folder that holds the user's changes, and the settings editor that lists them.
//!
//! The entries are the settings the spike can actually honour, with the ids, types, defaults,
//! descriptions and scopes `native/crates/config/core-settings.json` records for them - that file
//! is the port's copy of upstream's configuration schema, so the ids below are the ones a user's
//! settings.json already holds, not names invented here. A setting the spike cannot honour is not
//! offered: `editor.wordWrap` lists `off` and `on` only, because `wordWrapColumn` and `bounded`
//! need `editor.wordWrapColumn`, and `editor.cursorBlinking` lists `blink` and `solid`, the two
//! styles this caret can draw.
//!
//! The file is the user's settings file, in the open folder: VS Code's is
//! `~/.config/Code/User/settings.json` and the folder the spike has open is the only writable
//! thing it owns, so `settings.json` at its root is the honest analogue (see `web/decisions.md`).
//! Only the settings the user changed are written, the way VS Code writes only what differs from
//! the default, and a setting changed back to its default leaves the file again.
//!
//! `fs.rs` already reads and writes files in the folder, so persistence is `crate::save_text` -
//! no second seam. What the settings editor draws is mirrored into `globalThis.__rscodeConfig`
//! for a probe, the same `inline_js` bridge `find.rs` uses, because a canvas has no DOM to read.

use std::cell::RefCell;

use gpui::prelude::*;
use gpui::{AnyElement, Context, KeyDownEvent, Window, div, px, rgb};
use wasm_bindgen::prelude::*;

use crate::json::{self, Value};
use crate::theme::*;
use crate::workbench::Workbench;

/// The name the file has in the folder, and in the explorer.
pub(crate) const FILE: &str = "settings.json";

/// `ConfigurationScope` from `src/vs/platform/configuration/common/configurationRegistry.ts`.
/// Every `editor.*` entry below is `RESOURCE` (6 in core-settings.json), and the file is the
/// user's scope - the level VS Code writes to `~/.config/Code/User/settings.json`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    Resource,
}

impl Scope {
    /// The scope as VS Code's settings editor labels it.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Scope::Resource => "Resource",
        }
    }
}

/// The type of an entry, with the bounds core-settings.json records for it: `type` plus
/// `minimum`/`maximum`, `type: boolean`, or `type: string` with an `enum`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    Number { min: i64, max: i64 },
    Bool,
    Choice(&'static [&'static str]),
}

impl Kind {
    /// The value a file asked for, held to the kind's own bounds - or `None` when the value is
    /// not of the type at all, which is a setting VS Code drops with a warning in the editor and
    /// the workbench then reads as its default.
    fn accept(self, value: &Value) -> Option<Value> {
        match self {
            Kind::Number { min, max } => {
                let number = value.as_i64()?;
                Some(Value::Number(number.clamp(min, max) as f64))
            }
            Kind::Bool => value.as_bool().map(Value::Bool),
            Kind::Choice(values) => {
                let text = value.as_str()?;
                values
                    .iter()
                    .find(|candidate| **candidate == text)
                    .map(|candidate| Value::String((*candidate).to_string()))
            }
        }
    }

}

/// A registered default, in a form that can stand in a `const` table: a `Value` holds a `String`
/// for the enum settings and `String::to_string` is not const, so the choice's default is kept as
/// the `&'static str` the kind's own list already holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Default {
    Number(f64),
    Bool(bool),
    Choice(&'static str),
}

impl Default {
    fn value(self) -> Value {
        match self {
            Default::Number(number) => Value::Number(number),
            Default::Bool(flag) => Value::Bool(flag),
            Default::Choice(text) => Value::String(text.to_string()),
        }
    }
}

/// One registered setting: what the registry holds before the user's file is read.
pub(crate) struct Entry {
    pub(crate) id: &'static str,
    pub(crate) scope: Scope,
    pub(crate) kind: Kind,
    pub(crate) default: Default,
    pub(crate) description: &'static str,
}

impl Entry {
    /// The default as the value the editor reads.
    pub(crate) fn default_value(&self) -> Value {
        self.default.value()
    }
}

/// `blink` and `solid`: the two of `editor.cursorBlinking`'s five styles this caret can draw.
const BLINKING: &[&str] = &["blink", "solid"];
/// `off` and `on`: `wordWrapColumn` and `bounded` need `editor.wordWrapColumn`, which is not
/// offered here, so the two values that stand on their own are.
const WRAP: &[&str] = &["off", "on"];
/// `editor.find.seedSearchStringFromSelection` upstream is an enum of `never`, `singleSelection`,
/// `multipleSelections` and `always`; the selection is single-valued in this editor, so the
/// answers that can differ are `never` and `always`.
const SEED: &[&str] = &["never", "always"];
/// `editor.accessibilitySupport`'s three answers, unchanged: `auto` asks the platform whether a
/// screen reader is attached, `on` optimises for one and `off` assumes there is none. A browser has
/// no detection API, so `auto` - the default - reads as `off` here (`a11y.rs` says why).
const SUPPORT: &[&str] = &["auto", "on", "off"];
/// `workbench.editor.tabSizing`'s three answers, unchanged: `fit` shrinks the strip's tabs so they
/// stay on the bar, `shrink` leaves each at its label's width, `fixed` gives them all
/// `workbench.editor.tabSizingFixedWidth`. `tabstrip.rs` is the model; the two widths are its
/// constants rather than two more entries, because neither is offered in the settings editor here.
const TAB_SIZING: &[&str] = &["fit", "shrink", "fixed"];

/// The registry, in the order the settings editor lists it. Ids, kinds, bounds, defaults and
/// descriptions are copied from `core-settings.json`, whose comments name the upstream file each
/// one comes from (`src/vs/editor/common/config/editorOptions.ts`).
pub(crate) const ENTRIES: &[Entry] = &[
    Entry {
        id: "editor.fontSize",
        scope: Scope::Resource,
        kind: Kind::Number { min: 6, max: 100 },
        default: Default::Number(12.0),
        description: "Controls the font size in pixels.",
    },
    Entry {
        id: "editor.tabSize",
        scope: Scope::Resource,
        kind: Kind::Number { min: 1, max: 100 },
        default: Default::Number(4.0),
        description: "The number of spaces a tab is equal to.",
    },
    Entry {
        id: "editor.cursorBlinking",
        scope: Scope::Resource,
        kind: Kind::Choice(BLINKING),
        default: Default::Choice("blink"),
        description: "Control the cursor animation style.",
    },
    Entry {
        id: "editor.wordWrap",
        scope: Scope::Resource,
        kind: Kind::Choice(WRAP),
        default: Default::Choice("off"),
        description: "Controls how lines should wrap.",
    },
    Entry {
        id: "editor.find.loop",
        scope: Scope::Resource,
        kind: Kind::Bool,
        default: Default::Bool(true),
        description: "Controls whether the search automatically restarts from the beginning (or the end) when no further matches can be found.",
    },
    Entry {
        id: "editor.find.seedSearchStringFromSelection",
        scope: Scope::Resource,
        kind: Kind::Choice(SEED),
        default: Default::Choice("always"),
        description: "Controls whether the search string in the Find Widget is seeded from the editor selection.",
    },
    Entry {
        id: "editor.accessibilitySupport",
        scope: Scope::Resource,
        kind: Kind::Choice(SUPPORT),
        default: Default::Choice("auto"),
        description: "Controls if the UI should run in a mode where it is optimized for screen readers.",
    },
    Entry {
        id: "workbench.editor.tabSizing",
        scope: Scope::Resource,
        kind: Kind::Choice(TAB_SIZING),
        default: Default::Choice("fit"),
        description: "Controls the behavior of editor tabs when the available space is not enough to display all of them.",
    },
];

/// The registry plus the values the user's file set. An entry whose value is not in the file
/// reads as its default - `changed` says which, so the file can be written back with only the
/// changes in it.
#[derive(Clone, PartialEq)]
pub(crate) struct Settings {
    changed: Vec<Option<Value>>,
}

impl Settings {
    /// Every entry at its default: no file, or a file that named nothing the registry knows.
    pub(crate) fn defaults() -> Self {
        Self { changed: vec![None; ENTRIES.len()] }
    }

    /// The settings a `settings.json` asks for. A value of the wrong type, a number outside its
    /// bounds negotiated down, an id the registry does not have: each is dropped the way VS Code
    /// drops it, and the rest of the file still applies.
    pub(crate) fn load(text: Option<&str>) -> Self {
        let mut settings = Self::defaults();
        let Some(root) = text.and_then(json::parse) else {
            return settings;
        };
        for (index, entry) in ENTRIES.iter().enumerate() {
            let Some(value) = root.get(entry.id) else {
                continue;
            };
            if let Some(value) = entry.kind.accept(value) {
                settings.changed[index] = (value != entry.default_value()).then_some(value);
            }
        }
        settings
    }

    /// The file's text: the entries that differ from their default, in registry order. An empty
    /// object when the user changed nothing, which is what an untouched settings.json holds.
    pub(crate) fn to_json(&self) -> String {
        let members: Vec<String> = ENTRIES
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                let value = self.changed[index].as_ref()?;
                Some(format!("    {}: {}", json::quoted(entry.id), value.to_json()))
            })
            .collect();
        if members.is_empty() {
            return "{}\n".to_string();
        }
        format!("{{\n{}\n}}\n", members.join(",\n"))
    }

    /// The value of one entry as it stands: what the file set, else the default.
    pub(crate) fn value(&self, index: usize) -> Value {
        self.changed
            .get(index)
            .and_then(Clone::clone)
            .unwrap_or_else(|| ENTRIES[index].default_value())
    }

    /// Whether the user's file names this entry at all. The settings editor marks those, the way
    /// VS Code underlines a setting that is not at its default.
    pub(crate) fn modified(&self, index: usize) -> bool {
        self.changed.get(index).is_some_and(Option::is_some)
    }

    /// Sets one entry, holding it to its kind's bounds. False when nothing changed, which is what
    /// the caller uses to decide whether there is a file to write.
    pub(crate) fn set(&mut self, index: usize, value: Value) -> bool {
        let Some(entry) = ENTRIES.get(index) else {
            return false;
        };
        let Some(value) = entry.kind.accept(&value) else {
            return false;
        };
        let wanted = (value != entry.default_value()).then_some(value);
        if self.changed[index] == wanted {
            return false;
        }
        self.changed[index] = wanted;
        true
    }

    fn at(&self, id: &str) -> usize {
        ENTRIES
            .iter()
            .position(|entry| entry.id == id)
            .unwrap_or_else(|| panic!("{id} is not a registered setting"))
    }

    fn number(&self, id: &str) -> f64 {
        self.value(self.at(id)).as_f64().unwrap_or(0.0)
    }

    fn text(&self, id: &str) -> String {
        self.value(self.at(id)).as_str().unwrap_or_default().to_string()
    }

    fn flag(&self, id: &str) -> bool {
        self.value(self.at(id)).as_bool().unwrap_or(false)
    }

    /// `editor.fontSize` - the pixel size of the editor's text.
    pub(crate) fn font_size(&self) -> f32 {
        self.number("editor.fontSize") as f32
    }

    /// The row height the font size implies. `editor.lineHeight` defaults to 0, "use the font
    /// size", and this is that derivation at the theme's own 20px for 12px (`theme::LINE_HEIGHT`
    /// over `theme::FONT_SIZE`), so the default settings draw the rows they always did.
    pub(crate) fn line_height(&self) -> f32 {
        (self.font_size() * LINE_HEIGHT / FONT_SIZE).round()
    }

    /// `editor.tabSize` - the spaces a Tab inserts.
    pub(crate) fn tab_size(&self) -> usize {
        self.number("editor.tabSize").max(1.0) as usize
    }

    /// `editor.cursorBlinking` "blink": the caret toggles every 500ms. "solid" leaves it drawn.
    pub(crate) fn blink(&self) -> bool {
        self.text("editor.cursorBlinking") == "blink"
    }

    /// `editor.wordWrap` "on".
    pub(crate) fn word_wrap(&self) -> bool {
        self.text("editor.wordWrap") == "on"
    }

    /// `editor.find.loop`: whether Enter on the last match wraps to the first.
    pub(crate) fn find_loop(&self) -> bool {
        self.flag("editor.find.loop")
    }

    /// `editor.find.seedSearchStringFromSelection` "always": whether opening the find widget
    /// takes the selection as the query.
    pub(crate) fn seed_from_selection(&self) -> bool {
        self.text("editor.find.seedSearchStringFromSelection") == "always"
    }

    /// `AccessibilityService.isScreenReaderOptimized` (`platform/accessibility/browser/
    /// accessibilityService.ts`): "on", or "auto" with a screen reader the platform detected.
    /// A browser has no such detection - upstream's `_accessibilitySupport` stays `Unknown` there -
    /// so "auto", the default, reads as off and screen reader optimised mode is something the user
    /// turns on, with `editor.action.toggleScreenReaderAccessibilityMode` or by editing this.
    pub(crate) fn screen_reader(&self) -> bool {
        self.text("editor.accessibilitySupport") == "on"
    }

    /// `workbench.editor.tabSizing` - how the tab strip spends its width (`tabstrip.rs`).
    pub(crate) fn tab_sizing(&self) -> crate::tabstrip::Sizing {
        crate::tabstrip::Sizing::parse(&self.text("workbench.editor.tabSizing"))
    }
}

/// The index of the entry an id names, `None` for an id the registry does not hold: what
/// `Settings::at` panics on, for a caller that is not a `const` table's own row.
pub(crate) fn index(id: &str) -> Option<usize> {
    ENTRIES.iter().position(|entry| entry.id == id)
}

/// The settings editor: the filter, the entry the keys act on, and whether they edit the filter
/// or the entry - Tab moves between the two, the way it moves between the find widget's inputs.
pub(crate) struct SettingsView {
    pub(crate) query: String,
    pub(crate) index: usize,
    pub(crate) list: bool,
    /// A number being typed into: Enter opened the entry, and the digits go here until the next
    /// Enter commits them. Escape closes the editor and drops them.
    pub(crate) editing: Option<String>,
}

impl SettingsView {
    fn opened() -> Self {
        Self { query: String::new(), index: 0, list: false, editing: None }
    }
}

// The page side of the bridge, written as `inline_js` for the reason `fs.rs` gives.
#[wasm_bindgen(inline_js = r#"
export function rscodePublishConfig(json) { globalThis.__rscodeConfig = JSON.parse(json); }
"#)]
unsafe extern "C" {
    #[wasm_bindgen(js_name = rscodePublishConfig)]
    fn rscode_publish_config(json: &str);
}

thread_local! {
    /// The last payload handed to the page, so a frame that changed nothing does not cross into
    /// JavaScript - the cache `find.rs` and `menu.rs` keep.
    static PUBLISHED: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Mirrors the settings, the file the spike would write for them, and the editor's own state into
/// `globalThis.__rscodeConfig`, when any of it changed since the last frame. Called from `render`
/// whether or not the editor is open, so a closed one still reports the settings in force.
pub(crate) fn publish(settings: &Settings, view: Option<&SettingsView>) {
    let values = Value::Object(
        ENTRIES
            .iter()
            .enumerate()
            .map(|(index, entry)| (entry.id.to_string(), settings.value(index)))
            .collect(),
    );
    let payload = match view {
        Some(view) => format!(
            "{{\"file\":{},\"text\":{},\"values\":{},\"open\":true,\"query\":{},\"list\":{},\"index\":{},\"editing\":{}}}",
            json::quoted(FILE),
            json::quoted(&settings.to_json()),
            values.to_json(),
            json::quoted(&view.query),
            view.list,
            view.index,
            match &view.editing {
                Some(digits) => json::quoted(digits),
                None => "null".to_string(),
            }
        ),
        None => format!(
            "{{\"file\":{},\"text\":{},\"values\":{},\"open\":false}}",
            json::quoted(FILE),
            json::quoted(&settings.to_json()),
            values.to_json()
        ),
    };
    let changed = PUBLISHED.with(|last| {
        let mut last = last.borrow_mut();
        if last.as_deref() == Some(payload.as_str()) {
            return false;
        }
        *last = Some(payload.clone());
        true
    });
    if changed {
        rscode_publish_config(&payload);
    }
}

/// The settings editor's own metrics: a title band, the filter row, the hint under it, and the
/// entries. Fixed, so where a row sits - and a probe's pixels - are known before anything is
/// measured.
const TITLE: f32 = 26.0;
const FILTER: f32 = 30.0;
const HINT: f32 = 18.0;
const ROW: f32 = 30.0;
const PAD: f32 = 12.0;
/// The text sizes: an entry's id, its description, and the small UI text of the controls.
const ID: f32 = 12.0;
const DESCRIPTION: f32 = 10.0;
const CONTROL: f32 = 11.0;
/// The filter box's width, and the height of a control.
const FILTER_WIDTH: f32 = 420.0;
const BOX: f32 = 20.0;
/// The gap between the entry's text and its control.
const GAP: f32 = 8.0;

/// How wide a row's control is: the number entry, the boolean's switch or the string's value.
fn control_width(kind: Kind) -> f32 {
    match kind {
        Kind::Number { .. } => 56.0,
        Kind::Bool => 56.0,
        Kind::Choice(_) => 72.0,
    }
}

impl Workbench {
    /// Ctrl/Cmd+comma and the palette's "Preferences: Open Settings (UI)". The settings editor
    /// takes the editor's place in the column, the way the diff view does, so the tabs, the
    /// explorer and the status bar stay where they are.
    pub(crate) fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.palette = None;
        self.menu = None;
        self.find.open = false;
        self.diff = None;
        self.keyboard_view = None;
        self.settings_view = Some(SettingsView::opened());
        cx.notify();
    }

    pub(crate) fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_view = None;
        cx.notify();
    }

    /// The entries the filter keeps: the id or the description holds the query, the way VS Code's
    /// settings search matches both. Never the value - a row must not move while it is edited.
    pub(crate) fn settings_rows(&self) -> Vec<usize> {
        let query = self
            .settings_view
            .as_ref()
            .map(|view| view.query.to_lowercase())
            .unwrap_or_default();
        ENTRIES
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                entry.id.to_lowercase().contains(&query)
                    || entry.description.to_lowercase().contains(&query)
            })
            .map(|(index, _)| index)
            .collect()
    }

    /// The registry index of the row the keys act on.
    fn settings_selected(&self) -> Option<usize> {
        let index = self.settings_view.as_ref()?.index;
        self.settings_rows().get(index).copied()
    }

    /// One keystroke while the settings editor is open. It owns the keyboard: the filter takes
    /// what is typed, Tab and Up/Down move to the entries, Enter acts on the selected one, and
    /// Escape closes - an entry opened for typing is dropped with it.
    pub(crate) fn on_settings_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        let typing = !modifiers.control && !modifiers.platform && !modifiers.alt;
        match keystroke.key.as_str() {
            "escape" => self.close_settings(cx),
            "tab" => {
                if let Some(view) = self.settings_view.as_mut() {
                    view.list = !view.list;
                }
                cx.notify();
            }
            "up" => {
                let count = self.settings_rows().len();
                if let Some(view) = self.settings_view.as_mut() {
                    view.list = true;
                    view.index = view.index.saturating_sub(1).min(count.saturating_sub(1));
                    view.editing = None;
                }
                cx.notify();
            }
            "down" => {
                let count = self.settings_rows().len();
                if let Some(view) = self.settings_view.as_mut() {
                    view.list = true;
                    if view.index + 1 < count {
                        view.index += 1;
                    }
                    view.editing = None;
                }
                cx.notify();
            }
            "enter" => self.settings_enter(cx),
            "backspace" => {
                if let Some(view) = self.settings_view.as_mut() {
                    if view.editing.is_some() {
                        if let Some(digits) = view.editing.as_mut() {
                            digits.pop();
                        }
                    } else if !view.list {
                        view.query.pop();
                        view.index = 0;
                    }
                }
                cx.notify();
            }
            "space" if typing => self.settings_type(" ", cx),
            _ => {
                if typing {
                    if let Some(text) = &keystroke.key_char {
                        let text = text.clone();
                        self.settings_type(&text, cx);
                    }
                }
            }
        }
    }

    /// One typed character: a digit into an entry being edited, anything into the filter while
    /// the filter has the keys, and nothing at all on a row that is not being edited.
    fn settings_type(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(view) = self.settings_view.as_mut() else {
            return;
        };
        if let Some(digits) = view.editing.as_mut() {
            for character in text.chars().filter(char::is_ascii_digit) {
                digits.push(character);
            }
        } else if !view.list {
            view.query.push_str(text);
            view.index = 0;
        } else if text == " " {
            // Space toggles the row it is on, the way a focused checkbox does.
            self.settings_enter(cx);
            return;
        }
        cx.notify();
    }

    /// Puts the keys on the row at `position` of the filtered list, dropping a number edit that
    /// was in progress - what a click on a row does before anything is changed.
    fn settings_select_row(&mut self, position: usize) {
        if let Some(view) = self.settings_view.as_mut() {
            view.index = position;
            view.list = true;
            view.editing = None;
        }
    }

    /// Enter: commit the digits an entry was opened for, move the keys from the filter to the
    /// entries, or act on the selected entry - a boolean flips, a string cycles, a number opens
    /// for typing.
    fn settings_enter(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.settings_view.as_ref() else {
            return;
        };
        if let Some(digits) = view.editing.clone() {
            let selected = self.settings_selected();
            if let Some(entry) = selected {
                if let Ok(number) = digits.parse::<i64>() {
                    self.apply_setting(entry, Value::Number(number as f64), cx);
                }
            }
            if let Some(view) = self.settings_view.as_mut() {
                view.editing = None;
            }
            cx.notify();
            return;
        }
        if !view.list {
            if let Some(view) = self.settings_view.as_mut() {
                view.list = true;
            }
            cx.notify();
            return;
        }
        let Some(entry) = self.settings_selected() else {
            return;
        };
        let value = self.config.value(entry);
        match ENTRIES[entry].kind {
            Kind::Bool => {
                let flipped = !value.as_bool().unwrap_or(false);
                self.apply_setting(entry, Value::Bool(flipped), cx);
            }
            Kind::Choice(values) => {
                let current = value.as_str().unwrap_or_default();
                let at = values.iter().position(|candidate| *candidate == current).unwrap_or(0);
                let next = values[(at + 1) % values.len()];
                self.apply_setting(entry, Value::String(next.to_string()), cx);
            }
            Kind::Number { .. } => {
                if let Some(view) = self.settings_view.as_mut() {
                    view.editing = Some(String::new());
                }
                cx.notify();
            }
        }
    }

    /// One entry changed: applied at once - the editor reads the same `Settings` every frame -
    /// and the file written with it, which is what makes a change survive a reload.
    pub(crate) fn apply_setting(&mut self, entry: usize, value: Value, cx: &mut Context<Self>) {
        if !self.config.set(entry, value) {
            return;
        }
        let text = self.config.to_json();
        self.save_config(FILE, text);
        cx.notify();
    }

    /// Writes a configuration file through `fs.rs`, and hands the same text to the buffer the
    /// explorer may have open for it: `persist` writes every buffer back, so a buffer left
    /// holding the file it was read with would undo this write on the next Ctrl+S.
    fn save_config(&mut self, name: &str, text: String) {
        crate::save_text(name, &text);
        if let Some(buffer) = self.files.iter_mut().find(|buffer| buffer.name == name) {
            // Through `text_mut`, so the passes cached over the document (`editor.rs`'s bracket
            // pass) see the write as the change it is.
            *buffer.text_mut() = text;
        }
    }

    /// The settings editor, drawn in the editor's column: a title, the filter, and one row per
    /// entry the filter keeps - its id, its description and its control.
    pub(crate) fn settings_editor(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let view = match self.settings_view.as_ref() {
            Some(view) => view,
            None => return div().into_any_element(),
        };
        let (query, list, index, editing) =
            (view.query.clone(), view.list, view.index, view.editing.clone());
        // The column the editor draws in, less what a row's own padding and control take.
        let width = (window.bounds().size.width.as_f32() - self.editor_x()).max(320.0);
        let rows = self.settings_rows();
        let values: Vec<Value> = (0..ENTRIES.len()).map(|entry| self.config.value(entry)).collect();
        let modified: Vec<bool> = (0..ENTRIES.len()).map(|entry| self.config.modified(entry)).collect();

        let mut drawn: Vec<AnyElement> = Vec::with_capacity(rows.len());
        for (position, entry) in rows.iter().copied().enumerate() {
            let selected = position == index.min(rows.len().saturating_sub(1));
            let meta = &ENTRIES[entry];
            let value = values[entry].clone();
            let control = self.settings_control(entry, &value, selected && editing.is_some());
            // The row is laid out from numbers rather than from the text's own width: a definite
            // width for the entry keeps the control at the row's right edge whatever the
            // description says, and the description truncates to it the way VS Code's does.
            let text_width = (width - 2.0 * PAD - control_width(meta.kind) - GAP).max(120.0);
            drawn.push(
                div()
                    .id(("setting", entry))
                    .h(px(ROW))
                    .px(px(PAD))
                    .flex()
                    .items_center()
                    .justify_between()
                    .when(selected, |element| element.bg(rgb(BG_SELECTED)))
                    // A setting the user's file names is marked where VS Code underlines it.
                    .when(modified[entry], |element| element.border_l_2())
                    .when(modified[entry], |element| element.border_color(rgb(ACCENT)))
                    .cursor_pointer()
                    .child(
                        div()
                            .w(px(text_width))
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(ID))
                                    .text_color(rgb(FG))
                                    .child(meta.id),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(DESCRIPTION))
                                    .text_color(rgb(FG_DIM))
                                    .child(format!("{} · {}", meta.scope.label(), meta.description)),
                            ),
                    )
                    // The control changes the setting; the rest of the row only selects it, which
                    // is what a click on a VS Code settings row does.
                    .child(
                        div()
                            .id(("setting-control", entry))
                            .flex_shrink_0()
                            .cursor_pointer()
                            .child(control)
                            .on_click(cx.listener(move |workbench, _event, _window, cx| {
                                cx.stop_propagation();
                                workbench.settings_select_row(position);
                                workbench.settings_enter(cx);
                            })),
                    )
                    .on_click(cx.listener(move |workbench, _event, _window, cx| {
                        workbench.settings_select_row(position);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        div()
            .id("settings")
            .flex_1()
            .overflow_hidden()
            .bg(rgb(BG))
            .text_color(rgb(FG))
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(TITLE))
                    .px(px(PAD))
                    .flex()
                    .items_center()
                    .text_size(px(DESCRIPTION))
                    .text_color(rgb(FG_DIM))
                    .child("SETTINGS"),
            )
            .child(
                div()
                    .h(px(FILTER))
                    .px(px(PAD))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .w(px(FILTER_WIDTH))
                            .h(px(BOX))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .bg(rgb(BG_PALETTE))
                            .border_1()
                            .border_color(rgb(if list { BORDER } else { ACCENT }))
                            .text_size(px(ID))
                            .text_color(rgb(if query.is_empty() { FG_DIM } else { FG }))
                            .child(if query.is_empty() {
                                "Search settings".to_string()
                            } else {
                                query.clone()
                            }),
                    ),
            )
            .child(
                div()
                    .h(px(HINT))
                    .px(px(PAD))
                    .flex()
                    .items_center()
                    .text_size(px(DESCRIPTION))
                    .text_color(rgb(FG_DIM))
                    .child("Type to filter · Tab to the entries · Enter to change · Esc to close"),
            )
            .children(drawn)
            .into_any_element()
    }

    /// The control one entry's row draws at its right edge: a number's value in a box, a
    /// boolean's checkbox, a string's current value in a box.
    fn settings_control(&self, entry: usize, value: &Value, editing: bool) -> AnyElement {
        let meta = &ENTRIES[entry];
        match meta.kind {
            // A boolean's control is a switch pill rather than a checkbox glyph: it is the same
            // shape as the other two controls, and it says which of the two states it is in -
            // VS Code's settings editor draws a checkbox, whose tick would need a second icon.
            Kind::Bool => {
                let on = value.as_bool().unwrap_or(false);
                div()
                    .flex_shrink_0()
                    .w(px(56.))
                    .h(px(BOX))
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_1()
                    .border_color(rgb(if on { ACCENT } else { BORDER }))
                    .bg(rgb(if on { ACCENT } else { BG_SIDE }))
                    .text_size(px(CONTROL))
                    .text_color(rgb(if on { 0xffffff } else { FG_DIM }))
                    .child(if on { "on" } else { "off" })
                    .into_any_element()
            }
            Kind::Number { .. } => {
                let text = self
                    .settings_view
                    .as_ref()
                    .and_then(|view| view.editing.clone())
                    .filter(|_| editing)
                    .unwrap_or_else(|| value.to_json());
                div()
                    .flex_shrink_0()
                    .w(px(56.))
                    .h(px(BOX))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgb(BG_SIDE))
                    .border_1()
                    .border_color(rgb(if editing { ACCENT } else { BORDER }))
                    .text_size(px(CONTROL))
                    .text_color(rgb(FG))
                    .child(text)
                    .into_any_element()
            }
            Kind::Choice(_) => div()
                .flex_shrink_0()
                .w(px(72.))
                .h(px(BOX))
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(BG_SIDE))
                .border_1()
                .border_color(rgb(BORDER))
                .text_size(px(CONTROL))
                .text_color(rgb(FG))
                .child(value.as_str().unwrap_or_default().to_string())
                .into_any_element(),
        }
    }

}

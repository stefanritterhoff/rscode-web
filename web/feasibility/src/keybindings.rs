//! The keybinding registry: a keystroke sequence to a command id, the defaults `keys.rs` used to
//! hold as a `match` arm each, the `keybindings.json` in the open folder that overrides them, and
//! the editor that lists what is bound.
//!
//! The command ids are upstream's, so a `keybindings.json` written for VS Code resolves here:
//! `workbench.action.files.save`, `actions.find`, `cursorLeft`, `deleteLeft`, `tab` - the same
//! ids `native/crates/app/src/keybindings/default-linux.json` carries, which is the port's copy
//! of upstream's default table. The default *keys* below are that file's, except where the spike
//! already published a different one: Ctrl/Cmd+Shift+D opens the diff view because `probe-diff`
//! drives it, so both it and upstream's `ctrl+k d` are bound.
//!
//! A command that a surface already implemented is *reached* here, never re-implemented: the
//! palette's two doors (`workbench.action.showCommands`, `workbench.action.quickOpen`) run
//! `Workbench::open_palette` with `palette.rs`'s own `Mode`, and save runs `Workbench::save`, so
//! the registry cannot drift from the code that does the work. That is also the whole recipe for
//! a new key: one `Command` variant with its upstream id, a row in `DEFAULTS` and an arm in
//! `perform` or `run_editor_command` - `keys.rs` does not change, which is what made the scrolling
//! and redo keys someone else is adding a table entry rather than a new `match` arm.
//!
//! **No `when` clauses.** Upstream resolves a keystroke against a context (`editorTextFocus`,
//! `editorReadonly`, `findWidgetVisible`...), which is what lets one key mean different things in
//! different surfaces. This registry is `when`-free: a binding is a keystroke sequence and a
//! command, and which surface *runs* it is decided by the command. [`Command::workbench`] marks
//! the commands every surface runs - save, the palette, find, the preferences editors - because
//! those are global in VS Code too; the editing commands (`cursorLeft`, `type`, `tab`) are run
//! only by the editor, which is exactly the `when: editorTextFocus` a when-free table cannot
//! spell. A search of `when` in a user's file finds nothing here that would be honoured.
//!
//! `keybindings.json` is an array of `{ "key": ..., "command": ... }`, upstream's own shape, with
//! upstream's removal form: `"command": "-workbench.action.files.save"` takes the default (or a
//! user binding) for that key away, so a removed default stops working. A user binding for a key
//! a default already claims wins, because user bindings are resolved first.

use std::cell::RefCell;

use gpui::prelude::*;
use gpui::{AnyElement, Context, KeyDownEvent, Keystroke, Window, div, px, rgb};
use wasm_bindgen::prelude::*;

use crate::json::{self, Value};
use crate::palette::Mode;
use crate::theme::*;
use crate::workbench::Workbench;

/// The name the file has in the folder, and in the explorer.
pub(crate) const FILE: &str = "keybindings.json";

/// Every command the spike can run, under the id upstream registers it with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    CursorLeft,
    CursorRight,
    CursorUp,
    CursorDown,
    CursorHome,
    CursorEnd,
    CursorLeftSelect,
    CursorRightSelect,
    CursorUpSelect,
    CursorDownSelect,
    CursorHomeSelect,
    CursorEndSelect,
    DeleteLeft,
    DeleteRight,
    /// cursorPageUp / cursorPageDown: the caret moves by page_size, the viewport two rows short,
    /// and the view follows it.
    CursorPageUp,
    CursorPageDown,
    CursorPageUpSelect,
    CursorPageDownSelect,
    /// scrollLineUp / scrollLineDown: Ctrl/Cmd+Up and Down scroll one row and leave the caret
    /// where it is (revealCursor: false, coreCommands.ts).
    ScrollLineUp,
    ScrollLineDown,
    /// cursorTop / cursorBottom: Ctrl/Cmd+Home and End put the caret on the first and last line.
    CursorTop,
    CursorBottom,
    CursorTopSelect,
    CursorBottomSelect,
    /// redo: the other half of undo, the entry point the editor menu's Redo row runs.
    Redo,
    Tab,
    Type,
    Undo,
    Copy,
    Cut,
    Paste,
    SelectAll,
    Save,
    ShowCommands,
    /// `workbench.action.quickOpen`: the same quick input with no prefix, which is the folder's
    /// files (`palette::Mode::Files`).
    ShowFiles,
    Find,
    /// `workbench.action.findInFiles`: the Search view, with the keyboard in its query box.
    FindInFiles,
    Replace,
    CompareSaved,
    CloseEditor,
    OpenSettings,
    OpenKeybindings,
    /// `editor.action.toggleScreenReaderAccessibilityMode`: flips `editor.accessibilitySupport`
    /// between `off` and `on`, which is what makes the accessible mirror (`a11y.rs`) a tab stop.
    ToggleScreenReader,
    ToggleSidebar,
    /// `workbench.actions.menubar.focus` - "Focus Application Menu" - which puts the keyboard on the
    /// menu bar (`menubar.rs`). `workbench/browser/parts/titlebar/menubarControl.ts` binds it to
    /// Alt+F10 and only on the web, which is this build.
    FocusMenuBar,
}

impl Command {
    /// The id a `keybindings.json` names it by.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Command::CursorLeft => "cursorLeft",
            Command::CursorRight => "cursorRight",
            Command::CursorUp => "cursorUp",
            Command::CursorDown => "cursorDown",
            Command::CursorHome => "cursorHome",
            Command::CursorEnd => "cursorEnd",
            Command::CursorLeftSelect => "cursorLeftSelect",
            Command::CursorRightSelect => "cursorRightSelect",
            Command::CursorUpSelect => "cursorUpSelect",
            Command::CursorDownSelect => "cursorDownSelect",
            Command::CursorHomeSelect => "cursorHomeSelect",
            Command::CursorEndSelect => "cursorEndSelect",
            Command::DeleteLeft => "deleteLeft",
            Command::DeleteRight => "deleteRight",
            Command::CursorPageUp => "cursorPageUp",
            Command::CursorPageDown => "cursorPageDown",
            Command::CursorPageUpSelect => "cursorPageUpSelect",
            Command::CursorPageDownSelect => "cursorPageDownSelect",
            Command::ScrollLineUp => "scrollLineUp",
            Command::ScrollLineDown => "scrollLineDown",
            Command::CursorTop => "cursorTop",
            Command::CursorBottom => "cursorBottom",
            Command::CursorTopSelect => "cursorTopSelect",
            Command::CursorBottomSelect => "cursorBottomSelect",
            Command::Redo => "redo",
            Command::Tab => "tab",
            Command::Type => "type",
            Command::Undo => "undo",
            Command::Copy => "editor.action.clipboardCopyAction",
            Command::Cut => "editor.action.clipboardCutAction",
            Command::Paste => "editor.action.clipboardPasteAction",
            Command::SelectAll => "editor.action.selectAll",
            Command::Save => "workbench.action.files.save",
            Command::ShowCommands => "workbench.action.showCommands",
            Command::ShowFiles => "workbench.action.quickOpen",
            Command::Find => "actions.find",
            Command::FindInFiles => "workbench.action.findInFiles",
            Command::Replace => "editor.action.startFindReplaceAction",
            Command::CompareSaved => "workbench.files.action.compareWithSaved",
            Command::CloseEditor => "workbench.action.closeActiveEditor",
            Command::OpenSettings => "workbench.action.openSettings",
            Command::OpenKeybindings => "workbench.action.openGlobalKeybindings",
            Command::ToggleScreenReader => "editor.action.toggleScreenReaderAccessibilityMode",
            // layoutActions.ts: `View: Toggle Primary Side Bar Visibility`.
            Command::ToggleSidebar => "workbench.action.toggleSidebarVisibility",
            Command::FocusMenuBar => "workbench.actions.menubar.focus",
        }
    }

    /// The command an id names, or `None` for one this build does not have - a user's binding to
    /// a command of an extension they installed, which VS Code would list and this spike ignores.
    pub(crate) fn named(id: &str) -> Option<Command> {
        let command = match id {
            "cursorLeft" => Command::CursorLeft,
            "cursorRight" => Command::CursorRight,
            "cursorUp" => Command::CursorUp,
            "cursorDown" => Command::CursorDown,
            "cursorHome" => Command::CursorHome,
            "cursorEnd" => Command::CursorEnd,
            "cursorLeftSelect" => Command::CursorLeftSelect,
            "cursorRightSelect" => Command::CursorRightSelect,
            "cursorUpSelect" => Command::CursorUpSelect,
            "cursorDownSelect" => Command::CursorDownSelect,
            "cursorHomeSelect" => Command::CursorHomeSelect,
            "cursorEndSelect" => Command::CursorEndSelect,
            "deleteLeft" => Command::DeleteLeft,
            "deleteRight" => Command::DeleteRight,
            "cursorPageUp" => Command::CursorPageUp,
            "cursorPageDown" => Command::CursorPageDown,
            "cursorPageUpSelect" => Command::CursorPageUpSelect,
            "cursorPageDownSelect" => Command::CursorPageDownSelect,
            "scrollLineUp" => Command::ScrollLineUp,
            "scrollLineDown" => Command::ScrollLineDown,
            "cursorTop" => Command::CursorTop,
            "cursorBottom" => Command::CursorBottom,
            "cursorTopSelect" => Command::CursorTopSelect,
            "cursorBottomSelect" => Command::CursorBottomSelect,
            "redo" => Command::Redo,
            "tab" => Command::Tab,
            "type" => Command::Type,
            "undo" => Command::Undo,
            "editor.action.clipboardCopyAction" => Command::Copy,
            "editor.action.clipboardCutAction" => Command::Cut,
            "editor.action.clipboardPasteAction" => Command::Paste,
            "editor.action.selectAll" => Command::SelectAll,
            "workbench.action.files.save" => Command::Save,
            "workbench.action.showCommands" => Command::ShowCommands,
            "workbench.action.quickOpen" => Command::ShowFiles,
            "actions.find" => Command::Find,
            "workbench.action.findInFiles" => Command::FindInFiles,
            "editor.action.startFindReplaceAction" => Command::Replace,
            "workbench.files.action.compareWithSaved" => Command::CompareSaved,
            "workbench.action.closeActiveEditor" => Command::CloseEditor,
            "workbench.action.openSettings" => Command::OpenSettings,
            "workbench.action.openGlobalKeybindings" => Command::OpenKeybindings,
            "editor.action.toggleScreenReaderAccessibilityMode" => Command::ToggleScreenReader,
            "workbench.action.toggleSidebarVisibility" => Command::ToggleSidebar,
            "workbench.actions.menubar.focus" => Command::FocusMenuBar,
            _ => return None,
        };
        Some(command)
    }

    /// Whether every surface runs it: the workbench commands, which `keys.rs` dispatches before a
    /// widget sees the keystroke, so a rebound save is rebound in the palette, the find widget,
    /// the menu, the diff view and the editor alike. The editing commands are the editor's own,
    /// which is the `when: editorTextFocus` this when-free table cannot spell.
    pub(crate) fn workbench(self) -> bool {
        matches!(
            self,
            Command::Save
                | Command::ShowCommands
                | Command::ShowFiles
                | Command::Find
                | Command::FindInFiles
                | Command::Replace
                | Command::CompareSaved
                | Command::CloseEditor
                | Command::OpenSettings
                | Command::OpenKeybindings
                | Command::ToggleSidebar
                | Command::ToggleScreenReader
                | Command::FocusMenuBar
        )
    }
}

/// One binding: the keystrokes it takes, in canonical form ([`canon`]), and the command.
pub(crate) struct Binding {
    pub(crate) keys: Vec<String>,
    pub(crate) command: Command,
    /// False for the defaults below, true for one the user's file added.
    pub(crate) user: bool,
}

/// The defaults, as (keystrokes, command) - a space between keystrokes of a chord, and the
/// modifiers before the key, which is the canonical form [`canon`] produces from a keystroke.
const DEFAULTS: &[(&str, Command)] = &[
    // The editor's motions, `coreCommands.ts`.
    ("left", Command::CursorLeft),
    ("right", Command::CursorRight),
    ("up", Command::CursorUp),
    ("down", Command::CursorDown),
    ("home", Command::CursorHome),
    ("end", Command::CursorEnd),
    ("shift-left", Command::CursorLeftSelect),
    ("shift-right", Command::CursorRightSelect),
    ("shift-up", Command::CursorUpSelect),
    ("shift-down", Command::CursorDownSelect),
    ("shift-home", Command::CursorHomeSelect),
    ("shift-end", Command::CursorEndSelect),
    // The scrolling keys of editor/browser/coreCommands.ts: PageUp/PageDown move the caret a page
    // (Shift extends), Ctrl/Cmd with Up or Down scrolls a row without moving the caret, and
    // Ctrl/Cmd with Home or End puts the caret on the first or last line.
    ("pageup", Command::CursorPageUp),
    ("pagedown", Command::CursorPageDown),
    ("shift-pageup", Command::CursorPageUpSelect),
    ("shift-pagedown", Command::CursorPageDownSelect),
    ("ctrl-up", Command::ScrollLineUp),
    ("ctrl-down", Command::ScrollLineDown),
    ("ctrl-home", Command::CursorTop),
    ("ctrl-end", Command::CursorBottom),
    ("ctrl-shift-home", Command::CursorTopSelect),
    ("ctrl-shift-end", Command::CursorBottomSelect),
    // redo: Ctrl/Cmd+Shift+Z and Ctrl/Cmd+Y, both the entry point the editor menu's Redo row runs.
    ("ctrl-shift-z", Command::Redo),
    ("ctrl-y", Command::Redo),
    ("backspace", Command::DeleteLeft),
    ("delete", Command::DeleteRight),
    ("enter", Command::Type),
    ("space", Command::Type),
    ("tab", Command::Tab),
    ("ctrl-z", Command::Undo),
    ("ctrl-c", Command::Copy),
    ("ctrl-x", Command::Cut),
    ("ctrl-v", Command::Paste),
    ("ctrl-a", Command::SelectAll),
    // The workbench, from default-linux.json.
    ("ctrl-s", Command::Save),
    ("ctrl-shift-p", Command::ShowCommands),
    ("f1", Command::ShowCommands),
    // `workbench.action.quickOpen`: the quick input with no prefix, which lists the folder's files.
    // VS Code binds it to both Ctrl/Cmd+P and Ctrl/Cmd+E.
    ("ctrl-p", Command::ShowFiles),
    ("ctrl-e", Command::ShowFiles),
    ("ctrl-f", Command::Find),
    // `workbench.action.findInFiles`: Ctrl/Cmd+Shift+F opens the Search view (searchActionsFind.ts).
    ("ctrl-shift-f", Command::FindInFiles),
    ("ctrl-h", Command::Replace),
    ("ctrl-w", Command::CloseEditor),
    ("ctrl-b", Command::ToggleSidebar),
    ("ctrl-,", Command::OpenSettings),
    ("ctrl-k ctrl-s", Command::OpenKeybindings),
    ("ctrl-k d", Command::CompareSaved),
    // `probe-diff` has driven Ctrl/Cmd+Shift+D since the diff view landed, so it stays bound as
    // well as upstream's chord.
    ("ctrl-shift-d", Command::CompareSaved),
    // `workbench.actions.menubar.focus` on Alt+F10, the web-only binding of
    // workbench/browser/parts/titlebar/menubarControl.ts.
    ("alt-f10", Command::FocusMenuBar),
    // `editor.action.toggleScreenReaderAccessibilityMode`, bound by
    // workbench/contrib/codeEditor/browser/accessibility/accessibility.ts to Alt+Shift+F1 (and, on
    // Linux, Alt+Shift+F4, where the window manager has not taken it).
    ("alt-shift-f1", Command::ToggleScreenReader),
];

/// What one keystroke did: ran a command, started a chord, or matched nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Resolution {
    Command(Command),
    /// The first keystrokes of a chord: Ctrl+K while `ctrl-k ctrl-s` waits for its second half.
    Chord,
    Nothing,
}

/// All the bindings, resolved in order, and the keystrokes of an unfinished chord.
pub(crate) struct Keymap {
    pub(crate) bindings: Vec<Binding>,
    pending: Vec<String>,
}

impl Keymap {
    /// The defaults, with the user's `keybindings.json` resolved over them.
    pub(crate) fn load(text: Option<&str>) -> Self {
        let mut defaults: Vec<Binding> = DEFAULTS
            .iter()
            .map(|(keys, command)| Binding {
                keys: keys.split_whitespace().map(str::to_string).collect(),
                command: *command,
                user: false,
            })
            .collect();
        let mut user: Vec<Binding> = Vec::new();
        if let Some(rules) = text.and_then(json::parse) {
            for rule in rules.as_array().unwrap_or_default() {
                let Some(key) = rule.get("key").and_then(Value::as_str) else {
                    continue;
                };
                let Some(command) = rule.get("command").and_then(Value::as_str) else {
                    continue;
                };
                let keys = parse_keys(key);
                if keys.is_empty() {
                    continue;
                }
                match command.strip_prefix('-') {
                    // The removal form: the key and the command leave the table, default or user.
                    Some(removed) => match Command::named(removed) {
                        Some(command) => {
                            defaults.retain(|binding| !(binding.keys == keys && binding.command == command));
                            user.retain(|binding| !(binding.keys == keys && binding.command == command));
                        }
                        None => continue,
                    },
                    None => match Command::named(command) {
                        Some(command) => user.push(Binding { keys, command, user: true }),
                        // A command this build does not have: VS Code would list it, the spike has
                        // nothing to run, so the binding is not added at all.
                        None => continue,
                    },
                }
            }
        }
        // The user's bindings first: resolution takes the first match, so a user binding for a key
        // a default already claims wins without the default having to be removed.
        user.extend(defaults);
        Self { bindings: user, pending: Vec::new() }
    }

    /// One keystroke against the table, continuing the chord in progress. The pending keystrokes
    /// are consumed either way: a chord's second half that matches nothing is dropped, which is
    /// what VS Code does with it rather than reading it as a fresh keystroke.
    pub(crate) fn press(&mut self, keystroke: &Keystroke) -> Resolution {
        let mut pressed = std::mem::take(&mut self.pending);
        pressed.push(canon(keystroke));
        if let Some(binding) = self.bindings.iter().find(|binding| binding.keys == pressed) {
            return Resolution::Command(binding.command);
        }
        let waiting = self
            .bindings
            .iter()
            .any(|binding| binding.keys.len() > pressed.len() && binding.keys[..pressed.len()] == pressed[..]);
        if waiting {
            self.pending = pressed;
            return Resolution::Chord;
        }
        Resolution::Nothing
    }

    /// The resolved table as JSON: what the view lists and what a probe reads.
    fn describe(&self) -> String {
        let bindings: Vec<String> = self
            .bindings
            .iter()
            .map(|binding| {
                format!(
                    "{{\"keys\":{},\"key\":{},\"command\":{},\"user\":{}}}",
                    json::quoted(&binding.keys.join(" ")),
                    json::quoted(&label(&binding.keys)),
                    json::quoted(binding.command.id()),
                    binding.user
                )
            })
            .collect();
        format!("[{}]", bindings.join(","))
    }
}

/// The canonical form of a keystroke: the modifiers in a fixed order, then the key, all lower
/// case - `ctrl-shift-p`, `ctrl-,`, `shift-left`. Ctrl and Cmd are one modifier, as
/// `KeyMod.CtrlCmd` is upstream: a binding written `ctrl+s` answers a Cmd+S on a Mac too.
pub(crate) fn canon(keystroke: &Keystroke) -> String {
    let modifiers = keystroke.modifiers;
    let mut out = String::new();
    if modifiers.control || modifiers.platform {
        out.push_str("ctrl-");
    }
    if modifiers.alt {
        out.push_str("alt-");
    }
    if modifiers.shift {
        out.push_str("shift-");
    }
    out.push_str(&keystroke.key.to_lowercase());
    out
}

/// The canonical keystrokes of a user's `"key"`, or nothing when it does not parse. Modifier names
/// and spelling are upstream's (`ctrl`, `shift`, `alt`, `cmd`/`meta` for the platform key), and
/// `+` separates the modifiers from the key the way upstream's parser expects.
fn parse_keys(text: &str) -> Vec<String> {
    let mut keys = Vec::new();
    for chord in text.split_whitespace() {
        let mut modifiers: Vec<&str> = Vec::new();
        let mut key = "";
        for part in chord.split('+').filter(|part| !part.is_empty()) {
            match part.to_lowercase().as_str() {
                "ctrl" | "control" | "cmd" | "meta" | "super" | "win" | "platform" => modifiers.push("ctrl"),
                "shift" => modifiers.push("shift"),
                "alt" | "option" | "opt" => modifiers.push("alt"),
                _ => key = part,
            }
        }
        if key.is_empty() {
            // A chord that is nothing but modifiers - `ctrl+`, or a `+` key written badly - is not
            // a binding. The one key that is a `+` is written `shift+=`.
            continue;
        }
        let mut canonical = String::new();
        if modifiers.contains(&"ctrl") {
            canonical.push_str("ctrl-");
        }
        if modifiers.contains(&"alt") {
            canonical.push_str("alt-");
        }
        if modifiers.contains(&"shift") {
            canonical.push_str("shift-");
        }
        canonical.push_str(&key.to_lowercase());
        keys.push(canonical);
    }
    keys
}

/// A binding as VS Code labels it: `Ctrl+Shift+P`, `Ctrl+K Ctrl+S`.
pub(crate) fn label(keys: &[String]) -> String {
    keys.iter()
        .map(|chord| {
            let mut out = String::new();
            let mut parts = chord.split('-').peekable();
            while let Some(part) = parts.next() {
                if parts.peek().is_none() {
                    out.push_str(&key_label(part));
                } else {
                    match part {
                        "ctrl" => out.push_str("Ctrl+"),
                        "alt" => out.push_str("Alt+"),
                        "shift" => out.push_str("Shift+"),
                        // A key that is itself a `-`: nothing below the modifier order does that,
                        // but the split then saw the modifier and the key in one part.
                        other => out.push_str(&key_label(other)),
                    }
                }
            }
            out
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn key_label(key: &str) -> String {
    match key {
        "escape" => "Escape".to_string(),
        "enter" => "Enter".to_string(),
        "tab" => "Tab".to_string(),
        "space" => "Space".to_string(),
        "backspace" => "Backspace".to_string(),
        "delete" => "Delete".to_string(),
        "up" => "Up".to_string(),
        "down" => "Down".to_string(),
        "left" => "Left".to_string(),
        "right" => "Right".to_string(),
        "home" => "Home".to_string(),
        "end" => "End".to_string(),
        single if single.chars().count() == 1 => single.to_uppercase(),
        other => other.to_string(),
    }
}

/// The keybindings editor: the filter and the row the keys are on. It lists, it does not edit:
/// a change is made in `keybindings.json`, which is the file VS Code's own editor writes.
pub(crate) struct ShortcutsView {
    pub(crate) query: String,
    pub(crate) index: usize,
}

// The page side of the bridge, `inline_js` for the reason `fs.rs` gives.
#[wasm_bindgen(inline_js = r#"
export function rscodePublishKeymap(json) { globalThis.__rscodeKeymap = JSON.parse(json); }
"#)]
unsafe extern "C" {
    #[wasm_bindgen(js_name = rscodePublishKeymap)]
    fn rscode_publish_keymap(json: &str);
}

thread_local! {
    /// The last payload handed to the page, so a frame that changed nothing does not cross into
    /// JavaScript.
    static PUBLISHED: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub(crate) fn publish(keymap: &Keymap, view: Option<&ShortcutsView>) {
    let payload = match view {
        Some(view) => format!(
            "{{\"file\":{},\"open\":true,\"query\":{},\"index\":{},\"bindings\":{}}}",
            json::quoted(FILE),
            json::quoted(&view.query),
            view.index,
            keymap.describe()
        ),
        None => format!(
            "{{\"file\":{},\"open\":false,\"bindings\":{}}}",
            json::quoted(FILE),
            keymap.describe()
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
        rscode_publish_keymap(&payload);
    }
}

/// The view's metrics, fixed for the same reason the settings editor's are.
const TITLE: f32 = 26.0;
const FILTER: f32 = 30.0;
const HINT: f32 = 18.0;
const ROW: f32 = 22.0;
const PAD: f32 = 12.0;
const TEXT: f32 = 12.0;
const SMALL: f32 = 10.0;
const FILTER_WIDTH: f32 = 420.0;
const BOX: f32 = 20.0;
/// One character of the editor font at its default 12px: `advance` measures 7.2, and the chip is
/// sized before anything is laid out.
const ADVANCE: f32 = 7.2;

/// The width of the chip a binding's key label sits in.
fn chip_width(keys: &[String]) -> f32 {
    label(keys).chars().count() as f32 * ADVANCE + 12.0
}

impl Workbench {
    /// Ctrl/Cmd+K Ctrl/Cmd+S and the palette's "Preferences: Open Keyboard Shortcuts". Opening it
    /// re-reads `keybindings.json`: the file is the editor, and a user who just wrote one expects
    /// the table to answer for it without a reload.
    pub(crate) fn open_keyboard(&mut self, cx: &mut Context<Self>) {
        self.palette = None;
        self.menu = None;
        self.find.open = false;
        self.diff = None;
        self.settings_view = None;
        self.keymap = Keymap::load(crate::load_text(FILE).as_deref());
        self.keyboard_view = Some(ShortcutsView { query: String::new(), index: 0 });
        cx.notify();
    }

    pub(crate) fn close_keyboard(&mut self, cx: &mut Context<Self>) {
        self.keyboard_view = None;
        cx.notify();
    }

    /// The bindings the filter keeps: the label as VS Code writes it, or the command id.
    pub(crate) fn keyboard_rows(&self) -> Vec<usize> {
        let query = self
            .keyboard_view
            .as_ref()
            .map(|view| view.query.to_lowercase())
            .unwrap_or_default();
        self.keymap
            .bindings
            .iter()
            .enumerate()
            .filter(|(_, binding)| {
                label(&binding.keys).to_lowercase().contains(&query)
                    || binding.command.id().to_lowercase().contains(&query)
            })
            .map(|(index, _)| index)
            .collect()
    }

    /// One keystroke while the keybindings editor is open: the filter takes what is typed, Up and
    /// Down move the row, Escape closes. Nothing here rebinds - the file does.
    pub(crate) fn on_keyboard_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        let typing = !modifiers.control && !modifiers.platform && !modifiers.alt;
        match keystroke.key.as_str() {
            "escape" => self.close_keyboard(cx),
            "up" => {
                if let Some(view) = self.keyboard_view.as_mut() {
                    view.index = view.index.saturating_sub(1);
                }
                cx.notify();
            }
            "down" => {
                let count = self.keyboard_rows().len();
                if let Some(view) = self.keyboard_view.as_mut() {
                    if view.index + 1 < count {
                        view.index += 1;
                    }
                }
                cx.notify();
            }
            "backspace" => {
                if let Some(view) = self.keyboard_view.as_mut() {
                    view.query.pop();
                    view.index = 0;
                }
                cx.notify();
            }
            "space" if typing => self.keyboard_type(" ", cx),
            _ => {
                if typing {
                    if let Some(text) = &keystroke.key_char {
                        let text = text.clone();
                        self.keyboard_type(&text, cx);
                    }
                }
            }
        }
    }

    fn keyboard_type(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(view) = self.keyboard_view.as_mut() {
            view.query.push_str(text);
            view.index = 0;
        }
        cx.notify();
    }

    /// One workbench command. Every surface funnels through here: the registry names the command,
    /// this is the only place that runs it, so a rebound key runs the same code as a palette row
    /// and a menu item.
    pub(crate) fn perform(&mut self, command: Command, cx: &mut Context<Self>) {
        match command {
            // `Workbench::save` is the one entry point the key, the palette row and the menu all
            // already used, so the registry routes to it rather than to `persist` of its own.
            Command::Save => self.save(cx),
            // The quick input is `palette.rs`'s, opened the way Ctrl/Cmd+Shift+P and Ctrl/Cmd+P
            // open it: the registry names the command, the palette decides what a mode lists.
            Command::ShowCommands => self.open_palette(Mode::Commands, cx),
            Command::ShowFiles => self.open_palette(Mode::Files, cx),
            Command::Find => self.open_find(false, cx),
            // The Search view: `findInFilesCommand` opens the view and focuses its query box.
            Command::FindInFiles => self.open_search(cx),
            Command::Replace => self.open_find(true, cx),
            Command::CompareSaved => self.open_diff(cx),
            Command::CloseEditor => {
                let index = self.active;
                self.close(index, cx);
            }
            Command::OpenSettings => self.open_settings(cx),
            Command::OpenKeybindings => self.open_keyboard(cx),
            // The accessible mirror's mode, which the settings registry also holds: the command
            // is the keyboard's door to it, exactly as upstream's is.
            Command::ToggleScreenReader => self.toggle_screen_reader(cx),
            // The menu bar takes the keyboard: Alt+F10 from the registry, F10 and Alt+<letter> from the
            // bar's own handler (`menubar.rs`), all three landing on the same function.
            Command::FocusMenuBar => self.focus_menubar(cx),
            // layoutActions.ts: the same function the activity bar's own click reaches.
            Command::ToggleSidebar => self.toggle_sidebar(cx),
            // The editing commands are the editor's, and `keys.rs` runs them there.
            _ => {}
        }
    }

    /// One editing command, from the editor's own path: the motions, the deletions, Tab, the
    /// clipboard, undo and the typed character. This is what the `match` in `keys.rs` used to be,
    /// reached by looking the keystroke up in the registry instead of by naming the key.
    pub(crate) fn run_editor_command(
        &mut self,
        command: Command,
        event: &KeyDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            Command::CursorLeft => self.move_caret(cx, false, |buffer| buffer.step(false)),
            Command::CursorRight => self.move_caret(cx, false, |buffer| buffer.step(true)),
            Command::CursorUp => self.move_caret(cx, false, |buffer| buffer.move_line(false)),
            Command::CursorDown => self.move_caret(cx, false, |buffer| buffer.move_line(true)),
            Command::CursorHome => self.move_caret(cx, false, |buffer| buffer.home()),
            Command::CursorEnd => self.move_caret(cx, false, |buffer| buffer.end()),
            Command::CursorLeftSelect => self.move_caret(cx, true, |buffer| buffer.step(false)),
            Command::CursorRightSelect => self.move_caret(cx, true, |buffer| buffer.step(true)),
            Command::CursorUpSelect => self.move_caret(cx, true, |buffer| buffer.move_line(false)),
            Command::CursorDownSelect => self.move_caret(cx, true, |buffer| buffer.move_line(true)),
            Command::CursorHomeSelect => self.move_caret(cx, true, |buffer| buffer.home()),
            Command::CursorEndSelect => self.move_caret(cx, true, |buffer| buffer.end()),
            Command::DeleteLeft => self.erase(cx, |buffer| buffer.backspace()),
            Command::DeleteRight => self.erase(cx, |buffer| buffer.delete()),
            Command::Tab => {
                let text = " ".repeat(self.config.tab_size());
                self.replace(cx, &text);
            }
            Command::Type => self.type_keystroke(event, cx),
            Command::Undo => self.undo(cx),
            Command::Redo => self.redo(cx),
            Command::CursorPageUp => self.move_page(true, false, window, cx),
            Command::CursorPageDown => self.move_page(false, false, window, cx),
            Command::CursorPageUpSelect => self.move_page(true, true, window, cx),
            Command::CursorPageDownSelect => self.move_page(false, true, window, cx),
            Command::ScrollLineUp => self.scroll_line(false, window, cx),
            Command::ScrollLineDown => self.scroll_line(true, window, cx),
            Command::CursorTop => self.buffer_end(true, false, cx),
            Command::CursorBottom => self.buffer_end(false, false, cx),
            Command::CursorTopSelect => self.buffer_end(true, true, cx),
            Command::CursorBottomSelect => self.buffer_end(false, true, cx),
            Command::Copy => self.clip(cx, false),
            Command::Cut => self.clip(cx, true),
            Command::Paste => self.paste(cx),
            Command::SelectAll => self.select_all(cx),
            _ => {}
        }
    }

    /// The character a keystroke types: its own, or the whitespace the `type` command stands for -
    /// Enter's newline and Space's blank, whose `key_char` a browser does not always report.
    pub(crate) fn type_keystroke(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let text = match keystroke.key.as_str() {
            "space" => Some(" ".to_string()),
            "enter" => Some("\n".to_string()),
            _ => keystroke.key_char.clone(),
        };
        if let Some(text) = text {
            self.replace(cx, &text);
        }
    }

    /// The keybindings editor, in the editor's column: a title, the filter, and one row per
    /// resolved binding - the key on the right, the command id on the left, a user's own binding
    /// marked.
    pub(crate) fn keyboard_editor(&mut self, window: &Window) -> AnyElement {
        let Some(view) = self.keyboard_view.as_ref() else {
            return div().into_any_element();
        };
        let (query, index) = (view.query.clone(), view.index);
        // The row's two columns are sized from numbers, so the key's chip stays at the right edge
        // however long the command's id is: the chip is as wide as its label at the editor font's
        // 7.2px advance, which is the same measurement the caret uses.
        let width = (window.bounds().size.width.as_f32() - self.editor_x()).max(320.0);
        let rows = self.keyboard_rows();
        let mut drawn: Vec<AnyElement> = Vec::with_capacity(rows.len());
        for (position, binding) in rows.iter().copied().enumerate() {
            let selected = position == index.min(rows.len().saturating_sub(1));
            let meta = &self.keymap.bindings[binding];
            drawn.push(
                div()
                    .id(("binding", binding))
                    .h(px(ROW))
                    .px(px(PAD))
                    .flex()
                    .items_center()
                    .justify_between()
                    .when(selected, |element| element.bg(rgb(BG_SELECTED)))
                    .when(meta.user, |element| element.border_l_2())
                    .when(meta.user, |element| element.border_color(rgb(ACCENT)))
                    .text_size(px(TEXT))
                    .text_color(rgb(if meta.user { FG } else { FG_DIM }))
                    .child(
                        div()
                            .truncate()
                            .w(px((width - 2.0 * PAD - chip_width(&meta.keys) - 8.0).max(120.0)))
                            .child(meta.command.id()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(6.))
                            .h(px(BOX))
                            .flex()
                            .items_center()
                            .bg(rgb(BG_SIDE))
                            .border_1()
                            .border_color(rgb(BORDER))
                            .text_color(rgb(FG))
                            .child(label(&meta.keys)),
                    )
                    .into_any_element(),
            );
        }

        div()
            .id("keyboard")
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
                    .text_size(px(SMALL))
                    .text_color(rgb(FG_DIM))
                    .child("KEYBOARD SHORTCUTS"),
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
                            .border_color(rgb(ACCENT))
                            .text_size(px(TEXT))
                            .text_color(rgb(if query.is_empty() { FG_DIM } else { FG }))
                            .child(if query.is_empty() {
                                "Search keybindings".to_string()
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
                    .text_size(px(SMALL))
                    .text_color(rgb(FG_DIM))
                    .child(format!(
                        "{} · overrides in {} · Esc to close",
                        label(&["ctrl-k".to_string(), "ctrl-s".to_string()]),
                        FILE
                    )),
            )
            .children(drawn)
            .into_any_element()
    }

}

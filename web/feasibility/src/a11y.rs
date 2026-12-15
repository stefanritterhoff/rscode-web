//! The accessible mirror: what a screen reader reads where the canvas is pixels.
//!
//! One canvas has no document tree, so the editor is an empty page to assistive technology and
//! `web/status.md`'s accessibility row was the one row the spike could not earn. The answer is the
//! one real canvas applications use, and the one upstream uses: keep the pixels, and keep a second,
//! invisible copy of the document in the DOM for the accessibility tree to walk.
//!
//! Upstream's shape, which this follows file by file:
//!
//!   * `editor/browser/controller/editContext/textArea/textAreaEditContext.ts` - the editor's
//!     input element is a `<textarea role="textbox">` with `aria-multiline="true"`,
//!     `aria-roledescription="editor"`, `aria-required` and an `aria-label` that names the
//!     editor; its `value` is the text a screen reader reads and its `selectionStart`/
//!     `selectionEnd` are the caret and the selection. So the mirror here is a textarea with the
//!     same attributes, holding the buffer's text, with the selection written as real DOM state
//!     instead of painted pixels.
//!   * `editor/browser/controller/editContext/screenReaderUtils.ts` - the label. Upstream reads it
//!     from `EditorOption.ariaLabel`, whose default is "Editor content" ("editorViewAccessibleLabel"
//!     in `editor/common/config/editorOptions.ts`); the file's name is appended here, because one
//!     canvas page can hold several files and a row of tabs is not a tree to tell them apart.
//!   * `base/browser/ui/aria/aria.ts` - announcements. Two containers per kind, so a message that
//!     repeats is still read; `role="alert"` `aria-atomic="true"` for what interrupts and
//!     `aria-live="polite"` `aria-atomic="true"` for what waits. `aria.css` puts them at
//!     `left: -999em`, "to hide from window but not from screen readers".
//!   * `workbench/contrib/codeEditor/browser/accessibility/accessibility.ts` - the wording of the
//!     position announcement, `"Line {0}, Column {1}"` (`screenReader.lineColPosition`), and
//!     `ToggleScreenReaderMode`, which flips `editor.accessibilitySupport` between `on` and `off`
//!     and alerts "Screen Reader Optimized Mode enabled." (`editor/common/standaloneStrings.ts`).
//!   * `editor/contrib/find/browser/findWidget.ts` `_getAriaLabel` - the find result announcement,
//!     `"{n} of {m} found for '{query}', at {line}:{column}"` or `"No results found for '{query}'"`.
//!   * `platform/accessibility/browser/accessibilityService.ts` `isScreenReaderOptimized` -
//!     `editor.accessibilitySupport` "on", or "auto" with a detected screen reader. A browser has
//!     no detection API (`AccessibilitySupport.Unknown`), so "auto" - the default - reads as off
//!     and the mode is explicit, which is the one decision that is this port's rather than
//!     upstream's: see [`crate::settings::Settings::screen_reader`].
//!
//! Two things are deliberately not upstream:
//!
//!   * **The mirror is a mirror, not the input.** Upstream's textarea *is* the editor's keyboard
//!     and IME path. Here `gpui_web` owns that element (its own hidden `<textarea>`, the IME
//!     mirror, is what receives keys), so the accessible layer is a second textarea that the
//!     browser cannot edit: `readonly`, and out of the tab order unless screen reader optimised
//!     mode is on. With the mode off it is still in the accessibility tree - a screen reader
//!     walking the page finds the file's text and caret - but the canvas keeps every keystroke,
//!     which is what thirteen probes depend on and what a mouse user expects.
//!   * **The whole buffer, not a page.** Upstream writes `accessibilityPageSize` lines around the
//!     selection (500 by default) and trims long text at 500 characters, because its textarea is
//!     rewritten on every keystroke and Chromium stalls on thousands of characters. This mirror
//!     writes the buffer, which is what makes `value` the document: a page is a second thing to
//!     keep in step, and the buffers here are folder files, not a 40k-line source tree.
//!
//! The layer costs one `getBoundingClientRect` and two string comparisons a frame, and a write of
//! the text only when the text changed - the same "publish only what changed" the scrolling seam
//! (`editor.rs`'s `publish_scroll`) keeps.

use std::cell::RefCell;

use gpui::Context;
use wasm_bindgen::prelude::*;

use crate::find::Find;
use crate::json::{self, Value};
use crate::selection::Selection;
use crate::theme::{CHROME_HEIGHT, EDITOR_Y};
use crate::workbench::Workbench;

/// The setting `ToggleScreenReaderMode` writes, and the mirror reads: upstream's
/// `editor.accessibilitySupport` (`editor/common/config/editorOptions.ts`).
const SUPPORT: &str = "editor.accessibilitySupport";

/// `EditorOption.ariaLabel`'s default, `editorOptions.ts` `editorViewAccessibleLabel`.
const LABEL: &str = "Editor content";

// The page side of the mirror. The DOM is created here rather than in `index.html` because the
// spike's page is a start screen and a module: this is one `extern` block next to the Rust that
// feeds it, the same bridge `fs.rs`, `editor.rs` and `menu.rs` use.
#[wasm_bindgen(inline_js = r#"
const HOST = "rscode-a11y";
const TEXT = "rscode-a11y-text";
const POSITION = "rscode-a11y-position";

let built = null;

function set(element, name, value) {
  element.style.setProperty(name, value);
}

// One kind of announcement, as base/browser/ui/aria/aria.ts builds it: two containers, because a
// message that repeats has to be written somewhere the screen reader has not already read.
function announceContainers(kind) {
  return [0, 1].map(function () {
    const node = document.createElement("div");
    node.className = "rscode-a11y-region " + kind;
    if (kind === "alert") {
      node.setAttribute("role", "alert");
    } else {
      node.setAttribute("aria-live", "polite");
    }
    node.setAttribute("aria-atomic", "true");
    return node;
  });
}

// The element gpui_web focused: its hidden IME textarea, which is where the keydown listener that
// feeds the app lives. Found by shape rather than by id, because that element is the platform's.
function input() {
  const active = document.activeElement;
  if (active && active.tagName === "TEXTAREA" && active.id !== TEXT) return active;
  for (const element of document.querySelectorAll("body > textarea")) {
    if (element.id !== TEXT) return element;
  }
  return null;
}

function place(nodes) {
  const canvas = document.querySelector("canvas");
  const rect = canvas
    ? canvas.getBoundingClientRect()
    : { left: 0, top: 0, width: globalThis.innerWidth, height: globalThis.innerHeight };
  const insets = nodes.insets;
  const key = [rect.left, rect.top, rect.width, rect.height, insets.left, insets.top, insets.right, insets.bottom].join(",");
  if (nodes.placed === key) return;
  nodes.placed = key;
  set(nodes.text, "left", rect.left + insets.left + "px");
  set(nodes.text, "top", rect.top + insets.top + "px");
  set(nodes.text, "width", Math.max(1, rect.width - insets.left - insets.right) + "px");
  set(nodes.text, "height", Math.max(1, rect.height - insets.top - insets.bottom) + "px");
}

function ensure() {
  if (built) return built;

  const host = document.createElement("div");
  host.id = HOST;
  // Fixed, so it is out of the page's flow and cannot move the canvas; transparent to the
  // pointer, so every mouse event the canvas had it still gets. Not `display: none` and not
  // `visibility: hidden`: those take the subtree out of the accessibility tree, which is the one
  // place this layer has to be in.
  set(host, "position", "fixed");
  set(host, "inset", "0");
  set(host, "margin", "0");
  set(host, "padding", "0");
  set(host, "border", "0");
  set(host, "pointer-events", "none");

  // The accessible surface itself: textAreaEditContext.ts's attributes on a textarea that holds
  // the buffer's text and the caret's place in it.
  const text = document.createElement("textarea");
  text.id = TEXT;
  text.setAttribute("role", "textbox");
  text.setAttribute("aria-multiline", "true");
  text.setAttribute("aria-roledescription", "editor");
  text.setAttribute("aria-required", "false");
  text.setAttribute("aria-autocomplete", "none");
  text.setAttribute("aria-describedby", POSITION);
  text.setAttribute("spellcheck", "false");
  text.setAttribute("autocapitalize", "off");
  // A mirror, not an input: the canvas owns the text, so the browser must never edit this one.
  text.readOnly = true;
  // Out of the tab order until screen reader optimised mode asks for it: with the mode off the
  // canvas keeps the keyboard, and a Tab stop that swallowed keys would be a broken editor.
  text.tabIndex = -1;
  set(text, "position", "absolute");
  set(text, "margin", "0");
  set(text, "padding", "0");
  set(text, "border", "0");
  set(text, "resize", "none");
  set(text, "overflow", "hidden");
  set(text, "background", "transparent");
  set(text, "color", "transparent");
  set(text, "caret-color", "transparent");
  set(text, "font", "inherit");
  set(text, "white-space", "pre");
  // Opacity zero hides it from the eye and not from the accessibility tree, which still exposes
  // the value, the label and the selection.
  set(text, "opacity", "0");
  set(text, "pointer-events", "none");

  // What `aria-describedby` reads out with the label: the caret's line and column, kept in step
  // with the status bar's "Ln x, Col y".
  const position = document.createElement("div");
  position.id = POSITION;
  set(position, "position", "absolute");
  set(position, "width", "1px");
  set(position, "height", "1px");
  set(position, "overflow", "hidden");
  set(position, "clip-path", "inset(50%)");
  set(position, "white-space", "nowrap");

  // aria.css: `.monaco-aria-container { position: absolute; left: -999em; }`, "try to hide from
  // window but not from screen readers".
  const regions = document.createElement("div");
  set(regions, "position", "absolute");
  set(regions, "left", "-999em");
  set(regions, "top", "0");
  const alerts = announceContainers("alert");
  const statuses = announceContainers("status");
  for (const node of alerts) regions.appendChild(node);
  for (const node of statuses) regions.appendChild(node);

  host.appendChild(text);
  host.appendChild(position);
  host.appendChild(regions);
  document.body.appendChild(host);

  // While the mirror holds the DOM focus, the platform's hidden input is not the one receiving
  // keys: forward them to it, so a screen reader user who tabbed into the mirror still types into
  // the editor. `gpui_web` reads `KeyboardEvent.key` and the modifier flags, which a synthetic
  // event carries; Tab is left alone so the mirror can be left again.
  text.addEventListener("keydown", function (event) {
    if (text.tabIndex < 0 || event.key === "Tab") return;
    const target = input();
    if (!target) return;
    event.preventDefault();
    target.dispatchEvent(
      new KeyboardEvent("keydown", {
        key: event.key,
        code: event.code,
        ctrlKey: event.ctrlKey,
        shiftKey: event.shiftKey,
        altKey: event.altKey,
        metaKey: event.metaKey,
        repeat: event.repeat,
        bubbles: true,
        cancelable: true,
      }),
    );
  });

  built = {
    text: text,
    position: position,
    alerts: alerts,
    statuses: statuses,
    insets: { left: 0, top: 0, right: 0, bottom: 0 },
    placed: "",
    spoken: { alert: 0, status: 0 },
  };
  globalThis.addEventListener("resize", function () {
    if (built) {
      built.placed = "";
      place(built);
    }
  });
  return built;
}

// What changes between frames, as one JSON object built by a11y.rs: the label, the selection
// offsets, the line and column, whether the mode is on and whether the editor is the surface it
// describes at all. The text travels as its own argument, so no buffer of a file has to be escaped.
export function rscodeA11yUpdate(state, text) {
  const nodes = ensure();
  const next = JSON.parse(state);
  nodes.insets = next.insets;
  place(nodes);

  if (nodes.text.getAttribute("aria-label") !== next.label) {
    nodes.text.setAttribute("aria-label", next.label);
  }
  if (nodes.position.textContent !== next.position) {
    nodes.position.textContent = next.position;
  }
  // A surface that describes nothing - no tab open, or the diff view, the settings editor or the
  // keybindings editor in the editor's column - leaves the accessibility tree rather than
  // describing the wrong document.
  if (next.shown) {
    nodes.text.removeAttribute("aria-hidden");
  } else {
    nodes.text.setAttribute("aria-hidden", "true");
  }
  nodes.text.tabIndex = next.mode && next.shown ? 0 : -1;
  if (nodes.text.value !== text) {
    nodes.text.value = text;
  }
  if (nodes.text.selectionStart !== next.start || nodes.text.selectionEnd !== next.end) {
    nodes.text.setSelectionRange(next.start, next.end, next.backward ? "backward" : "forward");
  }
}

// aria.ts `alert`/`status`: the message into one container, a repeat into the other, and the
// visibility flip that makes a screen reader read a message it has already said.
export function rscodeA11yAnnounce(alert, message) {
  const nodes = ensure();
  const kind = alert === 1 ? "alert" : "status";
  const pair = alert === 1 ? nodes.alerts : nodes.statuses;
  let index = nodes.spoken[kind];
  if (pair[index].textContent === message) {
    pair[index].textContent = "";
    index = 1 - index;
  }
  const target = pair[index];
  target.textContent = message;
  target.style.visibility = "hidden";
  target.style.visibility = "visible";
  nodes.spoken[kind] = index;
}
"#)]
unsafe extern "C" {
    #[wasm_bindgen(js_name = rscodeA11yUpdate)]
    fn rscode_a11y_update(state: &str, text: &str);
    #[wasm_bindgen(js_name = rscodeA11yAnnounce)]
    fn rscode_a11y_announce(alert: u32, message: &str);
}

/// What the mirror's last frame said, so a frame that changed nothing crosses into JavaScript not
/// at all, and so a caret that moved is told apart from one that did not.
struct Last {
    state: String,
    text: String,
    /// The file the mirror last described, empty while it described none.
    name: String,
    line: usize,
    column: usize,
    /// The find widget's count label, so its announcement follows the search rather than the
    /// frame: edited only while the widget is open (`find.rs`'s `find_overlay`).
    find: String,
}

impl Last {
    const EMPTY: Last = Last {
        state: String::new(),
        text: String::new(),
        name: String::new(),
        line: 0,
        column: 0,
        find: String::new(),
    };
}

thread_local! {
    static LAST: RefCell<Last> = const { RefCell::new(Last::EMPTY) };
}

/// Announces a message the way `aria.ts` splits them: `alert` interrupts (find results, the mode
/// change), `status` waits for a pause in speech (a caret that moved, a file that came forward).
pub(crate) fn announce(alert: bool, message: &str) {
    rscode_a11y_announce(u32::from(alert), message);
}

/// The text a screen reader hears when the caret moves, word for word upstream's
/// `AnnounceCursorPosition`: `"Line {0}, Column {1}"`, 1-based.
fn position_label(line: usize, column: usize) -> String {
    format!("Line {}, Column {}", line + 1, column + 1)
}

/// The UTF-16 offset of a byte offset: `selectionStart` and `selectionEnd` count UTF-16 code
/// units, and a buffer counts bytes.
fn utf16(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while at > 0 && !text.is_char_boundary(at) {
        at -= 1;
    }
    text[..at].encode_utf16().count()
}

/// Mirrors the editor into the accessible layer, once a frame, and announces what moved.
///
/// Called from `Workbench::render` whether or not an editor is open: a closed tab, the diff view,
/// the settings editor and the keybindings editor all describe themselves as "no editor", which is
/// what takes the mirror out of the accessibility tree instead of leaving the last file's text
/// there to be read as if it were on screen.
pub(crate) fn publish(workbench: &Workbench) {
    let mode = workbench.config.screen_reader();
    let shown = workbench.has_tab()
        && workbench.is_open(workbench.active)
        && workbench.diff.is_none()
        && workbench.settings_view.is_none()
        && workbench.keyboard_view.is_none();
    let buffer = workbench.buffer();
    let (line, column) = buffer.line_column();
    let (name, value) = if shown {
        (buffer.name.clone(), buffer.text.as_str())
    } else {
        (String::new(), "")
    };
    // The selection as two offsets into the text, in the order the DOM counts them, with the
    // direction kept: `setSelectionRange` reads a backwards selection as backwards.
    let selection = match workbench.selection {
        Some(selection) if shown => selection,
        _ => Selection::new(buffer.cursor, buffer.cursor),
    };
    let (start, end) = selection.clamped(&buffer.text);
    let backward = selection.caret < selection.anchor;
    let position = position_label(line, column);
    let state = format!(
        "{{\"label\":{},\"position\":{},\"start\":{},\"end\":{},\"backward\":{},\"line\":{},\"column\":{},\"mode\":{},\"shown\":{},\"insets\":{{\"left\":{},\"top\":{},\"right\":0,\"bottom\":{}}}}}",
        json::quoted(&if shown {
            format!("{LABEL}: {name}")
        } else {
            LABEL.to_string()
        }),
        json::quoted(&position),
        utf16(&buffer.text, start),
        utf16(&buffer.text, end),
        backward,
        line,
        column,
        mode,
        shown,
        workbench.editor_x(),
        EDITOR_Y,
        // The status bar, which is what `theme::CHROME_HEIGHT` adds to the editor's own top.
        CHROME_HEIGHT - EDITOR_Y,
    );

    let changed = LAST.with(|last| {
        let mut last = last.borrow_mut();
        if last.state == state && last.text == value {
            return false;
        }
        // The announcements follow what a reader would notice, not what a frame noticed: a caret
        // that moved says where it went, and a file that came forward says which one it is. Both
        // stay quiet while the mirror describes nothing. Upstream keeps the cursor announcement
        // behind screen reader optimised mode (`AnnounceCursorPosition`'s `when` clause); it is not
        // gated here, because a live region is silent without an assistive technology listening and
        // a reader who has not found the mode still hears where the caret is.
        if shown {
            if last.name != name {
                announce(false, &format!("{name}, {position}"));
            } else if last.line != line || last.column != column {
                announce(false, &position);
            }
        }
        last.state = state.clone();
        last.text = value.to_string();
        last.name = name;
        last.line = line;
        last.column = column;
        true
    });
    if changed {
        rscode_a11y_update(&state, value);
    }
}

/// The find widget's result announcement, word for word `findWidget.ts` `_getAriaLabel`, with the
/// count label the widget draws ("3 of 12", "No results") in front of it.
///
/// Called from `find.rs`'s `find_overlay`, which already has the match count and draws it every
/// frame the widget is open; this speaks only when the count, the query or the current match moved,
/// so stepping the search is announced and a frame that redraws is not.
pub(crate) fn announce_find(find: &Find, count: usize, ranges: &[std::ops::Range<usize>], text: &str) {
    let label = find.count_label(count);
    let current = ranges.get(find.index(count));
    let state = format!(
        "{}|{}|{}|{}|{}",
        label,
        find.query,
        find.index(count),
        count,
        text.len()
    );
    let moved = LAST.with(|last| {
        let mut last = last.borrow_mut();
        if last.find == state {
            return false;
        }
        last.find = state;
        true
    });
    if !moved || find.query.is_empty() {
        return;
    }
    let Some(range) = current else {
        announce(true, &format!("No results found for '{}'", find.query));
        return;
    };
    let before = &text[..range.start];
    let line = before.matches('\n').count();
    let column = before.rsplit('\n').next().map(str::chars).map(Iterator::count).unwrap_or(0);
    announce(
        true,
        &format!("{} found for '{}', at {}:{}", label, find.query, line + 1, column + 1),
    );
}

impl Workbench {
    /// `ToggleScreenReaderMode.run` (`workbench/contrib/codeEditor/browser/accessibility/
    /// accessibility.ts`): flip `editor.accessibilitySupport` between `off` and `on`, apply it and
    /// write `settings.json` through the settings editor's own path, then say which way it went
    /// ("Screen Reader Optimized Mode enabled.", `standaloneStrings.ts`).
    ///
    /// Upstream writes user scope; the spike's user scope is the folder's `settings.json`, so the
    /// flip is a line in a file the user can read and edit, and it survives a reload.
    pub(crate) fn toggle_screen_reader(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = crate::settings::index(SUPPORT) else {
            return;
        };
        let on = !self.config.screen_reader();
        let value = Value::String(if on { "on" } else { "off" }.to_string());
        self.apply_setting(entry, value, cx);
        announce(
            true,
            if on {
                "Screen Reader Optimized Mode enabled."
            } else {
                "Screen Reader Optimized Mode disabled."
            },
        );
    }
}

//! The find widget: the query, its matches in the active buffer, which one is current, the case
//! sensitivity, the replace field, and the overlay it draws.
//!
//! [`Find`] is plain data, the way [`crate::menu::Menu`] is, and the keys it owns are
//! `Workbench::on_find_key` in `keys.rs`: the same split the palette has (`palette.rs` holds the
//! model and the overlay, `keys.rs` the keyboard), so the model can be lifted into a second
//! surface unchanged. The match list is not stored - it is computed from the buffer's text on
//! every draw and every move - so an edit in the buffer cannot leave a stale match behind.
//!
//! Every write goes through `Workbench::replace` or `Workbench::edit`, the two entry points
//! typing already uses: Replace lands the current match in the selection and calls `replace`,
//! exactly like typing over a selection, and Replace All is one `edit`, so `Buffer::revert` sees
//! one snapshot for it and Ctrl+Z undoes the whole thing in one step. There is no second edit
//! path here.
//!
//! The page cannot see a canvas, so [`publish`] mirrors the search state into
//! `globalThis.__rscodeFind` for a probe to read - the same `inline_js` bridge `fs.rs` and
//! `menu.rs` use.

use std::cell::RefCell;
use std::ops::Range;

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Window, div, px, rgb};
use wasm_bindgen::prelude::*;

use crate::selection::Selection;
use crate::theme::*;
use crate::workbench::Workbench;

/// VS Code's find widget is 13px UI text (`findWidget` styles) in 22px input rows.
const TEXT: f32 = 13.0;
const ROW: f32 = 22.0;
/// The 6px the rows sit inside, `findWidget.padding`.
const PAD: f32 = 6.0;
/// The widget's width. Fixed, so where it sits - and a probe's pixels - are known before a
/// layout pass has measured anything.
pub(crate) const WIDTH: f32 = 320.0;
/// Its place inside the editor: `editor.find` puts VS Code's widget at the editor's top right,
/// a little in from the corner.
const MARGIN: f32 = 6.0;
const RIGHT: f32 = 12.0;
/// The case toggle's box.
const TOGGLE: f32 = 20.0;

/// Which of the widget's two inputs a keystroke goes to. VS Code's find widget moves between the
/// find and the replace input with Tab, and so does this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Field {
    Query,
    Replace,
}

impl Field {
    fn name(self) -> &'static str {
        match self {
            Field::Query => "query",
            Field::Replace => "replace",
        }
    }
}

/// Every match of `query` in `text`, in buffer order, as byte ranges into `text`. An empty query
/// matches nothing: VS Code draws no highlight for an empty find input, and "match everything"
/// is not a state to fall into. A match is followed by the search resuming at its end, so
/// matches do not overlap - the same stepping VS Code's find does.
///
/// Case-insensitive matching folds both sides one `char` at a time, which keeps every offset an
/// offset of the original text: `to_lowercase` on the whole string would move them, because a
/// few characters lowercase to more than one.
pub(crate) fn matches(text: &str, query: &str, case_sensitive: bool) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    if case_sensitive {
        return text
            .match_indices(query)
            .map(|(start, found)| start..start + found.len())
            .collect();
    }
    let needle: Vec<char> = query.chars().map(fold).collect();
    let haystack: Vec<(usize, char)> = text.char_indices().map(|(at, c)| (at, fold(c))).collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at + needle.len() <= haystack.len() {
        if haystack[at..at + needle.len()]
            .iter()
            .map(|(_, character)| *character)
            .eq(needle.iter().copied())
        {
            let start = haystack[at].0;
            let end = haystack
                .get(at + needle.len())
                .map(|(at, _)| *at)
                .unwrap_or(text.len());
            found.push(start..end);
            at += needle.len();
        } else {
            at += 1;
        }
    }
    found
}

/// One character's form for a case-insensitive comparison: its lowercase when that is a single
/// character, which is every cased letter a buffer of code holds, and the character itself when
/// it is not, so the comparison never has to give up an offset.
fn fold(character: char) -> char {
    let mut lower = character.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(single), None) => single,
        _ => character,
    }
}

/// A string as a JSON literal. The query is the user's own text, so it can hold a quote or a
/// backslash, and the page parses the payload as JSON.
fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if (control as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", control as u32)),
            plain => out.push(plain),
        }
    }
    out.push('"');
    out
}

/// The find widget as data: what has been typed, which input the next keystroke goes to, whether
/// the search folds case, which match Enter is on, and where the search started from.
pub(crate) struct Find {
    /// Whether the widget is on screen. It outlives Escape, because VS Code's widget remembers the
    /// search it was closed with - Ctrl+F again opens on the query and the replace text you left -
    /// and `open` is what decides whether any of it is drawn or painted into the buffer.
    pub(crate) open: bool,
    pub(crate) query: String,
    pub(crate) replace: String,
    pub(crate) field: Field,
    /// VS Code's `matchCase`, off by default: the Aa toggle and Alt+C flip it.
    pub(crate) case_sensitive: bool,
    /// Which match Enter last landed on, 0-based and kept inside the list the buffer has now.
    pub(crate) current: usize,
    /// Whether the widget opened in replace mode (Ctrl+H) or find mode (Ctrl+F).
    pub(crate) replace_mode: bool,
    /// The buffer offset the search starts from - the selection's start, else the caret, taken
    /// when the widget opened - so a query typed afterwards lands on the first match at or after
    /// it the way VS Code's does, instead of always jumping to the top of the file.
    pub(crate) origin: usize,
}

impl Find {
    /// No widget on screen and nothing searched for yet.
    pub(crate) fn closed() -> Self {
        Self {
            open: false,
            query: String::new(),
            replace: String::new(),
            field: Field::Query,
            case_sensitive: false,
            current: 0,
            replace_mode: false,
            origin: 0,
        }
    }

    /// Every match the query has in `text` right now.
    pub(crate) fn ranges(&self, text: &str) -> Vec<Range<usize>> {
        matches(text, &self.query, self.case_sensitive)
    }

    /// Which match is current, kept inside the list as it stands: a query typed over a shrinking
    /// match list must not point past its end.
    pub(crate) fn index(&self, count: usize) -> usize {
        if count == 0 {
            0
        } else {
            self.current.min(count - 1)
        }
    }

    /// VS Code's "n of m", drawn at the right of the query row: nothing for an empty query (the
    /// widget shows no count until there is something to search for), "No results" for a query
    /// that matches nothing, and the 1-based position of the current match otherwise.
    pub(crate) fn count_label(&self, count: usize) -> String {
        if self.query.is_empty() {
            return String::new();
        }
        if count == 0 {
            return "No results".to_string();
        }
        format!("{} of {}", self.index(count) + 1, count)
    }

    /// The input a keystroke edits.
    pub(crate) fn field_mut(&mut self) -> &mut String {
        match self.field {
            Field::Query => &mut self.query,
            Field::Replace => &mut self.replace,
        }
    }

    /// What the page reads as `__rscodeFind.widget`.
    fn describe(&self, text: &str) -> String {
        let ranges = self.ranges(text);
        let count = ranges.len();
        let index = self.index(count);
        let current = ranges
            .get(index)
            .map(|range| format!("{{\"start\":{},\"end\":{}}}", range.start, range.end))
            .unwrap_or_else(|| "null".to_string());
        let listed: Vec<String> = ranges
            .iter()
            .map(|range| format!("[{},{}]", range.start, range.end))
            .collect();
        format!(
            "{{\"mode\":\"{}\",\"field\":\"{}\",\"query\":{},\"replace\":{},\"case\":{},\"index\":{index},\"count\":{count},\"current\":{current},\"matches\":[{}]}}",
            if self.replace_mode { "replace" } else { "find" },
            self.field.name(),
            json_string(&self.query),
            json_string(&self.replace),
            self.case_sensitive,
            listed.join(",")
        )
    }
}

// The page side of the bridge: a canvas has no DOM to inspect, so the search state is mirrored
// into one global that a probe can read. Written as `inline_js` for the reason `fs.rs` gives -
// the whole boundary is one `extern` block and the spike needs no new dependency.
#[wasm_bindgen(inline_js = r#"
export function rscodePublishFind(json) { globalThis.__rscodeFind = JSON.parse(json); }
"#)]
unsafe extern "C" {
    #[wasm_bindgen(js_name = rscodePublishFind)]
    fn rscode_publish_find(json: &str);
}

thread_local! {
    /// The last payload handed to the page: `render` publishes on every frame, and crossing into
    /// JavaScript is only worth it when what is on screen changed - the cache `menu.rs` keeps.
    static PUBLISHED: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Mirrors the search state into `globalThis.__rscodeFind`, when it changed since the last frame.
fn publish(payload: String) {
    let changed = PUBLISHED.with(|last| {
        let mut last = last.borrow_mut();
        if last.as_deref() == Some(payload.as_str()) {
            return false;
        }
        *last = Some(payload.clone());
        true
    });
    if changed {
        rscode_publish_find(&payload);
    }
}

/// One input line: the text typed into it, or its dim placeholder - VS Code's "Find" and
/// "Replace" hints while the inputs are empty.
fn input_line(value: &str, placeholder: &str) -> AnyElement {
    let empty = value.is_empty();
    div()
        .flex_1()
        .overflow_hidden()
        .whitespace_nowrap()
        // An `<input>` in a browser is `cursor: text` by default, which is what the widget's
        // two fields are upstream: the query and the replacement.
        .cursor_text()
        .text_size(px(TEXT))
        .text_color(rgb(if empty { FG_DIM } else { FG }))
        .child(if empty {
            placeholder.to_string()
        } else {
            value.to_string()
        })
        .into_any_element()
}

/// One action of the replace row: 13px text in a box, the size VS Code's two buttons keep.
fn action_button(
    label: &'static str,
    id: &'static str,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .flex_shrink_0()
        .h(px(18.))
        .px(px(6.))
        .flex()
        .items_center()
        .bg(rgb(BG_ACTIVE_ROW))
        .text_size(px(TEXT))
        .text_color(rgb(FG))
        .cursor_pointer()
        .hover(|element| element.bg(rgb(BG_SELECTED)))
        .child(label)
        .on_click(on_click)
        .into_any_element()
}

impl Workbench {
    /// Ctrl/Cmd F and Ctrl/Cmd H: the widget opens at the editor's top right, in find mode or in
    /// replace mode. It keeps the search it was closed with - the query, the replace text and the
    /// case flag - and only takes a query from the selection when it has none of its own, which is
    /// VS Code's `seedSearchStringFromSelection`.
    pub(crate) fn open_find(&mut self, replace: bool, cx: &mut Context<Self>) {
        self.palette = None;
        self.menu = None;
        // A selection on one line becomes the query, but a search already in the widget wins, and
        // `editor.find.seedSearchStringFromSelection` "never" turns the seeding off.
        let seed = if self.find.query.is_empty() && self.config.seed_from_selection() {
            self.selection
                .filter(|selection| !selection.is_empty())
                .map(|selection| selection.text(&self.buffer().text).to_string())
                .filter(|text| !text.contains('\n'))
        } else {
            None
        };
        // Where the search starts: the selection if there is one, so reopening the widget lands on
        // the match already selected instead of the one after it.
        let origin = self
            .selection
            .filter(|selection| !selection.is_empty())
            .map(|selection| selection.range().0)
            .unwrap_or(self.buffer().cursor);
        let find = &mut self.find;
        find.open = true;
        find.replace_mode = replace;
        find.field = Field::Query;
        find.origin = origin;
        if let Some(seed) = seed {
            find.query = seed;
        }
        self.find_land_origin(cx);
    }

    /// Escape: the widget goes off screen and the keyboard is the editor's again. The match the
    /// search landed on stays selected, which is what Escape leaves in VS Code - the caret is where
    /// the search put it, so the next key edits there. The workbench's focus handle never moved, so
    /// nothing has to be handed back.
    pub(crate) fn close_find(&mut self, cx: &mut Context<Self>) {
        self.find.open = false;
        cx.notify();
    }

    /// Every match the open widget has in the active buffer, and nothing at all while it is
    /// closed: a closed widget draws no highlight.
    pub(crate) fn find_ranges(&self) -> Vec<Range<usize>> {
        if self.find.open {
            self.find.ranges(&self.buffer().text)
        } else {
            Vec::new()
        }
    }

    /// Makes match `index` the current one: it becomes the selection, so the caret sits at its
    /// end the way a forward find leaves it, and the editor's own scroll-into-view follows the
    /// caret on the next frame.
    fn land(&mut self, index: usize, cx: &mut Context<Self>) {
        let ranges = self.find_ranges();
        let Some(range) = ranges.get(index).cloned() else {
            cx.notify();
            return;
        };
        self.find.current = index;
        self.selection = Some(Selection::new(range.start, range.end));
        self.buffer_mut().cursor = range.end;
        cx.notify();
    }

    /// Lands on the first match at or after where the search started, wrapping to the top. Typing
    /// a query lands on one as it goes, which is what VS Code's editor does while a search string
    /// is typed - so the current match is always the one the caret is on.
    pub(crate) fn find_land_origin(&mut self, cx: &mut Context<Self>) {
        if !self.find.open {
            return;
        }
        let ranges = self.find_ranges();
        if ranges.is_empty() {
            self.find.current = 0;
            cx.notify();
            return;
        }
        let origin = self.find.origin;
        let index = ranges
            .iter()
            .position(|range| range.start >= origin)
            .unwrap_or(0);
        self.land(index, cx);
    }

    /// Enter and Shift+Enter: one match on, wrapping at either end while `editor.find.loop` is on
    /// (its default, and VS Code's).
    pub(crate) fn find_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let count = self.find_ranges().len();
        if count == 0 {
            cx.notify();
            return;
        }
        let current = self.find.index(count);
        // `editor.find.loop` "off" stops at the end instead of wrapping round to the other end.
        let next = if forward {
            if !self.config.find_loop() && current + 1 >= count {
                current
            } else {
                (current + 1) % count
            }
        } else if !self.config.find_loop() && current == 0 {
            current
        } else {
            (current + count - 1) % count
        };
        self.land(next, cx);
    }

    /// The Aa toggle and Alt+C: VS Code's `matchCase`.
    pub(crate) fn toggle_case(&mut self, cx: &mut Context<Self>) {
        if !self.find.open {
            return;
        }
        self.find.case_sensitive = !self.find.case_sensitive;
        self.find_land_origin(cx);
    }

    /// The Replace button, and VS Code's `replaceOne` accelerator as this platform delivers it (Ctrl
    /// or Cmd with 1 - `keys.rs` says why the Shift is not there): the current match, through the
    /// same `Workbench::replace` that typing over a selection takes, so it is one edit and one undo
    /// step. The occurrence that takes its place comes under the widget, the way VS Code steps on
    /// after a replace.
    pub(crate) fn replace_current(&mut self, cx: &mut Context<Self>) {
        if !self.find.open || self.find.query.is_empty() {
            return;
        }
        let text = self.find.replace.clone();
        let count = self.find_ranges().len();
        if count == 0 {
            return;
        }
        let index = self.find.index(count);
        // Selecting the match first is what makes `replace` take it: the same path a keystroke
        // over a selection goes down.
        self.land(index, cx);
        self.replace(cx, &text);
        let remaining = self.find_ranges().len();
        if remaining == 0 {
            self.find.current = 0;
            self.selection = None;
            cx.notify();
        } else {
            self.land(index.min(remaining - 1), cx);
        }
    }

    /// The Replace All button and Ctrl/Cmd Alt Enter: every match, in one `edit`, so one Ctrl+Z
    /// puts the buffer back. The caret is left where the last replacement ended.
    pub(crate) fn replace_all(&mut self, cx: &mut Context<Self>) {
        if !self.find.open || self.find.query.is_empty() {
            return;
        }
        let ranges = self.find.ranges(&self.buffer().text);
        if ranges.is_empty() {
            return;
        }
        let text = self.find.replace.clone();
        self.edit(cx, move |buffer| buffer.replace_ranges(&ranges, &text));
        // Every match is gone, so nothing is current and nothing is selected any more.
        self.find.current = 0;
        self.selection = None;
        cx.notify();
    }

    /// The page's view of the editor's search state: whether the widget is open, where the caret
    /// and the selection are, and - while it is open - what the widget holds and shows.
    fn find_state(&self) -> String {
        let text = &self.buffer().text;
        let selection = self
            .selection
            .filter(|selection| !selection.is_empty())
            .map(|selection| {
                let (start, end) = selection.clamped(text);
                format!("[{start},{end}]")
            })
            .unwrap_or_else(|| "null".to_string());
        let widget = if self.find.open {
            self.find.describe(text)
        } else {
            "null".to_string()
        };
        format!(
            "{{\"open\":{},\"caret\":{},\"selection\":{selection},\"widget\":{widget}}}",
            self.find.open,
            self.buffer().cursor
        )
    }

    /// The widget, drawn at the editor's top right, or nothing while it is closed. The page is
    /// mirrored first, so a closed widget still reports the caret and the selection the search
    /// left behind.
    pub(crate) fn find_overlay(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        publish(self.find_state());
        if !self.find.open {
            return None;
        }
        let find = &self.find;
        let text = &self.buffer().text;
        let ranges = find.ranges(text);
        let count = ranges.len();
        // The count is already here for the widget's own "n of m", so the announcement a screen
        // reader hears when a search lands costs no second scan (`a11y.rs`,
        // `findWidget.ts` `_getAriaLabel`).
        crate::a11y::announce_find(find, count, &ranges, text);
        let left = (window.bounds().size.width.as_f32() - RIGHT - WIDTH).max(0.0);

        let query_row = div()
            .h(px(ROW))
            .flex()
            .items_center()
            .gap_2()
            .child(input_line(&find.query, "Find"))
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(TEXT))
                    .text_color(rgb(FG_DIM))
                    .child(find.count_label(count)),
            )
            .child(
                div()
                    .id("find-case")
                    .flex_shrink_0()
                    .w(px(TOGGLE))
                    .h(px(TOGGLE))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.))
                    .text_color(rgb(if find.case_sensitive { ACCENT } else { FG_DIM }))
                    .cursor_pointer()
                    .child("Aa")
                    .on_click(cx.listener(|workbench, _event, _window, cx| {
                        workbench.toggle_case(cx);
                    })),
            );

        let mut rows: Vec<AnyElement> = vec![query_row.into_any_element()];
        if find.replace_mode {
            rows.push(div().h(px(4.)).into_any_element());
            rows.push(
                div()
                    .h(px(ROW))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(input_line(&find.replace, "Replace"))
                    .child(action_button(
                        "Replace",
                        "find-replace",
                        cx.listener(|workbench, _event, _window, cx| {
                            workbench.replace_current(cx);
                        }),
                    ))
                    .child(action_button(
                        "Replace All",
                        "find-replace-all",
                        cx.listener(|workbench, _event, _window, cx| {
                            workbench.replace_all(cx);
                        }),
                    ))
                    .into_any_element(),
            );
        }

        Some(
            div()
                .id("find")
                .absolute()
                .left(px(left))
                .top(px(EDITOR_Y + MARGIN))
                .w(px(WIDTH))
                .bg(rgb(BG_PALETTE))
                .border_1()
                .border_color(rgb(BORDER))
                .p(px(PAD))
                .flex()
                .flex_col()
                .text_color(rgb(FG))
                // A press inside the widget belongs to the widget: it must not put the caret in
                // the buffer under it.
                .occlude()
                .children(rows)
                .into_any_element(),
        )
    }
}

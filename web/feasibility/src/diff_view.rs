//! The diff view: the active buffer against the text it was saved with, side by side.
//!
//! The comparison is the port's own engine, `native/crates/diff`, the port of
//! `editor/common/diff`'s `DefaultLinesDiffComputer`, rather than a second differ written in
//! the spike: [`Workbench::open_diff`] takes the saved text the page holds (`crate::load_text`,
//! which `index.html` updates on every write) and the buffer's current text and asks the crate
//! for its hunks (`diff::compute_diff`). The view is a snapshot of that comparison, taken when
//! it opens; Escape goes back to the editor.
//!
//! The layout follows the diff editor's default, `editorOptions.ts` `renderSideBySide`: two
//! panes, the saved text on the left and the buffer on the right, a line-number column on each,
//! and the rows aligned by the diff's own hunks, so one scroll position (`Workbench::scroll_top`)
//! moves both panes together. A hunk's lines are paired row by row; the extra lines of the
//! longer side get an empty cell on the other, which is VS Code's placeholder row - this port
//! draws it as an empty cell rather than upstream's diagonal fill. Removed lines are tinted on
//! the left and added ones on the right with the theme's diff colours (`theme.rs` `DIFF_REMOVED`
//! and `DIFF_ADDED`, the dark theme's `diffEditor.removedLineBackground` and
//! `diffEditor.insertedLineBackground` composited over the editor background, because the canvas
//! paints opaque rows). The header names both sides the way `fileCommands.ts` labels the editor
//! that "Compare with Saved" opens: `name (in file) ↔ name`.
//!
//! The panes draw plain text in `FG` rather than the syntax colours of `syntax.rs`, and the
//! hunks' intra-line ranges are not emphasised: neither is needed to read which lines differ.
//!
//! The crate's time budget is left at 0, its own switch for "no deadline": a non-zero budget
//! makes `Timeout` call `std::time::Instant::now()`, and on `wasm32-unknown-unknown` that panics
//! with "time not implemented on this platform". Without a budget the crate decides by size
//! itself - dynamic programming below 1700 lines in total, Myers above it - so a few thousand
//! lines stay quick without a clock.

use std::cell::RefCell;

use gpui::prelude::*;
use gpui::{AnyElement, Context, KeyDownEvent, Window, div, px, rgb};
use wasm_bindgen::prelude::*;

use diff::{DiffOptions, LineRangeMapping, compute_diff};

use crate::theme::*;
use crate::workbench::Workbench;

/// The 1px line between the two panes: `diffEditor.border` is unset in the dark theme, so
/// upstream leaves the editors' own borders to meet; this port draws the theme's `BORDER`.
const SPLIT: f32 = 1.0;

/// One aligned row: the line each pane draws, 0-based, and whether that cell is tinted -
/// `removed` on the left, `added` on the right. `None` is the empty cell the shorter side of a
/// hunk leaves, which is what keeps the two panes in step.
#[derive(Clone, Copy)]
pub(crate) struct Row {
    pub(crate) left: Option<usize>,
    pub(crate) right: Option<usize>,
    pub(crate) removed: bool,
    pub(crate) added: bool,
}

/// One comparison, as the view draws it: the two texts, the crate's hunks and the rows they
/// align to.
pub(crate) struct DiffView {
    /// The file both panes show, whose name is the header's.
    pub(crate) file: String,
    /// The saved text's lines, left pane.
    pub(crate) saved_lines: Vec<String>,
    /// The buffer's lines, right pane.
    pub(crate) buffer_lines: Vec<String>,
    /// What the crate returned: the rows below are aligned from it, and the page's seam
    /// publishes it so a probe can compare the two.
    pub(crate) changes: Vec<LineRangeMapping>,
    pub(crate) rows: Vec<Row>,
    /// Whether the page had a saved copy of the file to compare against: false means the two
    /// panes hold the same text and the view says so.
    pub(crate) saved: bool,
    /// Whether the crate stopped early. It cannot with no time budget; carried because the
    /// crate reports it, and a silent "no changes" would otherwise hide a cut-off run.
    pub(crate) timed_out: bool,
}

impl DiffView {
    /// `saved` is what the page holds as the file's text, `buffer` what the editor holds now.
    pub(crate) fn compute(file: &str, saved: &str, buffer: &str, saved_known: bool) -> Self {
        let saved_lines: Vec<String> = saved.split('\n').map(str::to_string).collect();
        let buffer_lines: Vec<String> = buffer.split('\n').map(str::to_string).collect();
        let options = DiffOptions {
            // Whitespace counts: `diffEditor.ignoreTrimWhitespace` defaults to true upstream,
            // but a spike that cannot show a whitespace-only edit would hide the most common
            // one, and the crate's `ignore_trim_whitespace` would.
            ignore_trim_whitespace: false,
            // No deadline: see the module comment - a non-zero one needs a clock wasm32 has not.
            max_computation_time_ms: 0,
            // Moved-line detection is a second Myers pass per unchanged region; a side-by-side
            // view of the same buffer sparsely edited does not need it, so it stays off.
            compute_moves: false,
            extend_to_subwords: false,
        };
        let diff = compute_diff(&saved_lines, &buffer_lines, options);
        let mut changes = diff.changes;
        changes.sort_by_key(|change| (change.original.start, change.modified.start));
        let rows = align(&changes, saved_lines.len(), buffer_lines.len());
        DiffView {
            file: file.to_string(),
            saved_lines,
            buffer_lines,
            changes,
            rows,
            saved: saved_known,
            timed_out: diff.hit_timeout,
        }
    }

    /// How many rows the two panes need together: the unchanged lines plus, per hunk, the
    /// longer of its two sides.
    fn height(&self) -> usize {
        self.rows.len()
    }
}

/// Lays the lines out two by two: unchanged lines pair with unchanged lines, and each hunk
/// pairs its lines in order, the shorter side padded with empty cells. `LineRange`s are
/// 1-based and half-open, which is the whole of the arithmetic here.
fn align(changes: &[LineRangeMapping], saved: usize, buffer: usize) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut saved_next = 1;
    let mut buffer_next = 1;
    for change in changes {
        let (original, modified) = (change.original, change.modified);
        // The unchanged run before the hunk. In a diff the crate verified the two sides run
        // together, but a range that jumped is clamped rather than trusted.
        while saved_next < original.start.min(saved + 1) && buffer_next < modified.start.min(buffer + 1) {
            rows.push(Row {
                left: Some(saved_next - 1),
                right: Some(buffer_next - 1),
                removed: false,
                added: false,
            });
            saved_next += 1;
            buffer_next += 1;
        }
        let count = original.len().max(modified.len());
        for step in 0..count {
            let left = (step < original.len() && saved_next + step <= saved).then(|| saved_next - 1 + step);
            let right = (step < modified.len() && buffer_next + step <= buffer).then(|| buffer_next - 1 + step);
            rows.push(Row {
                left,
                right,
                removed: left.is_some(),
                added: right.is_some(),
            });
        }
        saved_next = saved_next.max(original.end);
        buffer_next = buffer_next.max(modified.end);
    }
    while saved_next <= saved && buffer_next <= buffer {
        rows.push(Row {
            left: Some(saved_next - 1),
            right: Some(buffer_next - 1),
            removed: false,
            added: false,
        });
        saved_next += 1;
        buffer_next += 1;
    }
    // A hunk that consumed one side further than the other leaves the rest of that side
    // without a partner; it is drawn plain, because no hunk claims it.
    while saved_next <= saved {
        rows.push(Row {
            left: Some(saved_next - 1),
            right: None,
            removed: false,
            added: false,
        });
        saved_next += 1;
    }
    while buffer_next <= buffer {
        rows.push(Row {
            left: None,
            right: Some(buffer_next - 1),
            removed: false,
            added: false,
        });
        buffer_next += 1;
    }
    rows
}

// The page's seam, for the reason `fs.rs` and `menu.rs` give: the spike draws on one canvas, so
// a browser test reads the view's model from `globalThis.__rscodeDiff` - null while it is closed
// - and its pixels from a screenshot. The payload is one JSON string, hand-built below the way
// `menu.rs` builds its own, because the spike has no serde and the row text is arbitrary source.
#[wasm_bindgen(inline_js = r#"
export function rscodePublishDiff(json) { globalThis.__rscodeDiff = JSON.parse(json); }
"#)]
unsafe extern "C" {
    #[wasm_bindgen(js_name = rscodePublishDiff)]
    fn rscode_publish_diff(json: &str);
}

thread_local! {
    /// The last payload handed to the page: the render loop calls `publish` on every frame and
    /// crossing into JavaScript is only worth it when what is on screen changed.
    static PUBLISHED: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// One JSON string: the row text is arbitrary source, so quotes, backslashes and control
/// characters are escaped here rather than assumed away.
fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if (control as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", control as u32)),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// The geometry the panes are laid out with, so the page and the probe measure what is drawn
/// rather than a copy of its arithmetic.
struct Layout {
    /// The panes' column, where the editor body starts: what `editor.rs` calls `EDITOR_X`.
    x: f32,
    /// The first row's top edge.
    y: f32,
    /// The split between the panes, 1px wide.
    split: f32,
    left_width: f32,
    right_x: f32,
    right_width: f32,
}

fn layout(window: &Window, editor_x: f32) -> Layout {
    let width = window.bounds().size.width.as_f32();
    let panes = (width - editor_x).max(SPLIT + 2.0);
    // Whole pixels, so the 1px split lands on one device pixel and both a reader and the probe
    // can name it: the panes take what is left of the column, the right one a pixel more.
    let pane = ((panes - SPLIT) / 2.0).floor().max(1.0);
    Layout {
        x: editor_x,
        y: EDITOR_Y + DIFF_HEADER,
        split: editor_x + pane,
        left_width: pane,
        right_x: editor_x + pane + SPLIT,
        right_width: (width - (editor_x + pane + SPLIT)).max(1.0),
    }
}

/// Mirrors the view into `globalThis.__rscodeDiff`, or null while none is open. Only the rows
/// on screen are described: `first` is the index of the first of them, so a row's id is
/// `first` plus its position in `rows`.
pub(crate) fn publish(view: Option<&DiffView>, scroll_top: usize, window: &Window, editor_x: f32) {
    let payload = match view {
        Some(view) => describe(view, scroll_top, window, editor_x),
        None => "null".to_string(),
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
        rscode_publish_diff(&payload);
    }
}

fn describe(view: &DiffView, scroll_top: usize, window: &Window, editor_x: f32) -> String {
    let layout = layout(window, editor_x);
    let visible = visible_rows(window);
    let first = scroll_top.min(view.height().saturating_sub(1));
    let last = (first + visible).min(view.height());
    let changes: Vec<String> = view
        .changes
        .iter()
        .map(|change| {
            format!(
                "[{},{},{},{}]",
                change.original.start, change.original.end, change.modified.start, change.modified.end
            )
        })
        .collect();
    let rows: Vec<String> = (first..last)
        .map(|index| {
            let row = &view.rows[index];
            let line = |value: Option<usize>| match value {
                Some(line) => (line + 1).to_string(),
                None => "null".to_string(),
            };
            let text = |lines: &[String], value: Option<usize>| match value {
                Some(line) => quoted(lines.get(line).map(String::as_str).unwrap_or_default()),
                None => "\"\"".to_string(),
            };
            format!(
                "{{\"id\":{index},\"left\":{},\"right\":{},\"removed\":{},\"added\":{},\"leftText\":{},\"rightText\":{}}}",
                line(row.left),
                line(row.right),
                row.removed,
                row.added,
                text(&view.saved_lines, row.left),
                text(&view.buffer_lines, row.right),
            )
        })
        .collect();
    format!(
        "{{\"open\":true,\"file\":{},\"saved\":{},\"timedOut\":{},\"changes\":[{}],\"savedLines\":{},\"bufferLines\":{},\"first\":{},\"total\":{},\
         \"layout\":{{\"x\":{},\"y\":{},\"row\":{},\"gutter\":{},\"split\":{},\
         \"left\":{{\"x\":{},\"width\":{}}},\"right\":{{\"x\":{},\"width\":{}}}}},\"rows\":[{}]}}",
        quoted(&view.file),
        view.saved,
        view.timed_out,
        changes.join(","),
        view.saved_lines.len(),
        view.buffer_lines.len(),
        first,
        view.height(),
        layout.x,
        layout.y,
        LINE_HEIGHT,
        GUTTER_NUMBER_WIDTH,
        layout.split,
        layout.x,
        layout.left_width,
        layout.right_x,
        layout.right_width,
        rows.join(","),
    )
}

/// How many rows fit between the header and the status bar.
fn visible_rows(window: &Window) -> usize {
    let height = window.bounds().size.height.as_f32() - CHROME_HEIGHT - DIFF_HEADER;
    ((height / LINE_HEIGHT).floor() as usize).max(4)
}

impl Workbench {
    /// Opens the diff view on the active buffer: "Compare Active File with Saved", upstream's
    /// palette command (fileActions.contribution.ts), which here compares the buffer with the
    /// text the page has stored for it. Nothing is written; the view is read-only.
    pub(crate) fn open_diff(&mut self, cx: &mut Context<Self>) {
        if !self.has_tab() {
            return;
        }
        let name = self.buffer().name.clone();
        let saved = crate::load_text(&name);
        // Without a saved copy - a buffer the page never stored, or no folder at all - the
        // same text goes in both panes and the view reports `saved: false` rather than
        // calling every line an insertion.
        let (text, known) = match &saved {
            Some(text) => (text.clone(), true),
            None => (self.buffer().text.clone(), false),
        };
        self.diff = Some(DiffView::compute(&name, &text, &self.buffer().text, known));
        self.menu = None;
        self.palette = None;
        self.selection = None;
        self.scroll_top = 0;
        cx.notify();
    }

    /// Escape: back to the editor, with the buffer exactly as it was.
    pub(crate) fn close_diff(&mut self, cx: &mut Context<Self>) {
        if self.diff.take().is_some() {
            self.scroll_top = 0;
            cx.notify();
        }
    }

    /// The keys the view owns: Escape closes it, and nothing else reaches the buffer - a
    /// read-only view that let a keystroke through would edit the text under its own picture.
    pub(crate) fn on_diff_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" {
            self.close_diff(cx);
        }
    }

    /// The view itself: the header naming both sides, then the two panes, row for row.
    pub(crate) fn diff_view(&self, window: &Window) -> AnyElement {
        let Some(view) = self.diff.as_ref() else {
            return div().id("diff").flex_1().bg(rgb(BG)).into_any_element();
        };
        let layout = layout(window, self.editor_x());
        let first = self.scroll_top.min(view.height().saturating_sub(1));
        let last = (first + visible_rows(window)).min(view.height());
        let mut left: Vec<AnyElement> = Vec::new();
        let mut right: Vec<AnyElement> = Vec::new();
        for index in first..last {
            let row = view.rows[index];
            let number = |line: Option<usize>| match line {
                Some(line) => format!("{}", line + 1),
                None => String::new(),
            };
            let cell = |side: &'static str, line: Option<usize>, text: &str, tint: Option<u32>| {
                div()
                    .id((side, index))
                    .h(px(LINE_HEIGHT))
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    // Both panes are `.view-lines` upstream, so they carry the IBeam too even
                    // though this view is a read-only snapshot.
                    .cursor_text()
                    .text_xs()
                    .text_color(rgb(FG))
                    .when_some(tint, |element, colour| element.bg(rgb(colour)))
                    .child(
                        div()
                            .w(px(GUTTER_NUMBER_WIDTH))
                            .flex_shrink_0()
                            .pr_3()
                            // lineNumbers.css `cursor: default` in the diff as well.
                            .cursor_default()
                            .text_color(rgb(FG_GUTTER))
                            .child(number(line)),
                    )
                    .child(div().whitespace_nowrap().child(text.to_string()))
                    .into_any_element()
            };
            left.push(cell(
                "diff-left",
                row.left,
                row.left
                    .and_then(|line| view.saved_lines.get(line))
                    .map(String::as_str)
                    .unwrap_or_default(),
                row.removed.then_some(DIFF_REMOVED),
            ));
            right.push(cell(
                "diff-right",
                row.right,
                row.right
                    .and_then(|line| view.buffer_lines.get(line))
                    .map(String::as_str)
                    .unwrap_or_default(),
                row.added.then_some(DIFF_ADDED),
            ));
        }

        div()
            .id("diff")
            .flex_1()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(rgb(BG))
            // fileCommands.ts labels the editor that "Compare with Saved" opens
            // "{name} (in file) ↔ {name}": the saved side is the file, the other the buffer.
            .child(
                div()
                    .h(px(DIFF_HEADER))
                    .px_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .bg(rgb(BG_SIDE))
                    .text_xs()
                    .text_color(rgb(FG_DIM))
                    .child(format!("{} (in file) ↔ {}", view.file, view.file))
                    .child(if view.saved {
                        "Esc: close".to_string()
                    } else {
                        "no saved copy · Esc: close".to_string()
                    }),
            )
            .child(
                div()
                    .id("diff-panes")
                    .flex_1()
                    .flex()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("diff-pane-left")
                            .w(px(layout.left_width))
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .children(left),
                    )
                    .child(div().w(px(SPLIT)).h_full().bg(rgb(BORDER)))
                    .child(
                        div()
                            .id("diff-pane-right")
                            .w(px(layout.right_width))
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .children(right),
                    ),
            )
            .into_any_element()
    }
}

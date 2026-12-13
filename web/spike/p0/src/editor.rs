//! The document and the editor view: the buffer, the edits the keys make to it, the
//! caret's place in the character grid and the rows the canvas draws.
//!
//! The rows are laid out by gpui, not by the buffer: a row is the line number and the line's
//! syntax spans, with the caret one absolutely positioned bar inside the row it sits on, so it
//! lands on the character grid the text itself uses instead of on a highlighted span.
//!
//! The caret is VS Code's default and no more - `editor.cursorStyle` "line" with
//! `editor.cursorBlinking` "blink" (`src/vs/editor/common/config/editorOptions.ts`): a 2px bar
//! in `editorCursor.foreground`, 1px left of the character's cell and as tall as the line,
//! toggled every 500ms while the editor is focused (viewCursors.ts `_cursorFlatBlinkInterval`,
//! which is what `blink` uses; the 20 alternating iterations in viewCursors.css belong to the
//! smooth, phase and expand animations, which this port does not draw).

use std::cell::RefCell;
use std::ops::Range;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, HighlightStyle, MouseButton, Point, StyledText, Task, Window, div, font,
    px, rgb,
};
use wasm_bindgen::prelude::*;

use crate::save_text;
use crate::selection;
use crate::selection::Selection;
use crate::syntax;
use crate::theme::*;
use crate::workbench::Workbench;

/// viewCursors.ts `BLINK_INTERVAL`: the flat blink toggles the caret every 500ms.
const BLINK_INTERVAL: Duration = Duration::from_millis(500);

/// The two measurements `editor.fontSize` moves: the size of the text, and the height of the row
/// it sits in, which `editor.lineHeight: 0` derives from the size.
#[derive(Clone, Copy)]
pub(crate) struct Metrics {
    pub(crate) font_size: f32,
    pub(crate) line_height: f32,
}

/// The caret as one row draws it: which column of the character grid, how wide a cell is, and
/// whether the blink has it hidden this frame.
#[derive(Clone, Copy)]
pub(crate) struct Caret {
    pub(crate) column: usize,
    pub(crate) advance: f32,
    pub(crate) hidden: bool,
}

/// The find widget's paint, as a row needs it: every match in the buffer, and which of them the
/// search is on. Empty while the widget is closed, which is what draws no highlight at all.
#[derive(Clone, Copy, Default)]
pub(crate) struct FindPaint<'a> {
    pub(crate) ranges: &'a [Range<usize>],
    pub(crate) current: Option<usize>,
}

/// The find highlight behind one byte of the buffer: the current match first - it is the block
/// the search landed on - then any other match. Matches are in buffer order, so the second look
/// is a binary search rather than a walk over every match for every character.
fn find_background(paint: FindPaint, offset: usize) -> Option<u32> {
    let current = paint.current.and_then(|index| paint.ranges.get(index));
    if current.is_some_and(|range| range.contains(&offset)) {
        return Some(FIND_MATCH_CURRENT);
    }
    let at = paint.ranges.partition_point(|range| range.end <= offset);
    paint
        .ranges
        .get(at)
        .filter(|range| range.contains(&offset))
        .map(|_| FIND_MATCH)
}

/// The blink's state: viewCursors.ts `_updateBlinking` restarts it, shown, whenever the cursors
/// change, so the key is the caret the current interval was started for.
#[derive(Default)]
pub(crate) struct CaretBlink {
    pub(crate) key: Option<usize>,
    pub(crate) hidden: bool,
    /// Toggles `hidden` every `BLINK_INTERVAL`. Dropped - and so cancelled - when the caret moves
    /// or the workbench goes away.
    pub(crate) task: Option<Task<()>>,
}

/// The width of one character cell: the advance of the editor font at `editor.fontSize`. A click
/// divides by this and the caret multiplies by it, so the bar lands on the cell the click named -
/// and both read the size the settings name, so a bigger font moves neither of them off.
fn advance(window: &Window, font_size: f32) -> f32 {
    let text_system = window.text_system();
    text_system
        .em_width(text_system.resolve_font(&font("Lilex")), px(font_size))
        .map(|width| width.as_f32())
        .unwrap_or(font_size * 0.6)
        .max(1.0)
}

/// One visual row of a logical line, and its text: `editor.wordWrap` turns one line into several
/// rows, and every offset here is a byte offset into the line so the caret, the selection and the
/// find widget's matches address the same bytes whether a line is wrapped or not.
///
/// The wrap is greedy at a space, with a hard break for a run that has none, which is what
/// `editor.wordWrap: "on"` does at the editor's width. The width is in character cells rather
/// than pixels because the editor font is monospace: one cell is one advance, which is the same
/// measurement the caret uses.
fn wrap_line(text: &str, width: usize) -> Vec<(usize, &str)> {
    let characters: Vec<(usize, char)> = text.char_indices().collect();
    if characters.len() <= width {
        return vec![(0, text)];
    }
    let mut rows = Vec::new();
    let mut start = 0;
    let mut space: Option<usize> = None;
    let mut at = 0;
    while at < characters.len() {
        if at - start == width {
            let end = match space {
                Some(end) if end > start => end,
                _ => at,
            };
            let from = characters[start].0;
            let to = characters.get(end).map(|(offset, _)| *offset).unwrap_or(text.len());
            rows.push((from, &text[from..to]));
            start = end;
            space = None;
            continue;
        }
        if characters[at].1 == ' ' {
            space = Some(at + 1);
        }
        at += 1;
    }
    if start < characters.len() {
        let from = characters[start].0;
        rows.push((from, &text[from..]));
    }
    rows
}

/// Which of a line's visual rows a column lands on, and the column within it. The caret is at the
/// end of the row it starts in, which is where VS Code leaves it at a wrap point.
fn row_of(rows: &[(usize, &str)], column: usize) -> (usize, usize) {
    let mut before = 0;
    for (index, (_, text)) in rows.iter().enumerate() {
        let count = text.chars().count();
        if column <= before + count || index + 1 == rows.len() {
            return (index, column.saturating_sub(before));
        }
        before += count;
    }
    (0, column)
}

// The editor's own seam: the rows it laid out this frame, so a probe can see what word wrap did
// to a long line without guessing from pixels. `inline_js` for the reason `fs.rs` gives.
#[wasm_bindgen(inline_js = r#"
export function rscodePublishRows(json) { globalThis.__rscodeRows = JSON.parse(json); }
"#)]
unsafe extern "C" {
    #[wasm_bindgen(js_name = rscodePublishRows)]
    fn rscode_publish_rows(json: &str);
}

thread_local! {
    /// The last payload handed to the page, so a frame that changed nothing does not cross into
    /// JavaScript.
    static PUBLISHED: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Mirrors the editor's row layout into `globalThis.__rscodeRows`: the height of a row, whether
/// the lines wrap, and how many visual rows each visible line took. `first` is the logical line
/// the layout starts at, so row `n` of the list is line `first + n`.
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
        rscode_publish_rows(&payload);
    }
}

/// No editor on screen - a preferences editor, the diff view or no tab at all took its place.
pub(crate) fn publish_hidden() {
    publish("null".to_string());
}

/// Appends a syntax span to the line's text and, unless it is plain, its run: the span's
/// characters in the colour of their kind, over `background` when the caret covers them.
fn push_run(
    text: &mut String,
    highlights: &mut Vec<(Range<usize>, HighlightStyle)>,
    span: &syntax::Span,
    background: Option<u32>,
) {
    let start = text.len();
    text.push_str(&span.text);
    let end = text.len();
    if span.kind == syntax::Kind::Plain && background.is_none() {
        return;
    }
    highlights.push((
        start..end,
        HighlightStyle {
            color: Some(rgb(span.kind.color(FG)).into()),
            background_color: background.map(|hex| rgb(hex).into()),
            ..Default::default()
        },
    ));
}

pub(crate) struct Buffer {
    pub(crate) name: String,
    pub(crate) text: String,
    pub(crate) cursor: usize,
    pub(crate) undo: Vec<(String, usize)>,
}

impl Buffer {
    pub(crate) fn new(name: &str, text: &str) -> Self {
        Self {
            name: name.to_string(),
            text: text.to_string(),
            cursor: 0,
            undo: Vec::new(),
        }
    }

    pub(crate) fn persist(&self) {
        save_text(&self.name, &self.text);
    }

    pub(crate) fn line_column(&self) -> (usize, usize) {
        let before = &self.text[..self.cursor];
        let line = before.matches('\n').count();
        let column = before
            .rsplit('\n')
            .next()
            .map(str::chars)
            .map(Iterator::count)
            .unwrap_or(0);
        (line, column)
    }

    pub(crate) fn line_start(&self, line: usize) -> usize {
        let mut at = 0;
        for _ in 0..line {
            match self.text[at..].find('\n') {
                Some(offset) => at += offset + 1,
                None => return at,
            }
        }
        at
    }

    pub(crate) fn line_length(&self, line: usize) -> usize {
        let start = self.line_start(line);
        self.text[start..]
            .find('\n')
            .unwrap_or(self.text.len() - start)
    }

    pub(crate) fn snapshot(&mut self) {
        self.undo.push((self.text.clone(), self.cursor));
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
    }

    pub(crate) fn revert(&mut self) -> bool {
        match self.undo.pop() {
            Some((text, cursor)) => {
                self.text = text;
                self.cursor = cursor.min(self.text.len());
                true
            }
            None => false,
        }
    }

    pub(crate) fn insert(&mut self, text: &str) {
        self.text.insert_str(self.cursor, text);
        self.cursor += text.len();
    }

    /// Replaces several ranges with `text`, in one pass, leaving the caret at the end of the
    /// last replacement. The caller's `Workbench::edit` is the undo step, so a Replace All is
    /// undone by one `revert`. The ranges come from the find widget's own matcher and are in
    /// buffer order; any that is out of order or not on a character boundary is skipped rather
    /// than allowed to panic a slice.
    pub(crate) fn replace_ranges(&mut self, ranges: &[Range<usize>], text: &str) {
        let mut out = String::with_capacity(self.text.len());
        let mut at = 0;
        let mut caret = 0;
        for range in ranges {
            if range.start < at
                || range.end > self.text.len()
                || !self.text.is_char_boundary(range.start)
                || !self.text.is_char_boundary(range.end)
            {
                continue;
            }
            out.push_str(&self.text[at..range.start]);
            out.push_str(text);
            at = range.end;
            caret = out.len();
        }
        out.push_str(&self.text[at..]);
        self.text = out;
        self.cursor = caret;
    }

    pub(crate) fn backspace(&mut self) {
        if self.cursor > 0 {
            let previous = self.text[..self.cursor]
                .char_indices()
                .last()
                .map(|(at, _)| at)
                .unwrap_or(0);
            self.text.replace_range(previous..self.cursor, "");
            self.cursor = previous;
        }
    }

    pub(crate) fn delete(&mut self) {
        if let Some((offset, character)) = self.text[self.cursor..].char_indices().next() {
            let from = self.cursor + offset;
            self.text.replace_range(from..from + character.len_utf8(), "");
        }
    }

    pub(crate) fn step(&mut self, forward: bool) {
        if forward {
            if let Some((offset, character)) = self.text[self.cursor..].char_indices().next() {
                self.cursor += offset + character.len_utf8();
            }
        } else {
            self.cursor = self.text[..self.cursor]
                .char_indices()
                .last()
                .map(|(at, _)| at)
                .unwrap_or(0);
        }
    }

    pub(crate) fn move_line(&mut self, forward: bool) {
        let (line, column) = self.line_column();
        let lines = self.text.split('\n').count();
        let target = if forward {
            if line + 1 >= lines {
                return;
            }
            line + 1
        } else {
            if line == 0 {
                return;
            }
            line - 1
        };
        let start = self.line_start(target);
        let length = self.line_length(target);
        self.cursor = start
            + self.text[start..start + length]
                .char_indices()
                .nth(column)
                .map(|(at, _)| at)
                .unwrap_or(length);
    }

    pub(crate) fn home(&mut self) {
        let (line, _) = self.line_column();
        self.cursor = self.line_start(line);
    }

    pub(crate) fn end(&mut self) {
        let (line, _) = self.line_column();
        self.cursor = self.line_start(line) + self.line_length(line);
    }

    pub(crate) fn syntax(&self) -> syntax::Language {
        syntax::Language::from_name(&self.name)
    }

    pub(crate) fn language(&self) -> &'static str {
        self.syntax().name()
    }
}

impl Workbench {
    pub(crate) fn edit(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Buffer)) {
        self.selection = None;
        self.buffer_mut().snapshot();
        change(self.buffer_mut());
        self.saved = false;
        cx.notify();
    }

    /// One undoable step: `text` replaces the selection, or goes in at the
    /// caret when nothing is selected.
    pub(crate) fn replace(&mut self, cx: &mut Context<Self>, text: &str) {
        let range = self
            .selection
            .filter(|selection| !selection.is_empty())
            .map(|selection| selection.clamped(&self.buffer().text));
        let text = text.to_string();
        self.edit(cx, move |buffer| match range {
            Some((start, end)) => {
                buffer.text.replace_range(start..end, &text);
                buffer.cursor = start + text.len();
            }
            None => buffer.insert(&text),
        });
    }

    /// Backspace and delete remove the selection when there is one, and do
    /// what the key normally does when there is not.
    pub(crate) fn erase(&mut self, cx: &mut Context<Self>, motion: impl FnOnce(&mut Buffer)) {
        if self.selection.is_some_and(|selection| !selection.is_empty()) {
            self.replace(cx, "");
        } else {
            self.edit(cx, motion);
        }
    }

    /// Moves the caret. `extend` keeps the anchor where the previous selection
    /// started, which is what makes shift-arrows grow a selection one step at a
    /// time in either direction.
    pub(crate) fn move_caret(
        &mut self,
        cx: &mut Context<Self>,
        extend: bool,
        motion: impl FnOnce(&mut Buffer),
    ) {
        let anchor = self.selection.map(|selection| selection.anchor);
        let before = self.buffer().cursor;
        self.edit(cx, motion);
        if extend {
            let caret = self.buffer().cursor;
            self.selection = Some(Selection::new(anchor.unwrap_or(before), caret));
            cx.notify();
        }
    }

    /// A press sets the caret; with shift held it extends the selection from
    /// the caret it finds instead, and either way it starts a drag.
    pub(crate) fn press(&mut self, line: usize, column: usize, shift: bool, cx: &mut Context<Self>) {
        if shift {
            self.extend_to(line, column, cx);
        } else {
            self.selection = None;
            self.set_caret(line, column, cx);
        }
        self.dragging = true;
        cx.notify();
    }

    /// Moves the caret while keeping the anchor where it is, so a shift-click
    /// or a drag grows the selection from where it began.
    pub(crate) fn extend_to(&mut self, line: usize, column: usize, cx: &mut Context<Self>) {
        let anchor = self
            .selection
            .map(|selection| selection.anchor)
            .unwrap_or_else(|| self.buffer().cursor);
        self.set_caret(line, column, cx);
        self.selection = Some(Selection::new(anchor, self.buffer().cursor));
        cx.notify();
    }

    /// Ctrl/Cmd+C and Ctrl/Cmd+X: the selected text goes to the system
    /// clipboard, and cut also removes it as an ordinary edit so undo still
    /// works.
    pub(crate) fn clip(&mut self, cx: &mut Context<Self>, cut: bool) {
        let text = self
            .selection
            .filter(|selection| !selection.is_empty())
            .map(|selection| selection.text(&self.buffer().text).to_string());
        let Some(text) = text else {
            return;
        };
        selection::copy(cx, &text);
        if cut {
            self.replace(cx, "");
        }
        cx.notify();
    }

    /// Ctrl/Cmd+V: the read is asynchronous, so the text arrives through a
    /// callback a moment after the key press.
    pub(crate) fn paste(&mut self, cx: &mut Context<Self>) {
        selection::paste(cx, |workbench, cx, text| workbench.replace(cx, &text));
    }

    /// Ctrl/Cmd+S and the palette's "File: Save": every buffer goes back through its
    /// `FileSystemFileHandle` and the status bar stops showing unsaved edits. One entry point, so
    /// the key and the command cannot drift apart.
    pub(crate) fn save(&mut self, cx: &mut Context<Self>) {
        self.persist();
        self.saved = true;
        cx.notify();
    }

    /// Ctrl/Cmd+Z and the editor menu's Undo: the last edit the buffer recorded is
    /// restored. Nothing notifies when the stack is empty, so an undo with nothing to
    /// undo leaves the editor alone.
    pub(crate) fn undo(&mut self, cx: &mut Context<Self>) {
        if self.buffer_mut().revert() {
            self.saved = false;
            cx.notify();
        }
    }

    /// Ctrl/Cmd+A and the editor menu's Select All: the whole buffer is selected, with the
    /// caret at its end, which is what makes the next key replace all of it.
    pub(crate) fn select_all(&mut self, cx: &mut Context<Self>) {
        let end = self.buffer().text.len();
        self.selection = Some(Selection::new(0, end));
        self.buffer_mut().cursor = end;
        cx.notify();
    }

    /// The line and column a point names. The x is measured from the text's own left edge, the
    /// line-number column's width, which is where the character grid starts and where the caret
    /// bar is placed: the two have to agree, or a click names a column the pointer is not in.
    ///
    /// The y is a visual row, so with `editor.wordWrap` on one row is a part of a line rather than
    /// a whole one: the rows are walked line by line until the one the pointer is in is found.
    pub(crate) fn caret_from_point(&self, point: Point<gpui::Pixels>, window: &Window) -> (usize, usize) {
        let advance = advance(window, self.config.font_size());
        let line_height = self.config.line_height();
        let width = self.wrap_width(window, advance);
        let y = point.y.as_f32() - EDITOR_Y;
        let x = point.x.as_f32() - EDITOR_X - GUTTER_NUMBER_WIDTH;
        let row = (y / line_height).floor().max(0.0) as usize;
        let cells = (x / advance).round().max(0.0) as usize;
        let lines: Vec<&str> = self.buffer().text.split('\n').collect();
        let last = lines.len().saturating_sub(1);
        let mut at = 0;
        for line in self.scroll_top.min(last)..=last {
            let rows = wrap_line(lines[line], width);
            if at + rows.len() > row {
                let (start, text) = rows[row - at];
                let before = lines[line][..start].chars().count();
                return (line, before + cells.min(text.chars().count()));
            }
            at += rows.len();
        }
        // Past the last row on screen: the end of the last line, which the caret's own `set_caret`
        // clamps to the line's length anyway.
        (last, lines[last].chars().count())
    }

    /// How many character cells a wrapped line may take: the editor's own width less the
    /// line-number column, in advances. `None` while `editor.wordWrap` is off, which draws every
    /// line as one row however long it is.
    pub(crate) fn wrap_width(&self, window: &Window, advance: f32) -> usize {
        if !self.config.word_wrap() {
            return usize::MAX;
        }
        let pixels = window.bounds().size.width.as_f32() - EDITOR_X - GUTTER_NUMBER_WIDTH;
        ((pixels / advance).floor() as usize).max(1)
    }

    /// The visual rows the lines of `from..to` take, which is how the editor knows whether the
    /// caret's line is inside the window when a line can be several rows tall.
    fn row_offset(&self, window: &Window, from: usize, to: usize) -> usize {
        if to <= from {
            return 0;
        }
        let width = self.wrap_width(window, advance(window, self.config.font_size()));
        let lines: Vec<&str> = self.buffer().text.split('\n').collect();
        (from..to.min(lines.len()))
            .map(|line| wrap_line(lines[line], width).len())
            .sum()
    }

    pub(crate) fn set_caret(&mut self, line: usize, column: usize, cx: &mut Context<Self>) {
        let buffer = self.buffer_mut();
        let start = buffer.line_start(line);
        let length = buffer.line_length(line);
        buffer.cursor = start
            + buffer.text[start..start + length]
                .char_indices()
                .nth(column)
                .map(|(at, _)| at)
                .unwrap_or(length);
        cx.notify();
    }

    /// viewCursors.ts `_updateBlinking` for the flat blink: a cursor that changed is shown again
    /// and its 500ms interval started over. The task toggles `hidden` and asks for a frame.
    fn blink_caret(&mut self, caret: usize, cx: &mut Context<Self>) {
        // `editor.cursorBlinking: "solid"` draws the bar and never hides it, so the task that
        // toggled it is dropped - and a dropped `Task` is a cancelled one.
        if !self.config.blink() {
            self.caret_blink = CaretBlink::default();
            return;
        }
        if self.caret_blink.key == Some(caret) {
            return;
        }
        self.caret_blink.key = Some(caret);
        self.caret_blink.hidden = false;
        self.caret_blink.task = Some(cx.spawn(async move |workbench, cx| loop {
            cx.background_executor().timer(BLINK_INTERVAL).await;
            let running = workbench.update(cx, |workbench, cx| {
                workbench.caret_blink.hidden = !workbench.caret_blink.hidden;
                cx.notify();
            });
            if running.is_err() {
                break;
            }
        }));
    }

    /// The rows the window holds, at the height `editor.fontSize` gives a row.
    pub(crate) fn visible_rows(&self, window: &Window, line_height: f32) -> usize {
        (((window.bounds().size.height.as_f32() - CHROME_HEIGHT) / line_height).floor() as usize)
            .max(4)
    }

    /// One drawn row: a line of the buffer, or one visual row of it when `editor.wordWrap` split
    /// the line up. `start` is the byte offset of `text` in the buffer, so the selection and the
    /// find widget's matches land on the same bytes whether the line is wrapped or not.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn line_row(
        &self,
        line: usize,
        text: &str,
        start: usize,
        caret: Option<Caret>,
        selection: Option<Selection>,
        find: FindPaint,
        language: syntax::Language,
        metrics: Metrics,
        numbered: bool,
    ) -> AnyElement {
        // The number is drawn once per logical line, on its first visual row - VS Code leaves the
        // gutter blank beside a wrapped continuation.
        let number = div()
            .w(px(GUTTER_NUMBER_WIDTH))
            .flex_shrink_0()
            .pr_3()
            .text_color(rgb(if caret.is_some() { FG_DIM } else { FG_GUTTER }))
            .child(if numbered { format!("{}", line + 1) } else { String::new() });

        // The line is drawn as its syntax spans, with the selection and the find widget's matches
        // behind the characters they cover. A span is cut wherever the background starts or stops,
        // so a selected keyword keeps its own colour. A find match wins over the selection it sits
        // in: the match the search landed on is drawn in the find colours, not the selection's
        // blue, which is how the widget's block stays visible while it is selected. The caret is
        // not painted into these runs: it is the bar below.
        let spans = syntax::line_spans(text, language);
        let kinds: Vec<syntax::Kind> = spans
            .iter()
            .flat_map(|span| span.text.chars().map(move |_| span.kind))
            .collect();
        let mut line_text = String::new();
        let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
        let mut run = String::new();
        let mut run_kind = syntax::Kind::Plain;
        let mut run_background: Option<u32> = None;

        for (index, (offset_in_line, character)) in text.char_indices().enumerate() {
            let offset = start + offset_in_line;
            let selected = selection.is_some_and(|selection| selection.covers(offset));
            let background = find_background(find, offset).or_else(|| selected.then_some(BG_SELECTED));
            let kind = kinds.get(index).copied().unwrap_or(syntax::Kind::Plain);
            if !run.is_empty() && (kind != run_kind || background != run_background) {
                push_run(
                    &mut line_text,
                    &mut highlights,
                    &syntax::Span {
                        text: std::mem::take(&mut run),
                        kind: run_kind,
                    },
                    run_background,
                );
            }
            run_kind = kind;
            run_background = background;
            run.push(character);
        }
        if !run.is_empty() {
            push_run(
                &mut line_text,
                &mut highlights,
                &syntax::Span {
                    text: run,
                    kind: run_kind,
                },
                run_background,
            );
        }
        // viewCursors.css `.cursor`: as wide as `editor.cursorWidth` (0, which is 2px), as tall as
        // the line, its left edge 1px left of the character's cell. Drawn as its own box, so the
        // glyph under it keeps its own colour: nothing is painted over the text.
        let bar = caret.map(|caret| {
            let x = GUTTER_NUMBER_WIDTH + caret.column as f32 * caret.advance;
            let left = if x >= 1. { x - 1. } else { x };
            div()
                .absolute()
                .top_0()
                .left(px(left))
                .w(px(CARET_WIDTH))
                .h(px(metrics.line_height))
                .bg(rgb(CARET))
                .opacity(if caret.hidden { 0. } else { 1. })
                .into_any_element()
        });

        div()
            .relative()
            .h(px(metrics.line_height))
            .flex()
            .items_center()
            .text_size(px(metrics.font_size))
            .text_color(rgb(FG))
            .child(number)
            .child(
                div()
                    .whitespace_nowrap()
                    .child(StyledText::new(line_text).with_highlights(highlights)),
            )
            .children(bar)
            .into_any_element()
    }

    pub(crate) fn editor(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let metrics = Metrics {
            font_size: self.config.font_size(),
            line_height: self.config.line_height(),
        };
        let advance = advance(window, metrics.font_size);
        let width = self.wrap_width(window, advance);
        let visible = self.visible_rows(window, metrics.line_height);
        let (cursor_line, cursor_column) = self.buffer().line_column();
        self.blink_caret(self.buffer().cursor, cx);
        // Scrolling follows the caret, in visual rows: with `editor.wordWrap` on a line can take
        // several of them, so a logical line count does not say whether the caret is on screen.
        if cursor_line < self.scroll_top {
            self.scroll_top = cursor_line;
        } else if self.row_offset(window, self.scroll_top, cursor_line) >= visible {
            self.scroll_top = cursor_line;
        }

        let language = self.buffer().syntax();
        let lines: Vec<String> = self.buffer().text.split('\n').map(str::to_string).collect();
        let first = self.scroll_top.min(lines.len().saturating_sub(1));
        let selection = self.selection;
        // The find widget's matches, read once for the whole frame: a row asks for its own bytes'
        // background and nothing recomputes the search per row.
        let ranges = self.find_ranges();
        let find = FindPaint {
            current: self.find.open.then(|| self.find.index(ranges.len())),
            ranges: &ranges,
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut counts: Vec<usize> = Vec::new();
        let mut start = self.buffer().line_start(first);
        let mut used = 0;
        for line in first..lines.len() {
            // The first line is drawn even when it takes more rows than the window holds: an
            // editor with no row at all is not a scroll position anyone asked for.
            if used >= visible && line > first {
                break;
            }
            let wrapped = wrap_line(&lines[line], width);
            counts.push(wrapped.len());
            // The caret is drawn on the one row its column falls in, and on no other.
            let caret_row = (line == cursor_line).then(|| row_of(&wrapped, cursor_column));
            for (index, (offset, text)) in wrapped.iter().enumerate() {
                let caret = caret_row
                    .filter(|(row, _)| *row == index)
                    .map(|(_, column)| Caret {
                        column,
                        advance,
                        hidden: self.caret_blink.hidden,
                    });
                rows.push(self.line_row(
                    line,
                    text,
                    start + offset,
                    caret,
                    selection,
                    find,
                    language,
                    metrics,
                    index == 0,
                ));
            }
            used += wrapped.len();
            start += lines[line].len() + 1;
        }
        publish(format!(
            "{{\"lineHeight\":{},\"fontSize\":{},\"wrap\":{},\"first\":{first},\"rows\":[{}]}}",
            metrics.line_height,
            metrics.font_size,
            self.config.word_wrap(),
            counts
                .iter()
                .map(|count| count.to_string())
                .collect::<Vec<_>>()
                .join(",")
        ));

        div()
            .id("editor")
            .flex_1()
            .overflow_hidden()
            .bg(rgb(BG))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|workbench, event: &gpui::MouseDownEvent, window, cx| {
                    window.focus(&workbench.focus, cx);
                    let (line, column) = workbench.caret_from_point(event.position, window);
                    workbench.press(line, column, event.modifiers.shift, cx);
                }),
            )
            // A right click opens the editor's own menu where the pointer is. It leaves the
            // caret and the selection alone: the rows act on what is selected now, not on the
            // character under the pointer.
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|workbench, event: &gpui::MouseDownEvent, window, cx| {
                    window.focus(&workbench.focus, cx);
                    workbench.open_menu(crate::menu::Target::Editor, event.position, window, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(
                |workbench, event: &gpui::MouseMoveEvent, window, cx| {
                    if workbench.dragging {
                        let (line, column) = workbench.caret_from_point(event.position, window);
                        workbench.extend_to(line, column, cx);
                    }
                },
            ))
            .children(rows)
            .into_any_element()
    }
}

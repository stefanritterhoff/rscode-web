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
use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, HighlightStyle, MouseButton, Point, StyledText, Task, Window, div, font,
    px, rgb,
};
use wasm_bindgen::prelude::*;

use crate::icons;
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

/// What every row draws besides its text: the decorations that make a line read as VS Code's. Built
/// once a frame in `Workbench::editor` and handed to each row, so a row asks what belongs to it
/// instead of walking the document.
///
/// Each field is one of upstream's decorations, and each is drawn by the view part named beside it:
/// `currentLineHighlight.ts` for the box around the caret's line, `indentGuides.ts` for the guides,
/// `colorizedBracketPairsDecorationProvider.ts` for the bracket colours,
/// `bracketMatching.ts` for the match box, and `folding.css` for the chevron.
#[derive(Clone, Copy)]
pub(crate) struct LinePaint<'a> {
    /// The caret's byte offset: `bracketMatching.ts` boxes the pair the caret sits on.
    pub(crate) caret: usize,
    /// Whether the selection is empty. The line box and the bracket-match box are drawn only then:
    /// `_shouldRenderInContent` requires it, and so does `_recomputeBrackets`.
    pub(crate) selection_empty: bool,
    /// Whether this row is on the line the caret is on, which is where the line box and the folding
    /// chevron go - on every visual row of that line, as `currentLineHighlight.ts` draws a wrapped
    /// line.
    pub(crate) caret_line: bool,
    /// `editor.tabSize`: the columns one indentation step spans, and so how far apart the guides
    /// sit and how many a line has.
    pub(crate) tab_size: usize,
    /// The advance of one character cell, which is the step between two guides.
    pub(crate) advance: f32,
    /// The guide drawn in `editorIndentGuide.activeBackground1`: its level and the lines of the
    /// block it spans, as `indentGuides.ts` reads them from `getActiveIndentGuide`.
    pub(crate) active_guide: Option<(usize, usize, usize)>,
    /// The document's brackets: their colours, and the pair the caret is on.
    pub(crate) brackets: &'a syntax::Brackets,
    /// The width the blocks behind a row's text span: from the gutter to the scrollbar's left edge,
    /// which is `layoutInfo.contentWidth` - the editor's width less the gutter and the scrollbar.
    pub(crate) text_width: f32,
}

/// How many columns a line is indented by, a tab counting to the next tab stop: the model's
/// `_computeIndentLevel` (`guidesTextModelPart.ts`) over the options' tab size.
fn indent_columns(text: &str, tab_size: usize) -> usize {
    let tab_size = tab_size.max(1);
    let mut columns = 0;
    for character in text.chars() {
        match character {
            ' ' => columns += 1,
            '\t' => columns = (columns / tab_size + 1) * tab_size,
            _ => break,
        }
    }
    columns
}

/// The guide `editorIndentGuide.activeBackground1` paints brighter: the caret line's own
/// indentation level, and the lines it spans - the lines above it while they are indented at least
/// as far, and the lines below it likewise, a blank line belonging to the block rather than ending
/// it. `guidesTextModelPart.ts` `getActiveIndentGuide` is the same rule with blanks resolved from
/// their neighbours and the language's `offSide` folding taken into account.
fn active_indent_guide(lines: &[String], caret_line: usize, tab_size: usize) -> Option<(usize, usize, usize)> {
    let level = indent_columns(lines.get(caret_line)?, tab_size).div_ceil(tab_size.max(1));
    if level == 0 {
        return None;
    }
    let level_of = |line: &String| indent_columns(line, tab_size).div_ceil(tab_size.max(1));
    let mut first = caret_line;
    while first > 0 {
        let above = &lines[first - 1];
        if !above.trim().is_empty() && level_of(above) < level {
            break;
        }
        first -= 1;
    }
    let mut last = caret_line;
    while last + 1 < lines.len() {
        let below = &lines[last + 1];
        if !below.trim().is_empty() && level_of(below) < level {
            break;
        }
        last += 1;
    }
    Some((level, first, last))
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

/// scrollableElement.ts `SCROLL_WHEEL_SENSITIVITY`: one wheel notch scrolls 50px, and
/// `StandardWheelEvent` divides a browser's `wheelDeltaY` by `WHEEL_NOTCH` - the 120 one notch is
/// reported as - before that. So a wheel's pixel delta is scaled by 50/120, the way VS Code scales
/// it, and then spent on whole lines, because this view scrolls by lines.
const SCROLL_WHEEL_SENSITIVITY: f32 = 50.0;
const WHEEL_NOTCH: f32 = 120.0;
/// scrollbarState.ts `MINIMUM_SLIDER_SIZE`: a thumb shorter than this cannot be grabbed, so the
/// drawn thumb is enlarged to it. It is scrollbarState.ts's own tuning, not the theme's.
const MINIMUM_THUMB: f32 = 20.0;

/// The folding control's cell in the gutter: the 12px of right padding the line number already
/// carries (`pr_3` on the number), because the spike's gutter is one fixed width and a chevron of
/// its own column would move the text's left edge. `folding.css` puts the chevron in the margin's
/// decoration column, which upstream sizes with `editor.lineDecorationsWidth`.
const FOLD_CONTROL_WIDTH: f32 = crate::metrics::METRICS.fold_control_width;

/// The vertical scrollbar for one frame: scrollbarState.ts `_computeValues` with no arrows, in
/// pixels - the track is the rows the viewport draws, the content every line of the buffer - plus
/// the two maps a press needs, `position_at` for a press on the track and `position_dragged` for a
/// drag of the thumb. The native port keeps the same struct in
/// `native/crates/app/src/editor/view.rs` (`Scrollbar`); this is its browser shape.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Scrollbar {
    /// The track's length: the rows the viewport draws.
    pub(crate) track: f32,
    /// The thumb's length, enlarged to `MINIMUM_THUMB` when the viewport's share of the content
    /// would be shorter.
    pub(crate) thumb: f32,
    /// Whether the content is taller than the viewport at all, which is what draws a bar.
    pub(crate) needed: bool,
    /// The thumb's top edge, from the track's top.
    pub(crate) top: f32,
    /// Scroll pixels per thumb pixel, `_computedSliderRatio`: the factor between the two, which is
    /// what turns a press into a scroll position and a drag into a scroll delta.
    ratio: f32,
}

impl Scrollbar {
    fn new(track: f32, content: f32, position: f32) -> Self {
        if track <= 0. || content <= track {
            return Self {
                track: track.round(),
                thumb: track.round(),
                needed: false,
                top: 0.,
                ratio: 0.,
            };
        }
        let thumb = (track * track / content).floor().max(MINIMUM_THUMB).round();
        let ratio = (track - thumb) / (content - track);
        Self {
            track: track.round(),
            thumb,
            needed: true,
            top: (position * ratio).round(),
            ratio,
        }
    }

    /// scrollbarState.ts `getDesiredScrollPositionFromOffset`: the scroll position that puts the
    /// thumb's middle where the track was pressed, which is where a click on the track jumps to.
    fn position_at(&self, offset: f32) -> f32 {
        if !self.needed {
            return 0.;
        }
        ((offset - self.thumb / 2.) / self.ratio).round()
    }

    /// `getDesiredScrollPositionFromDelta`: the scroll position a thumb dragged `delta` pixels from
    /// where this state had it ends at.
    fn position_dragged(&self, delta: f32) -> f32 {
        if !self.needed {
            return 0.;
        }
        ((self.top + delta) / self.ratio).round()
    }
}

/// The viewport's own state, beside the position `Workbench::scroll_top` keeps: the caret the
/// viewport was last scrolled to, the wheel distance not yet spent on a line, and the thumb drag.
#[derive(Default)]
pub(crate) struct Scrolling {
    /// The caret offset the view was last scrolled to show. A wheel or a scrollbar scroll leaves it
    /// where it is, so the viewport stays where it was put even with the caret off screen - as VS
    /// Code's does - and an edit asks for a reveal by clearing it.
    revealed: Option<usize>,
    /// Wheel distance in scroll pixels that has not become a line yet, so a trackpad's small
    /// deltas add up to one instead of being rounded away.
    wheel: f32,
    /// A drag of the thumb in progress: the pointer's y where it started, and the scrollbar the
    /// drag began from, which every later position is measured against.
    drag: Option<(f32, Scrollbar)>,
}

/// The width of one character cell: the advance of the editor font at `editor.fontSize`. A click
/// divides by this and the caret multiplies by it, so the bar lands on the cell the click named -
/// and both read the size the settings name, so a bigger font moves neither of them off. The minimap
/// and the breadcrumb band measure their own columns with it too, so one font decides all three.
pub(crate) fn advance(window: &Window, font_size: f32) -> f32 {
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
    /// The other side of `undo`: the states an undo took away, newest last, text and caret the way
    /// `undo` keeps them. A fresh step empties it (see [`Buffer::snapshot`]), so it holds only what
    /// the last run of undos removed, which is what `redo` gives back.
    pub(crate) redo: Vec<(String, usize)>,
    /// Bumped by every change to `text`, so a pass over the whole document can be cached on it. Go
    /// through [`Buffer::text_mut`] when writing the text from outside this type.
    generation: u64,
    /// The document's brackets and the generation they were built from: `brackets()` walks the text
    /// once per edit, never once a frame. `Rc` so a frame can hold the pass while it draws from
    /// `&self`.
    brackets: Option<(u64, Rc<syntax::Brackets>)>,
}

impl Buffer {
    pub(crate) fn new(name: &str, text: &str) -> Self {
        Self {
            name: name.to_string(),
            text: text.to_string(),
            cursor: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            generation: 0,
            brackets: None,
        }
    }

    /// The text, for a caller outside this type that is about to replace it: the write is a change
    /// like any other, so the passes cached over the document are dropped.
    pub(crate) fn text_mut(&mut self) -> &mut String {
        self.generation += 1;
        &mut self.text
    }

    /// The document's brackets - `syntax::Brackets::of` over the whole text - rebuilt only when the
    /// text changed since the last look.
    pub(crate) fn brackets(&mut self) -> Rc<syntax::Brackets> {
        let stale = self
            .brackets
            .as_ref()
            .is_none_or(|(generation, _)| *generation != self.generation);
        if stale {
            let language = self.syntax();
            self.brackets = Some((self.generation, Rc::new(syntax::Brackets::of(&self.text, language))));
        }
        let (_, brackets) = self.brackets.as_ref().expect("just built");
        Rc::clone(brackets)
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
        // A new step drops the redo side - undoRedoService.ts `pushElement` removes the future -
        // because the run of undos it belonged to is no longer the branch being edited.
        self.redo.clear();
    }

    /// One step back: the text and caret from before the last edit are restored and what they
    /// replace is kept for [`Buffer::reapply`], so undo and redo are the two ends of one stack
    /// instead of two ways to edit. False, and the buffer untouched, when there is nothing to undo.
    pub(crate) fn revert(&mut self) -> bool {
        let Some((text, cursor)) = self.undo.pop() else {
            return false;
        };
        let replaced = std::mem::replace(&mut self.text, text);
        self.generation += 1;
        self.redo.push((replaced, self.cursor));
        self.cursor = cursor.min(self.text.len());
        true
    }

    /// One step forward again: exactly the state [`Buffer::revert`] put away, text and caret, with
    /// no second edit path - a Replace All comes back whole because its one undo step is one redo
    /// step too. The redo side is left alone, so the rest of the run stays available.
    pub(crate) fn reapply(&mut self) -> bool {
        let Some((text, cursor)) = self.redo.pop() else {
            return false;
        };
        let replaced = std::mem::replace(&mut self.text, text);
        self.generation += 1;
        self.undo.push((replaced, self.cursor));
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.cursor = cursor.min(self.text.len());
        true
    }

    pub(crate) fn insert(&mut self, text: &str) {
        self.text.insert_str(self.cursor, text);
        self.cursor += text.len();
        self.generation += 1;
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
        self.generation += 1;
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
            self.generation += 1;
        }
    }

    pub(crate) fn delete(&mut self) {
        if let Some((offset, character)) = self.text[self.cursor..].char_indices().next() {
            let from = self.cursor + offset;
            self.text.replace_range(from..from + character.len_utf8(), "");
            self.generation += 1;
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
        self.move_lines(if forward { 1 } else { -1 });
    }

    /// The caret `delta` lines on, keeping its column the way `cursorUp`/`cursorDown` do, clamped
    /// to the buffer: a step past either end stays where it is. `cursorPageUp`/`cursorPageDown`
    /// move by a page of these (`editor/browser/coreCommands.ts`).
    pub(crate) fn move_lines(&mut self, delta: i32) {
        let (line, column) = self.line_column();
        let lines = self.text.split('\n').count();
        let target = (line as i64 + i64::from(delta)).clamp(0, lines as i64 - 1) as usize;
        let start = self.line_start(target);
        let length = self.line_length(target);
        self.cursor = start
            + self.text[start..start + length]
                .char_indices()
                .nth(column)
                .map(|(at, _)| at)
                .unwrap_or(length);
    }

    /// The first or the last line, column 0: `moveToBeginningOfBuffer` and `moveToEndOfBuffer`,
    /// what `cursorTop` and `cursorBottom` run.
    pub(crate) fn buffer_end(&mut self, top: bool) {
        self.cursor = if top {
            0
        } else {
            let last = self.text.split('\n').count().saturating_sub(1);
            self.line_start(last)
        };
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
        // Every edit and every caret motion asks for the next frame to scroll the caret into
        // view, which is what keeps the viewport following the caret while typing.
        self.scrolling.revealed = None;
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
                buffer.text_mut().replace_range(start..end, &text);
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
        // A press in the buffer hands the keyboard back from the search view's query box: the caret
        // went where the pointer is, so the next keystroke is the editor's.
        self.search.focused = false;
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
    /// Ctrl/Cmd+Z and the editor menu's Undo: the last edit the buffer recorded is restored.
    /// Nothing notifies when the stack is empty, so an undo with nothing to undo leaves the editor
    /// alone.
    pub(crate) fn undo(&mut self, cx: &mut Context<Self>) {
        if self.buffer_mut().revert() {
            self.saved = false;
            self.scrolling.revealed = None;
            cx.notify();
        }
    }

    /// Ctrl/Cmd+Shift+Z, Ctrl/Cmd+Y and the editor menu's Redo: the state the last undo took away
    /// comes back, text and caret both, so a Replace All redoes as one step the way it undid as
    /// one. Nothing notifies when there is nothing to redo, like `undo`.
    pub(crate) fn redo(&mut self, cx: &mut Context<Self>) {
        if self.buffer_mut().reapply() {
            self.saved = false;
            self.scrolling.revealed = None;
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
        // The column's own left edge, which moves when the sidebar is hidden: subtracting the
        // constant here is what made a tap after `Ctrl+B` name the column it would have named with
        // the sidebar still drawn.
        let x = point.x.as_f32() - self.editor_x() - GUTTER_NUMBER_WIDTH;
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
    /// line-number column, the minimap and the scrollbar, in advances - `EditorLayoutInfoComputer`
    /// takes both off `contentWidth`, so wrapped text never runs under either. `usize::MAX` while
    /// `editor.wordWrap` is off, which draws every line as one row however long it is.
    pub(crate) fn wrap_width(&self, window: &Window, advance: f32) -> usize {
        if !self.config.word_wrap() {
            return usize::MAX;
        }
        let pixels = window.bounds().size.width.as_f32()
            - self.editor_x()
            - GUTTER_NUMBER_WIDTH
            - self.minimap_layout(window).width
            - SCROLLBAR_WIDTH;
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

    /// cursorCommon.ts `CursorConfiguration.pageSize`: `max(1, floor(height / lineHeight) - 2)` -
    /// how many lines `cursorPageUp` and `cursorPageDown` move the caret by, two rows short of the
    /// viewport so the line the caret leaves stays in sight.
    pub(crate) fn page_size(&self, window: &Window) -> usize {
        self.visible_rows(window, self.config.line_height()).saturating_sub(2).max(1)
    }

    /// Every line of the active buffer, counted the way the rows are: `'\n'` separators, so a file
    /// ending in a newline has an empty last line, exactly as VS Code counts it.
    pub(crate) fn line_count(&self) -> usize {
        self.buffer().text.split('\n').count()
    }

    /// The furthest the viewport scrolls: the last line ends at the bottom of the view rather than
    /// scrolling past it. `editor.scrollBeyondLastLine` defaults to true upstream, so VS Code's
    /// editor does scroll into empty space below the last line; this view draws whole rows and has
    /// nothing to put there, so it stops at the last line.
    pub(crate) fn max_scroll_top(&self, visible: usize) -> usize {
        self.line_count().saturating_sub(visible)
    }

    /// The scrollbar as this frame draws it: the track is the rows the viewport draws, the content
    /// is every line, and the thumb's length and position follow from the two ratios.
    pub(crate) fn scrollbar(&self, visible: usize) -> Scrollbar {
        Scrollbar::new(
            visible as f32 * LINE_HEIGHT,
            self.line_count() as f32 * LINE_HEIGHT,
            self.scroll_top as f32 * LINE_HEIGHT,
        )
    }

    /// Puts the viewport's first visible line at `top`, clamped to the buffer, and pins the reveal
    /// so the frame after it does not drag the view back to the caret: a wheel or a scrollbar
    /// scroll moves the view and leaves the caret where it is, which is how VS Code's behaves.
    pub(crate) fn scroll_to(&mut self, top: i64, visible: usize, cx: &mut Context<Self>) {
        let top = top.clamp(0, self.max_scroll_top(visible) as i64) as usize;
        self.scrolling.revealed = Some(self.buffer().cursor);
        if top == self.scroll_top {
            return;
        }
        self.scroll_top = top;
        cx.notify();
    }

    /// The same, from a scroll position in pixels: what a scrollbar press and drag produce.
    pub(crate) fn scroll_to_px(&mut self, position: f32, visible: usize, cx: &mut Context<Self>) {
        self.scroll_to((position / LINE_HEIGHT).round() as i64, visible, cx);
    }

    /// The wheel over the editor: scrollableElement.ts `_onMouseWheel`, reduced to whole lines. The
    /// delta is scaled the way VS Code scales it and spent a line at a time, the remainder carried
    /// in `Scrolling::wheel` so a slow trackpad still scrolls. Ctrl or Cmd does not zoom - VS Code
    /// zooms on that wheel only when `editor.mouseWheelZoom` is on, and this spike has no font zoom.
    pub(crate) fn wheel(&mut self, event: &gpui::ScrollEvent, visible: usize, cx: &mut Context<Self>) {
        let delta = match event.delta {
            gpui::ScrollDelta::Pixels(delta) => delta.y.as_f32(),
            gpui::ScrollDelta::Lines(delta) => delta.y * LINE_HEIGHT,
        };
        if delta == 0. {
            return;
        }
        // gpui_web negates the browser's delta (`platform_input`'s wheel listener), so the wheel
        // turned towards the end of the buffer arrives here negative: flip it back, and a positive
        // `scroll` is a scroll towards the end.
        let scroll = self.scrolling.wheel - delta * SCROLL_WHEEL_SENSITIVITY / WHEEL_NOTCH;
        let lines = (scroll / LINE_HEIGHT).trunc();
        self.scrolling.wheel = scroll - lines * LINE_HEIGHT;
        if lines == 0. {
            return;
        }
        self.scroll_to(self.scroll_top as i64 + lines as i64, visible, cx);
    }

    /// `scrollLineUp` and `scrollLineDown`: Ctrl or Cmd with Up or Down moves the view by a line
    /// and leaves the caret alone (`revealCursor: false`, coreCommands.ts).
    pub(crate) fn scroll_line(&mut self, down: bool, window: &Window, cx: &mut Context<Self>) {
        let visible = self.visible_rows(window, self.config.line_height());
        self.scroll_to(
            self.scroll_top as i64 + if down { 1 } else { -1 },
            visible,
            cx,
        );
    }

    /// `cursorPageUp` and `cursorPageDown`: the caret a page, keeping its column, with the view
    /// revealing it - which is what scrolls the page, since the caret lands on the last row.
    pub(crate) fn move_page(&mut self, up: bool, extend: bool, window: &Window, cx: &mut Context<Self>) {
        let page = self.page_size(window) as i32;
        self.move_caret(cx, extend, |buffer| {
            buffer.move_lines(if up { -page } else { page })
        });
    }

    /// `cursorTop` and `cursorBottom`: Ctrl or Cmd with Home or End puts the caret on the first or
    /// the last line and the view follows it there.
    pub(crate) fn buffer_end(&mut self, top: bool, extend: bool, cx: &mut Context<Self>) {
        self.move_caret(cx, extend, |buffer| buffer.buffer_end(top));
    }

    /// A press on the scrollbar: on the thumb it only starts the drag, on the track it jumps first
    /// - `_onPointerDown` then `_sliderPointerDown` in abstractScrollbar.ts - and either way the
    /// drag is measured from the state the press left, so the thumb does not snap to the pointer.
    pub(crate) fn press_scrollbar(&mut self, y: f32, window: &Window, cx: &mut Context<Self>) {
        let visible = self.visible_rows(window, self.config.line_height());
        let bar = self.scrollbar(visible);
        let offset = y - EDITOR_Y;
        let on_thumb = offset >= bar.top && offset <= bar.top + bar.thumb;
        if !on_thumb {
            // `editor.scrollbar.scrollByPage` defaults to false, so a press on the track jumps to
            // the pointer - the thumb centred on it - rather than paging.
            self.scroll_to_px(bar.position_at(offset), visible, cx);
        }
        self.scrolling.drag = Some((y, self.scrollbar(visible)));
        cx.notify();
    }

    /// A pointer move with the thumb held: the scrollbar the drag began from maps the distance
    /// travelled onto a scroll position, so the thumb follows the pointer exactly.
    pub(crate) fn drag_scrollbar(&mut self, y: f32, window: &Window, cx: &mut Context<Self>) {
        let Some((start, bar)) = self.scrolling.drag else {
            return;
        };
        let visible = self.visible_rows(window, self.config.line_height());
        self.scroll_to_px(bar.position_dragged(y - start), visible, cx);
    }

    /// The button came up, or a pointer move found it was no longer held: the thumb stops following
    /// the pointer and goes back to its idle colour.
    pub(crate) fn end_scrollbar_drag(&mut self, cx: &mut Context<Self>) {
        if self.scrolling.drag.take().is_some() {
            cx.notify();
        }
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
        paint: LinePaint,
    ) -> AnyElement {
        // The number is drawn once per logical line, on its first visual row - VS Code leaves the
        // gutter blank beside a wrapped continuation.
        // `lineNumbers.css` is `text-align: right`, and the digit column starts after the glyph
        // margin that `editorOptions.ts` puts to its left (`glyphMarginWidth` = line height times one
        // lane). Without that inset the numbers sat flush against the sidebar, which is the gap this
        // is for: the gutter's left 20px are the glyph margin, the digits are right-aligned in what
        // is left, and the text grid still starts at the same 52px.
        let number = div()
            .w(px(GUTTER_NUMBER_WIDTH))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_end()
            .pl(px(crate::metrics::METRICS.glyph_margin_width))
            .pr(px(FOLD_CONTROL_WIDTH))
            // lineNumbers.css `cursor: default`: the gutter is not text, so the IBeam of the
            // editor body starts at the character grid rather than at the number.
            .cursor_default()
            .text_color(rgb(if caret.is_some() { FG_DIM } else { FG_GUTTER }))
            .child(if numbered { format!("{}", line + 1) } else { String::new() });

        // The box around the caret's line, from `editor.lineHighlightBorder`: Dark Modern sets no
        // `editor.lineHighlightBackground`, so the registry's border is the only thing painted, and
        // currentLineHighlight.ts draws it as `border: 2px solid` over a box the width of the
        // editor's content - from the text's left edge to the scrollbar, the gutter excluded, which
        // is `_shouldRenderInContent` with `editor.renderLineHighlight: "line"`.
        let line_highlight = (paint.caret_line && paint.selection_empty).then(|| {
            div()
                .absolute()
                .top_0()
                .left(px(GUTTER_NUMBER_WIDTH))
                .w(px(paint.text_width))
                .h(px(metrics.line_height))
                .border(px(LINE_HIGHLIGHT_BORDER_WIDTH))
                .border_color(rgb(LINE_HIGHLIGHT_BORDER))
                .into_any_element()
        });

        // The indent guides, `editorIndentGuide.background1` and `.activeBackground1`: one 1px line
        // at every tab stop the line is indented by, `(level - 1) * editor.tabSize` character cells
        // from the text's left edge, as `indentGuides.ts` places them - `left = (visibleColumn - 1) *
        // spaceWidth` for `visibleColumn = (level - 1) * indentSize + 1` - and as tall as the row,
        // because its rule is a 1px inset box-shadow. A wrapped continuation is not guided, which is
        // `IndentGuideRepeatOption.BlockSubsequent` in `viewModelLines.ts`.
        let guides: Vec<AnyElement> = if numbered {
            let level_of = indent_columns(text, paint.tab_size).div_ceil(paint.tab_size.max(1));
            (1..=level_of)
                .map(|level| {
                    let active = paint.active_guide.is_some_and(|(active, first, last)| {
                        level == active && (first..=last).contains(&line)
                    });
                    let left = GUTTER_NUMBER_WIDTH
                        + (level - 1) as f32 * paint.tab_size as f32 * paint.advance;
                    div()
                        .absolute()
                        .top_0()
                        .left(px(left))
                        .w(px(INDENT_GUIDE_WIDTH))
                        .h(px(metrics.line_height))
                        .bg(rgb(if active {
                            INDENT_GUIDE_ACTIVE_BACKGROUND
                        } else {
                            INDENT_GUIDE_BACKGROUND
                        }))
                        .into_any_element()
                })
                .collect()
        } else {
            Vec::new()
        };

        // The bracket-match box: `editorBracketMatch.background` behind the character and
        // `.border` around it, on both ends of the pair the caret sits on. bracketMatching.ts
        // decorates those two one-character ranges, and only while the selection is empty
        // (`_recomputeBrackets` skips a caret inside a selection).
        let pair = paint
            .selection_empty
            .then(|| paint.brackets.pair_at(paint.caret))
            .flatten();

        // The folding control: `folding-expanded`'s chevron in
        // `editorGutter.foldingControlForeground`, on the lines that open a range the document can
        // fold. `editor.showFoldingControls` defaults to "mouseover", so VS Code reveals it when the
        // pointer is over the gutter and keeps a collapsed range's chevron always drawn; this row
        // also draws it on the caret's line, which is what this round asks for.
        let fold = (numbered && paint.brackets.opens_fold(line)).then(|| {
            div()
                .absolute()
                .top_0()
                .left(px(GUTTER_NUMBER_WIDTH - FOLD_CONTROL_WIDTH))
                .w(px(FOLD_CONTROL_WIDTH))
                .h(px(metrics.line_height))
                .flex()
                .items_center()
                .justify_center()
                // folding.css draws the chevron at 140% of the editor's own text, which is wider than
                // the cell this gutter gives it: clipped, so its ink stays in the margin.
                .overflow_hidden()
                .opacity(if paint.caret_line { 1. } else { 0. })
                .hover(|element| element.opacity(1.))
                .child(icons::codicon(
                    icons::CHEVRON_DOWN,
                    metrics.font_size * FOLDING_CONTROL_SCALE,
                    FOLDING_CONTROL_FOREGROUND,
                ))
                .into_any_element()
        });

        // The line is drawn as its syntax spans, with the selection and the find widget's matches
        // behind the characters they cover. A span is cut wherever the background starts or stops,
        // so a selected keyword keeps its own colour. A find match wins over the selection it sits
        // in: the match the search landed on is drawn in the find colours, not the selection's
        // blue, which is how the widget's block stays visible while it is selected. The caret is
        // not painted into these runs: it is the bar below.
        let spans = syntax::line_spans_with_brackets(text, start, language, paint.brackets);
        let kinds: Vec<syntax::Kind> = spans
            .iter()
            .flat_map(|span| span.text.chars().map(move |_| span.kind))
            .collect();
        let mut line_text = String::new();
        let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
        let mut run = String::new();
        let mut run_kind = syntax::Kind::Plain;
        let mut run_background: Option<u32> = None;

        let mut match_columns: Vec<usize> = Vec::new();
        for (index, (offset_in_line, character)) in text.char_indices().enumerate() {
            let offset = start + offset_in_line;
            if pair.is_some_and(|(left, right)| offset == left || offset == right) {
                match_columns.push(index);
            }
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

        // The decorations are the row's first children and the text comes after them, so a guide or
        // a box is behind the characters the way upstream's `.view-overlays` and `.lines-content`
        // layers are; the caret bar is drawn last, over everything, as `.cursors-layer` is.
        let boxes: Vec<AnyElement> = match_columns
            .iter()
            .map(|column| {
                let left = GUTTER_NUMBER_WIDTH + *column as f32 * paint.advance;
                div()
                    .absolute()
                    .top_0()
                    .left(px(left))
                    .w(px(paint.advance))
                    .h(px(metrics.line_height))
                    .bg(rgb(BRACKET_MATCH_BACKGROUND))
                    .border(px(BRACKET_MATCH_BORDER_WIDTH))
                    .border_color(rgb(BRACKET_MATCH_BORDER))
                    .into_any_element()
            })
            .collect();

        div()
            .relative()
            .h(px(metrics.line_height))
            .flex()
            .items_center()
            .text_size(px(metrics.font_size))
            .text_color(rgb(FG))
            .children(line_highlight)
            .children(guides)
            .children(boxes)
            .child(number)
            .children(fold)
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
        self.reveal_caret(cursor_line, visible, window);
        self.scroll_top = self.scroll_top.min(self.max_scroll_top(visible));
        publish_scroll(&self.scroll_state(visible), &self.buffer().text);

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
        // The document's brackets, from the pass `Buffer::brackets` cached for this text: the token
        // pass colours the brackets with it and the match box looks its pair up in it.
        let brackets = self.buffer_mut().brackets();
        // The decorations every row shares, read once for the frame: `editor.tabSize` for the
        // guides, the caret's own line for the box and the folding control, and the width a row's
        // text occupies - `layoutInfo.contentWidth`, the editor less the gutter and the scrollbar
        // (`editor.scrollbar.verticalScrollbarSize`, which upstream reserves whether or not the
        // buffer is taller than the viewport).
        let text_width = (window.bounds().size.width.as_f32() - EDITOR_X - GUTTER_NUMBER_WIDTH
            - SCROLLBAR_WIDTH)
            .max(1.);
        let paint = LinePaint {
            caret: self.buffer().cursor,
            selection_empty: selection.is_none_or(|selection| selection.is_empty()),
            caret_line: false,
            tab_size: self.config.tab_size(),
            advance,
            active_guide: active_indent_guide(&lines, cursor_line, self.config.tab_size()),
            brackets: brackets.as_ref(),
            text_width,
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
                    LinePaint {
                        caret_line: line == cursor_line,
                        ..paint
                    },
                ));
            }
            used += wrapped.len();
            start += lines[line].len() + 1;
        }
        // The advance rides along with the other metrics: it is the character grid the caret, a click
        // and the indent guides all share, and a probe that has to place a guide needs the number the
        // layout used rather than one read off a glyph.
        publish(format!(
            "{{\"lineHeight\":{},\"fontSize\":{},\"advance\":{},\"tabSize\":{},\"wrap\":{},\"first\":{first},\"rows\":[{}]}}",
            metrics.line_height,
            metrics.font_size,
            advance,
            self.config.tab_size(),
            self.config.word_wrap(),
            counts
                .iter()
                .map(|count| count.to_string())
                .collect::<Vec<_>>()
                .join(",")
        ));

        div()
            .id("editor")
            .relative()
            .flex_1()
            .overflow_hidden()
            .bg(rgb(BG))
            // viewLines.css: `.view-lines` carries `monaco-mouse-cursor-text`, so the pointer is
            // an IBeam over the text and nothing else in the editor inherits it.
            .cursor_text()
            // The wheel scrolls the view by lines and leaves the caret where it is; Ctrl or Cmd
            // with the wheel is the same handler, so it zooms nothing.
            .on_scroll(cx.listener(|workbench, event: &gpui::ScrollEvent, window, cx| {
                let visible = workbench.visible_rows(window, workbench.config.line_height());
                workbench.wheel(event, visible, cx);
            }))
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
                    // A drag of the minimap's slider comes first, for the reason the scrollbar's
                    // does: it is started on the minimap and survives the pointer leaving it.
                    if workbench.minimap.drag.is_some() {
                        if event.pressed_button.is_some() {
                            let visible = workbench.visible_rows(window, workbench.config.line_height());
                            workbench.drag_minimap(event.position.y.as_f32(), visible, cx);
                        } else {
                            workbench.end_minimap_drag(cx);
                        }
                        return;
                    }
                    // A drag of the scrollbar's thumb next: it is started on the bar, and
                    // it survives the pointer leaving the track. A pointer that reaches here with
                    // no button held means the release happened elsewhere, which ends the drag.
                    if workbench.scrolling.drag.is_some() {
                        if event.pressed_button.is_some() {
                            workbench.drag_scrollbar(event.position.y.as_f32(), window, cx);
                        } else {
                            workbench.end_scrollbar_drag(cx);
                        }
                        return;
                    }
                    if workbench.dragging {
                        let (line, column) = workbench.caret_from_point(event.position, window);
                        workbench.extend_to(line, column, cx);
                    }
                },
            ))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|workbench, _event, _window, cx| workbench.end_scrollbar_drag(cx)),
            )
            .children(rows)
            .children(self.minimap(window, cx))
            .children(self.scrollbar_row(visible, cx))
            .into_any_element()
    }

    /// The editor's right column: the vertical scrollbar, scrollableElement.ts's node, and the
    /// overview ruler, which shares the same `editor.scrollbar.verticalScrollbarSize` pixels -
    /// `layoutInfo.overviewRuler` is `{ top: 0, right: 0, width: verticalScrollbarWidth }`.
    ///
    /// The track is as tall as the rows the viewport draws, with a thumb scrollbarState.ts sizes and
    /// places. A press on the thumb drags it, a press on the track jumps to the pointer and drags on
    /// from there. The press stops here so it cannot also put the caret under the pointer - but only
    /// while there is something to scroll, which is `editor.scrollbar.vertical: "auto"`: a buffer
    /// shorter than the viewport draws no slider, and then a press belongs to the editor.
    pub(crate) fn scrollbar_row(&self, visible: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let bar = self.scrollbar(visible);
        if !bar.needed {
            return None;
        }
        let dragging = self.scrolling.drag.is_some();
        let thumb = div()
            .id("scrollbar-thumb")
            .absolute()
            .left_0()
            .top(px(bar.top))
            .w_full()
            .h(px(bar.thumb))
            .rounded(px(SCROLLBAR_THUMB_RADIUS))
            .bg(rgb(if dragging { SCROLLBAR_THUMB_ACTIVE } else { SCROLLBAR_THUMB }))
            // OpenHand over the thumb, ClosedHand while it is dragged: `CursorStyle::OpenHand`
            // and `ClosedHand`, which gpui_web maps to `grab` and `grabbing`.
            .cursor_grab()
            .when(dragging, |element| element.cursor_grabbing())
            // scrollbars.css `.slider:hover`: the hover colour, which is the one thing hovering
            // changes - VS Code does not widen the bar.
            .when(!dragging, |element| {
                element.hover(|element| element.bg(rgb(SCROLLBAR_THUMB_HOVER)))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|workbench, event: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    workbench.press_scrollbar(event.position.y.as_f32(), window, cx);
                }),
            )
            .into_any_element();
        Some(
            div()
                .id("scrollbar")
                .absolute()
                .right_0()
                .top_0()
                .w(px(SCROLLBAR_WIDTH))
                .h(px(bar.track))
                // scrollbars.css sets no cursor on the track or the slider, so VS Code's drag is
                // an arrow; the thumb is the one part a pointer can grab here (`.cursor_grab`,
                // `.cursor_grabbing` while it is dragged), which is what a draggable thing looks
                // like in a browser.
                .cursor_default()
                // A press on the track: jump to the pointer and drag on from there. The thumb's own
                // handler below runs first when the press lands on it, and stops the press there.
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|workbench, event: &gpui::MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        workbench.press_scrollbar(event.position.y.as_f32(), window, cx);
                    }),
                )
                // The ruler is painted first and the slider over it, the order upstream's canvas
                // and its slider are in. Upstream's slider is 40% opaque, so a mark behind it still
                // shows; this spike's slider is solid, so a mark under it is hidden - the one thing
                // opaque rows cannot reproduce, and the reason the ruler is drawn here rather than
                // over the bar, where it would also take the bar's own column.
                .child(self.overview_ruler(visible))
                .child(thumb)
                .into_any_element(),
        )
    }

    /// scrollTopToRevealRange for the caret's own line, minimal (`cursorSurroundingLines` 0): the
    /// line is drawn at the top when it is above the viewport and at the bottom when it is below,
    /// and nothing moves otherwise. It runs only when the caret changed or an edit asked for it,
    /// which is what lets a wheel scroll leave the caret off screen instead of pulling it back.
    fn overview_ruler(&self, visible: usize) -> AnyElement {
        let height = self.scrollbar(visible).track;
        let content = (self.line_count() as f32 * LINE_HEIGHT).max(height).max(1.);
        let ratio = height / content;
        let half = OVERVIEW_RULER_CURSOR_HEIGHT / 2.;
        let (caret_line, _) = self.buffer().line_column();
        // `yCenter` is clamped so the mark cannot hang off either end of the canvas.
        let center = (caret_line as f32 * LINE_HEIGHT * ratio)
            .trunc()
            .clamp(half, (height - half).max(half));
        let lane = ((SCROLLBAR_WIDTH - OVERVIEW_RULER_BORDER_WIDTH) / 3.).floor().max(1.);
        let marks = self.selection.map(|selection| {
            let text = &self.buffer().text;
            let (start, end) = selection.clamped(text);
            let line_of = |offset: usize| text[..offset.min(text.len())].matches('\n').count();
            let first = (line_of(start) as f32 * LINE_HEIGHT * ratio).trunc();
            let last = ((line_of(end) + 1) as f32 * LINE_HEIGHT * ratio).trunc();
            let top = first.min((height - OVERVIEW_RULER_MIN_MARK).max(0.));
            let span = (last - top).max(OVERVIEW_RULER_MIN_MARK).min(height - top);
            div()
                .absolute()
                .top(px(top))
                .left(px(OVERVIEW_RULER_BORDER_WIDTH))
                .w(px(lane))
                .h(px(span))
                .bg(rgb(OVERVIEW_RULER_SELECTION))
                .into_any_element()
        });
        div()
            .id("overview-ruler")
            .absolute()
            .top_0()
            .left_0()
            .w(px(SCROLLBAR_WIDTH))
            .h(px(height))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(OVERVIEW_RULER_BORDER_WIDTH))
                    .h_full()
                    .bg(rgb(OVERVIEW_RULER_BORDER))
                    .into_any_element(),
            )
            .children(marks)
            .child(
                div()
                    .absolute()
                    .top(px(center - half))
                    .left(px(OVERVIEW_RULER_BORDER_WIDTH))
                    .w(px(SCROLLBAR_WIDTH - OVERVIEW_RULER_BORDER_WIDTH))
                    .h(px(OVERVIEW_RULER_CURSOR_HEIGHT))
                    .bg(rgb(OVERVIEW_RULER_CURSOR))
                    .into_any_element(),
            )
            .into_any_element()
    }

    /// scrollTopToRevealRange for the caret's own line, minimal (`cursorSurroundingLines` 0): the
    /// line is drawn at the top when it is above the viewport and at the bottom when it is below,
    /// and nothing moves otherwise. It runs only when the caret changed or an edit asked for it,
    /// which is what lets a wheel scroll leave the caret off screen instead of pulling it back.
    fn reveal_caret(&mut self, cursor_line: usize, visible: usize, window: &Window) {
        if self.scrolling.revealed == Some(self.buffer().cursor) {
            return;
        }
        self.scrolling.revealed = Some(self.buffer().cursor);
        if cursor_line < self.scroll_top {
            self.scroll_top = cursor_line;
        } else {
            // Counted in visual rows, not lines: with `editor.wordWrap` on, one line can take
            // several rows, so a line count does not say whether the caret is on screen. The walk
            // stops as soon as the caret's line fits, which is the smallest scroll that reveals it.
            let mut top = self.scroll_top;
            while top < cursor_line && self.row_offset(window, top, cursor_line) >= visible {
                top += 1;
            }
            self.scroll_top = top;
        }
    }

    /// What the page reads as `globalThis.__rscodeScroll`: the numbers the rows, the thumb and the
    /// status bar are drawn from, so a probe can pair the state with the pixels instead of guessing
    /// them. A canvas has no DOM to inspect, and this is the same bridge `menu.rs` uses.
    fn scroll_state(&self, visible: usize) -> String {
        let bar = self.scrollbar(visible);
        let (line, column) = self.buffer().line_column();
        format!(
            "{{\"scrollTop\":{},\"visibleLines\":{},\"lines\":{},\"caretLine\":{},\"caretColumn\":{},\"undo\":{},\"redo\":{},\"scrollbar\":{{\"needed\":{},\"width\":{},\"track\":{},\"thumb\":{},\"thumbTop\":{}}}}}",
            self.scroll_top,
            visible,
            self.line_count(),
            line,
            column,
            self.buffer().undo.len(),
            self.buffer().redo.len(),
            bar.needed,
            SCROLLBAR_WIDTH,
            bar.track,
            bar.thumb,
            bar.top,
        )
    }
}

// The page side of the viewport seam. `rscodeScroll` hands the numbers and the buffer's text to a
// sink the page installs as `globalThis.__rscodeScrollSink`, and does nothing when there is none -
// the same shape `fs.rs` and `workbench.rs`'s `publish_tabs` use, so a page without a probe pays
// one property read per published frame. The text travels as its own argument rather than inside
// the JSON, so no string has to be escaped on this side of the boundary.
#[wasm_bindgen(inline_js = r#"
const sink = () => (typeof globalThis.__rscodeScrollSink === "function" ? globalThis.__rscodeScrollSink : null);
export function rscodeScroll(state, text) {
  const target = sink();
  if (target) target({ ...JSON.parse(state), text });
}
"#)]
unsafe extern "C" {
    #[wasm_bindgen(js_name = rscodeScroll)]
    fn rscode_scroll(state: &str, text: &str);
}

thread_local! {
    /// The last state handed to the page. Every frame runs a render and the caret's blink redraws
    /// twice a second, so crossing into JavaScript is only worth it when what is on screen changed.
    static PUBLISHED_SCROLL: std::cell::RefCell<Option<(String, String)>> = const { std::cell::RefCell::new(None) };
}

/// Mirrors the viewport into `globalThis.__rscodeScrollSink`, when the page installed one.
fn publish_scroll(state: &str, text: &str) {
    let changed = PUBLISHED_SCROLL.with(|last| {
        let mut last = last.borrow_mut();
        match last.as_ref() {
            Some((published_state, published_text))
                if published_state == state && published_text == text =>
            {
                false
            }
            _ => {
                *last = Some((state.to_string(), text.to_string()));
                true
            }
        }
    });
    if changed {
        rscode_scroll(state, text);
    }
}

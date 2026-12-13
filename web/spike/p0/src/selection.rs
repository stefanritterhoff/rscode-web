//! Selection state and clipboard plumbing for the p0 spike.
//!
//! Two kinds of code live here. [`Selection`] is a pair of byte offsets into a
//! buffer - an anchor that stays put while a caret moves - plus the helpers
//! that turn it into something a row can paint. The clipboard helpers are what
//! the key handler calls: the web platform implements gpui's clipboard trait
//! with `navigator.clipboard.writeText` and `navigator.clipboard.read()`, so
//! the spike goes through `App` and needs no dependency of its own.

use gpui::{App, ClipboardItem, Context};

/// Where a selection starts and where it ends, as byte offsets into a buffer,
/// the same unit as the buffer's caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    /// The end that stays put while the caret moves: where a shift-click or
    /// the first shift-arrow of a run started.
    pub anchor: usize,
    /// The moving end: the buffer caret.
    pub caret: usize,
}

impl Selection {
    pub fn new(anchor: usize, caret: usize) -> Self {
        Self { anchor, caret }
    }

    /// The selection as an ordered range, whichever direction it was made in.
    pub fn range(&self) -> (usize, usize) {
        if self.anchor <= self.caret {
            (self.anchor, self.caret)
        } else {
            (self.caret, self.anchor)
        }
    }

    /// The same range, clamped to character boundaries of `text`, so a stale
    /// selection can never panic on a slice or a `replace_range`.
    pub fn clamped(&self, text: &str) -> (usize, usize) {
        let (start, end) = self.range();
        (floor_boundary(text, start), floor_boundary(text, end))
    }

    /// The buffer text the selection covers, empty when the two ends meet.
    pub fn text<'a>(&self, text: &'a str) -> &'a str {
        let (start, end) = self.clamped(text);
        &text[start..end]
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.caret
    }

    /// Whether a byte of the buffer is inside the selection. The end offset is
    /// exclusive, which is what makes a backwards selection paint the same as
    /// a forwards one.
    pub fn covers(&self, offset: usize) -> bool {
        let (start, end) = self.range();
        start <= offset && offset < end
    }
}

/// The nearest character boundary at or below `offset`.
fn floor_boundary(text: &str, mut offset: usize) -> usize {
    let offset_limit = text.len();
    if offset > offset_limit {
        offset = offset_limit;
    }
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

/// One run of a rendered line: the characters that share a background.
pub struct Run {
    pub text: String,
    /// Painted with the selection colour.
    pub selected: bool,
    /// The block caret sits on this character.
    pub caret: bool,
}

/// Splits one line into runs so the row can paint the selected part with a
/// background. `start` is the line's byte offset in the buffer and `caret` the
/// caret's, when it is on this line; `line` has no trailing newline, so a
/// selection that spans lines simply covers every character of the lines in
/// between.
///
/// A caret with no character to sit on - at the end of a line, or on an empty
/// one - gets a space, which is how the row drew it before there were
/// selections.
pub fn line_runs(
    line: &str,
    start: usize,
    caret: Option<usize>,
    selection: Option<Selection>,
) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for (index, character) in line.char_indices() {
        let offset = start + index;
        let selected = selection.is_some_and(|selection| selection.covers(offset));
        push(&mut runs, character, selected, caret == Some(offset));
    }
    if caret == Some(start + line.len()) {
        push(&mut runs, ' ', false, true);
    }
    runs
}

fn push(runs: &mut Vec<Run>, character: char, selected: bool, caret: bool) {
    if let Some(last) = runs.last_mut() {
        if last.selected == selected && last.caret == caret {
            last.text.push(character);
            return;
        }
    }
    runs.push(Run {
        text: character.to_string(),
        selected,
        caret,
    });
}

/// Puts `text` on the system clipboard.
///
/// On the web this ends up in `navigator.clipboard.writeText`, called
/// synchronously from the key event so the browser still counts the write as
/// user activation; the promise is fire-and-forget, exactly as the platform
/// implementation does it.
pub fn copy(cx: &App, text: &str) {
    if !text.is_empty() {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
    }
}

/// Reads the clipboard and hands its text to `apply` on the main thread.
///
/// The browser's `navigator.clipboard.readText` is asynchronous and
/// permission-gated: the synchronous read on this platform always returns
/// nothing, so the read is started here - still inside the key press, while
/// it counts as user activation - and the result is applied through the
/// callback when it lands. `apply` is not called when the read is refused or
/// the clipboard holds no text, so a paste on an empty clipboard does nothing.
pub fn paste<W: 'static>(
    cx: &Context<W>,
    apply: impl FnOnce(&mut W, &mut Context<W>, String) + 'static,
) {
    let read = cx.read_from_clipboard_async();
    cx.spawn(async move |view, cx| {
        let Ok(Some(item)) = read.await else {
            return;
        };
        let Some(text) = item.text() else {
            return;
        };
        if !text.is_empty() {
            let _ = view.update(cx, |this, cx| apply(this, cx, text));
        }
    })
    .detach();
}

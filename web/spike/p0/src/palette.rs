//! The quick input: the command palette's modes, the rows each mode lists, the fuzzy filter that
//! ranks them, the recently used list and the overlay it draws.
//!
//! VS Code's command palette is one quick input with a provider per prefix
//! (`src/vs/platform/quickinput/common/quickAccess.ts`): `>` is the commands
//! (`AbstractCommandsQuickAccessProvider.PREFIX`), `:` is go to line
//! (`AbstractGotoLineQuickAccessProvider.GO_TO_LINE_PREFIX`) and no prefix is the file picker
//! (`AnythingQuickAccessProvider`). The prefix is part of the input's own value - VS Code shows
//! `>save` in the box and hands `save` to the provider - so [`Palette::value`] holds it whole and
//! [`Palette::mode`] reads it back off the first character. That is what makes typing `>` or `:`
//! at the start of a file query switch modes, the way it does in VS Code.
//!
//! The filter and the order are VS Code's own scorer, ported from the port's Rust
//! (`native/crates/app/src/fuzzy_scorer.rs`, which mirrors `src/vs/base/common/fuzzyScorer.ts`):
//! `scoreFuzzy`'s dynamic program with its contiguous-run bonus, its word-separator bonus and its
//! start-of-target bonus, then `scoreItemFuzzy`'s two thresholds - a label prefix match
//! (`LABEL_PREFIX_SCORE_THRESHOLD`, plus a boost for the shorter label) above any other label
//! match (`LABEL_SCORE_THRESHOLD`). A row is kept only if the query is a subsequence of its
//! label, so the ranking is by how that subsequence is shaped, not by whether it is there.
//!
//! `AbstractCommandsQuickAccessProvider` orders equal scores by their use history
//! (`CommandsHistory`, an LRU) and then by label, which is what [`Workbench::recent`] feeds. The
//! keybinding shown at the right of a row is `keybindingService.lookupKeybinding(commandId)`'s
//! label: here, the accelerator the spike's own `keys.rs` actually answers to, so the palette and
//! the keyboard cannot disagree.
//!
//! The page cannot see a canvas, so [`publish`] mirrors the open palette into
//! `globalThis.__rscodePalette` for a probe to read - the same `inline_js` bridge `fs.rs`,
//! `menu.rs` and `find.rs` use.

use std::cell::RefCell;

use gpui::prelude::*;
use gpui::{AnyElement, Context, div, px, rgb};
use wasm_bindgen::prelude::*;

use crate::theme::*;
use crate::workbench::Workbench;

/// VS Code's quick input is 13px UI text (`quickInput.css`) in 22px rows, over
/// `quickInput.background` - the sidebar's colour - inside a 1px border.
const TEXT: f32 = 13.0;
const ROW: f32 = 22.0;
/// The input row above the list: `quick-input-box`, one row plus its padding.
const INPUT: f32 = 28.0;
/// The 12px either side of a row's text, and of the query.
const PAD_X: f32 = 12.0;
/// Where the panel starts: the 48px of the workbench it floats over, kept from the spike's first
/// palette so the panel does not move under the pointer when it opens.
const TOP: f32 = 48.0;
const WIDTH: f32 = 560.0;
/// How far PageUp/PageDown move. VS Code moves the selection by the rows the list can show; this
/// panel draws every row it has, so a page is the whole list - and a list shorter than a screen
/// therefore lands on its last row, which is what VS Code does too.
const PAGE_ROWS: usize = 30;
/// `CommandsHistory` is an LRU with a bounded length; this many ids is more than the palette can
/// list, so the ranking never runs out of history before the rows do.
const RECENT_MAX: usize = 12;

/// The quick input's provider, chosen by the first character of the value the way
/// `QuickAccessRegistry.getQuickAccessProvider` chooses by prefix. `@` (symbols) and `#` (text
/// search) are providers this spike has nothing behind, so they are not prefixes here and stay in
/// the file query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Commands,
    Files,
    GotoLine,
}

impl Mode {
    /// The prefix Ctrl/Cmd+Shift+P and Ctrl/Cmd+P open the palette with.
    fn prefix(self) -> &'static str {
        match self {
            Mode::Commands => ">",
            Mode::Files => "",
            Mode::GotoLine => ":",
        }
    }

    /// The name `globalThis.__rscodePalette.mode` carries.
    fn name(self) -> &'static str {
        match self {
            Mode::Commands => "commands",
            Mode::Files => "files",
            Mode::GotoLine => "goto",
        }
    }

    /// The input's placeholder, while its value is empty: VS Code's own wording for the provider
    /// (`quickAccess.contribution.ts`, `searchQuickAccess.contribution.ts`,
    /// `gotoLineQuickAccess.ts`). Only the file mode can be empty - the other two start with their
    /// prefix - so this is the only one a user sees, and it is the one that says which prefixes
    /// exist.
    fn placeholder(self) -> &'static str {
        match self {
            Mode::Commands => "Type the name of a command to run.",
            Mode::Files => "Search files by name (append : to go to line or @ to go to symbol)",
            Mode::GotoLine => {
                "Type the line number and optional column to go to (e.g. :42:5 for line 42, column 5)."
            }
        }
    }
}

/// The open quick input as data: the input's whole value, prefix included, and which row Enter
/// would run.
pub(crate) struct Palette {
    pub(crate) value: String,
    pub(crate) index: usize,
}

impl Palette {
    /// The palette as Ctrl/Cmd+Shift+P or Ctrl/Cmd+P leaves it: the mode's prefix in the box and
    /// its first row selected.
    pub(crate) fn open(mode: Mode) -> Self {
        Self {
            value: mode.prefix().to_string(),
            index: 0,
        }
    }

    /// The provider the value names, from its first character.
    pub(crate) fn mode(&self) -> Mode {
        match self.value.chars().next() {
            Some('>') => Mode::Commands,
            Some(':') => Mode::GotoLine,
            _ => Mode::Files,
        }
    }

    /// The value without its prefix: what the provider is handed, `>save` becoming `save`.
    pub(crate) fn filter(&self) -> &str {
        let skip = if self.mode() == Mode::Files { 0 } else { 1 };
        self.value.get(skip..).unwrap_or_default()
    }
}

/// A command the palette can run. Every variant names an entry point the spike already had - a
/// key in `keys.rs` or a row in `menu.rs` - so the palette is a third way to reach it, never a
/// second implementation of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Save,
    Compare,
    Close,
    CloseOthers,
    CloseAll,
    Undo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Find,
    Replace,
    ToggleSidebar,
}

impl Command {
    /// VS Code's command id, which is what `CommandsHistory` records - the title is localised and
    /// may change, the id is what the palette remembers.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Command::Save => "workbench.action.files.save",
            Command::Compare => "workbench.files.action.compareWithSaved",
            Command::Close => "workbench.action.closeActiveEditor",
            Command::CloseOthers => "workbench.action.closeOtherEditors",
            Command::CloseAll => "workbench.action.closeEditorsInGroup",
            Command::ToggleSidebar => "workbench.action.toggleSidebarVisibility",
            Command::Undo => "undo",
            Command::Cut => "editor.action.clipboardCutAction",
            Command::Copy => "editor.action.clipboardCopyAction",
            Command::Paste => "editor.action.clipboardPasteAction",
            Command::SelectAll => "editor.action.selectAll",
            Command::Find => "actions.find",
            Command::Replace => "editor.action.startFindReplaceAction",
        }
    }

    /// The label the palette lists, with the category prefix VS Code's `MenuId.CommandPalette`
    /// registration gives it.
    pub(crate) fn title(self) -> &'static str {
        match self {
            Command::Save => "File: Save",
            // fileActions.contribution.ts: category File, title "Compare Active File with Saved".
            Command::Compare => "File: Compare Active File with Saved",
            // editor.contribution.ts, the CommandPalette registrations: category View.
            Command::Close => "View: Close Editor",
            Command::CloseOthers => "View: Close Other Editors in Group",
            Command::CloseAll => "View: Close All Editors in Group",
            Command::ToggleSidebar => "View: Toggle Primary Side Bar Visibility",
            Command::Undo => "Undo",
            Command::Cut => "Cut",
            Command::Copy => "Copy",
            Command::Paste => "Paste",
            Command::SelectAll => "Select All",
            Command::Find => "Find",
            Command::Replace => "Replace",
        }
    }

    /// The accelerator `keys.rs` answers to for this command, drawn dim at the right edge of the
    /// row; `None` where VS Code ships no default binding either (Close Others, Close All).
    pub(crate) fn keybinding(self) -> Option<&'static str> {
        match self {
            Command::Save => Some("Ctrl+S"),
            Command::Compare => Some("Ctrl+Shift+D"),
            Command::Close => Some("Ctrl+W"),
            Command::ToggleSidebar => Some("Ctrl+B"),
            Command::CloseOthers | Command::CloseAll => None,
            Command::Undo => Some("Ctrl+Z"),
            Command::Cut => Some("Ctrl+X"),
            Command::Copy => Some("Ctrl+C"),
            Command::Paste => Some("Ctrl+V"),
            Command::SelectAll => Some("Ctrl+A"),
            Command::Find => Some("Ctrl+F"),
            Command::Replace => Some("Ctrl+H"),
        }
    }
}

/// What running a row does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Item {
    /// A command, through `Workbench::run_palette_command`.
    Run(Command),
    /// A file of the folder, through `Workbench::open`: the entry point a click in the explorer
    /// takes.
    Open(usize),
    /// A line and column the caret goes to, 0-based, through `Workbench::goto_line`.
    Goto { line: usize, column: usize },
    /// The go-to-line prompt: the input names no line yet, so Enter does nothing - VS Code's
    /// accept returns early on an item with no line number.
    Prompt,
}

/// One line of the list: its label, the accelerator drawn at its right, and what a click or Enter
/// runs. `score` and `recent` are the sort keys and never drawn.
pub(crate) struct Row {
    pub(crate) label: String,
    pub(crate) keybinding: Option<&'static str>,
    pub(crate) item: Item,
    score: i32,
    /// Where the item sits in the recently used list; `usize::MAX` when it was never run.
    recent: usize,
}

impl Row {
    fn new(label: impl Into<String>, keybinding: Option<&'static str>, item: Item) -> Self {
        Self {
            label: label.into(),
            keybinding,
            item,
            score: 0,
            recent: usize::MAX,
        }
    }
}

// ---- VS Code's fuzzy scorer -------------------------------------------------------------------
//
// A port of `scoreFuzzy` and the label half of `scoreItemFuzzy` from
// native/crates/app/src/fuzzy_scorer.rs, which is `src/vs/base/common/fuzzyScorer.ts`. Every
// constant and every bonus is upstream's; the only change is that the matched positions are not
// returned, because the spike's rows draw the label plain instead of emphasising the match.

const NO_MATCH: i32 = 0;
/// `LABEL_PREFIX_SCORE_THRESHOLD`: a query that is a prefix of the label outranks every match that
/// is not, whatever its other bonuses came to.
const LABEL_PREFIX_SCORE_THRESHOLD: i32 = 1 << 17;
/// `LABEL_SCORE_THRESHOLD`: any match in the label alone outranks a match that had to reach into
/// the description. No row here has a description, so it only lifts label matches off zero.
const LABEL_SCORE_THRESHOLD: i32 = 1 << 16;

/// `prepareQuery`'s normalisation: whitespace, the `*` wildcard, `"` and the ellipsis are dropped
/// before matching, so `>file save` and `>filesave` are the same query.
fn normalize(query: &str) -> String {
    query
        .chars()
        .filter(|character| !matches!(character, '*' | '\u{2026}' | '"') && !is_js_whitespace(*character))
        .collect()
}

/// JavaScript's `\s`, which is what upstream's filter uses - `char::is_whitespace` is the same set
/// apart from U+0085, which `\s` does not cover, and the byte order mark, which it does.
fn is_js_whitespace(character: char) -> bool {
    (character.is_whitespace() && character != '\u{85}') || character == '\u{feff}'
}

fn lower(character: char) -> char {
    character.to_lowercase().next().unwrap_or(character)
}

/// `consider_as_equal`: a path separator matches the other one.
fn consider_as_equal(a: char, b: char) -> bool {
    a == b || (matches!(a, '/' | '\\') && matches!(b, '/' | '\\'))
}

/// `scoreSeparatorAtPos`: how much a character in front of a match says it starts a word.
fn score_separator_at_pos(character: char) -> i32 {
    match character {
        '/' | '\\' => 5,
        '_' | '-' | '.' | ' ' | '\'' | '"' | ':' => 4,
        _ => 0,
    }
}

/// `computeCharScore`: whether the query's character matches this one, and how good a place in the
/// label it is - a contiguous run, an exact case, the start of the label, the start of a word, or
/// a camel case hump.
fn char_score(query_lower_char: char, query_char: char, target: &[char], target_lower: &[char], target_index: usize, sequence: i32) -> i32 {
    if !consider_as_equal(query_lower_char, target_lower[target_index]) {
        return NO_MATCH;
    }
    let mut score = 1;
    // A run of up to three matching characters is worth 6 each, the rest 3.
    if sequence > 0 {
        score += sequence.min(3) * 6 + (sequence - 3).max(0) * 3;
    }
    if query_char == target[target_index] {
        score += 1;
    }
    if target_index == 0 {
        score += 8;
    } else {
        let separator = score_separator_at_pos(target[target_index - 1]);
        if separator > 0 {
            score += separator;
        } else if target[target_index].is_ascii_uppercase() && sequence == 0 {
            // Only outside a run: NPE boosts NullPointerException, HTTP does not boost HTTP.
            score += 2;
        }
    }
    score
}

/// `scoreFuzzy`: the best score for the query as a subsequence of the target, by the same
/// query-rows-by-target-columns table upstream fills - each cell keeps the best score so far and
/// the length of the run ending there. `allowNonContiguousMatches` is always true here, which is
/// what `AnythingQuickAccessProvider` passes and what makes a scattered subsequence match at all;
/// with it upstream's extra "the rest of the target starts with the query" test is vacuous, so it
/// is not repeated.
fn score_fuzzy(target: &str, query: &str) -> i32 {
    if target.is_empty() || query.is_empty() {
        return NO_MATCH;
    }
    let target: Vec<char> = target.chars().collect();
    let query: Vec<char> = query.chars().collect();
    if target.len() < query.len() {
        return NO_MATCH;
    }
    let target_lower: Vec<char> = target.iter().copied().map(lower).collect();
    let query_lower: Vec<char> = query.iter().copied().map(lower).collect();
    let (query_length, target_length) = (query.len(), target.len());
    let mut scores = vec![0i32; query_length * target_length];
    let mut matches = vec![0i32; query_length * target_length];
    for query_index in 0..query_length {
        let offset = query_index * target_length;
        for target_index in 0..target_length {
            let current = offset + target_index;
            let left_score = if target_index > 0 { scores[current - 1] } else { 0 };
            let diagonal = (query_index > 0 && target_index > 0).then(|| current - target_length - 1);
            let diagonal_score = diagonal.map_or(0, |index| scores[index]);
            let sequence = diagonal.map_or(0, |index| matches[index]);
            // Past the first query character only a cell with a diagonal score may match, so the
            // query matches in order: "de" on "ede" cannot take the first "e".
            let score = if diagonal_score == 0 && query_index > 0 {
                NO_MATCH
            } else {
                char_score(query_lower[query_index], query[query_index], &target, &target_lower, target_index, sequence)
            };
            if score != NO_MATCH && diagonal_score + score >= left_score {
                matches[current] = sequence + 1;
                scores[current] = diagonal_score + score;
            } else {
                matches[current] = NO_MATCH;
                scores[current] = left_score;
            }
        }
    }
    scores[query_length * target_length - 1]
}

/// `matchesPrefix`: the query is the label's own beginning, ignoring case.
fn matches_prefix(query: &str, label: &str) -> bool {
    let query: Vec<char> = query.chars().collect();
    let label: Vec<char> = label.chars().collect();
    !query.is_empty()
        && label.len() >= query.len()
        && query.iter().zip(&label).all(|(a, b)| consider_as_equal(*a, *b) || lower(*a) == lower(*b))
}

/// `scoreItemFuzzy` for an item with no description: a prefix match at
/// `LABEL_PREFIX_SCORE_THRESHOLD` plus a boost for the label it eats up (so "window" prefers
/// `window.ts` over `windowActions.ts`), any other match at `LABEL_SCORE_THRESHOLD`.
fn item_score(label: &str, query: &str) -> i32 {
    let label_score = score_fuzzy(label, query);
    if label_score == NO_MATCH {
        return NO_MATCH;
    }
    if matches_prefix(query, label) {
        let boost = (query.chars().count() as f64 / label.chars().count().max(1) as f64 * 100.).round() as i32;
        LABEL_PREFIX_SCORE_THRESHOLD + boost + label_score
    } else {
        LABEL_SCORE_THRESHOLD + label_score
    }
}

/// `compareItemsByScore` for rows, with `scoreItemFuzzy`'s `NO_MATCH` meaning "not a match at all"
/// and so dropped: the better score first; at equal scores the more recently used item, which is
/// `AbstractCommandsQuickAccessProvider`'s own tiebreak; then the label, which is its last resort.
fn rank(rows: &mut Vec<Row>, query: &str) {
    let query = normalize(query);
    if query.is_empty() {
        for row in rows.iter_mut() {
            row.score = 0;
        }
    } else {
        for row in rows.iter_mut() {
            row.score = item_score(&row.label, &query);
        }
        rows.retain(|row| row.score != NO_MATCH);
    }
    rows.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.recent.cmp(&b.recent))
            .then_with(|| a.label.cmp(&b.label))
    });
}

// ---- The page's bridge ------------------------------------------------------------------------

// A canvas has no DOM to inspect, so the open palette is mirrored into one global a probe can
// read; `null` is a closed palette. `inline_js` for the reason `fs.rs` gives.
#[wasm_bindgen(inline_js = r#"
export function rscodePublishPalette(json) { globalThis.__rscodePalette = JSON.parse(json); }
"#)]
unsafe extern "C" {
    #[wasm_bindgen(js_name = rscodePublishPalette)]
    fn rscode_publish_palette(json: &str);
}

thread_local! {
    /// The last payload handed to the page: `render` publishes every frame, and crossing into
    /// JavaScript is only worth it when what is on screen changed - the cache `menu.rs` keeps.
    static PUBLISHED: RefCell<Option<String>> = const { RefCell::new(None) };
}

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
        rscode_publish_palette(&payload);
    }
}

/// A string as a JSON literal: file names are the user's own and can hold a quote or a backslash,
/// and the page parses the payload as JSON.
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

impl Workbench {
    /// Ctrl/Cmd+Shift+P (`Mode::Commands`) and Ctrl/Cmd+P (`Mode::Files`, and `Mode::GotoLine` for
    /// nothing: `:` is typed). Only one overlay is ever open, so the menu, the find widget and the
    /// diff view are closed here, the way each of them closes the palette.
    pub(crate) fn open_palette(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.menu = None;
        self.close_find(cx);
        self.close_diff(cx);
        self.palette = Some(Palette::open(mode));
        cx.notify();
    }

    /// The commands this workbench can run right now. VS Code hides a command whose precondition
    /// fails (an editor action with no editor open, `EditorGroupEditorsCountContext.notEqualsTo
    /// ('1')` on Close Others), which is the split here: everything but Save needs a tab, and
    /// Close Others needs more than one.
    pub(crate) fn palette_commands(&self) -> Vec<Command> {
        // Toggle Side Bar is a view action, not an editor one: `layoutActions.ts` registers it with no
        // `when` of its own, so it is listed with or without a tab.
        let mut commands = vec![Command::Save, Command::ToggleSidebar];
        if self.has_tab() {
            commands.push(Command::Compare);
            commands.push(Command::Find);
            commands.push(Command::Replace);
            commands.push(Command::Undo);
            commands.push(Command::Cut);
            commands.push(Command::Copy);
            commands.push(Command::Paste);
            commands.push(Command::SelectAll);
            commands.push(Command::Close);
            if self.tabs().len() > 1 {
                commands.push(Command::CloseOthers);
            }
            commands.push(Command::CloseAll);
        }
        commands
    }

    /// The rows of the open palette, in the order they are drawn: the mode's items, filtered by
    /// the query and sorted by VS Code's own score.
    pub(crate) fn palette_rows(&self) -> Vec<Row> {
        let Some(palette) = self.palette.as_ref() else {
            return Vec::new();
        };
        match palette.mode() {
            Mode::Commands => {
                let mut rows: Vec<Row> = self
                    .palette_commands()
                    .into_iter()
                    .map(|command| {
                        let mut row = Row::new(command.title(), command.keybinding(), Item::Run(command));
                        row.recent = self
                            .recent
                            .iter()
                            .position(|id| id == command.id())
                            .unwrap_or(usize::MAX);
                        row
                    })
                    .collect();
                rank(&mut rows, palette.filter());
                rows
            }
            Mode::Files => {
                let mut rows: Vec<Row> = self
                    .files
                    .iter()
                    .enumerate()
                    .map(|(index, file)| Row::new(file.name.clone(), None, Item::Open(index)))
                    .collect();
                rank(&mut rows, palette.filter());
                rows
            }
            Mode::GotoLine => vec![self.goto_row(palette.filter())],
        }
    }

    /// The one row go to line lists: VS Code draws the prompt for what is not a position yet and
    /// the position it would jump to otherwise (`AbstractGotoLineQuickAccessProvider
    /// .parsePosition`), so the row is the input's own reading of itself.
    fn goto_row(&self, filter: &str) -> Row {
        let text = filter.trim();
        // `line,col`, `line:col` and `line#col` are all positions; `::<offset>` is a character
        // offset, which this spike has no surface for, so it reads as a line here.
        let parts: Vec<&str> = text.split([',', ':', '#']).collect();
        let lines = self.buffer().text.split('\n').count().max(1) as i32;
        let Some(line_number) = parts.first().and_then(|part| part.trim().parse::<i32>().ok()) else {
            return Row::new(
                format!("Type a line number to go to (from 1 to {lines})."),
                None,
                Item::Prompt,
            );
        };
        // A negative line counts back from the end, and the result is clipped to the buffer,
        // exactly as upstream clips it.
        let line_number = if line_number >= 0 { line_number } else { (lines + 1) + line_number };
        let line = line_number.clamp(1, lines);
        let line_length = self.buffer().line_length(line as usize - 1);
        let max_column = (line_length + 1) as i32;
        let column = match parts.get(1).and_then(|part| part.trim().parse::<i32>().ok()) {
            Some(column) => column,
            None => {
                return Row::new(
                    format!("Press 'Enter' to go to line {line} or enter colon : to add a column number."),
                    None,
                    Item::Goto { line: line as usize - 1, column: 0 },
                );
            }
        };
        let column = if column >= 0 { column } else { max_column + column };
        let column = column.clamp(1, max_column);
        Row::new(
            format!("Press 'Enter' to go to line {line} at column {column}."),
            None,
            Item::Goto { line: line as usize - 1, column: column as usize - 1 },
        )
    }

    /// One keystroke's worth of text into the input, and the selection back to the first row -
    /// VS Code re-selects the first item when the filter changes.
    pub(crate) fn palette_type(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(palette) = self.palette.as_mut() {
            palette.value.push_str(text);
            palette.index = 0;
            cx.notify();
        }
    }

    /// Backspace in the input: one character off the end, which can take the palette back out of a
    /// prefix mode the way it does in VS Code.
    pub(crate) fn palette_backspace(&mut self, cx: &mut Context<Self>) {
        if let Some(palette) = self.palette.as_mut() {
            palette.value.pop();
            palette.index = 0;
            cx.notify();
        }
    }

    /// Up and Down (by one) and PageUp and PageDown (by a page): the selection moves and stays
    /// inside the list, which is what VS Code's quick pick does - it does not wrap.
    pub(crate) fn palette_step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let count = self.palette_rows().len();
        if count == 0 {
            return;
        }
        if let Some(palette) = self.palette.as_mut() {
            let index = (palette.index as isize + delta).clamp(0, count as isize - 1) as usize;
            if index != palette.index {
                palette.index = index;
                cx.notify();
            }
        }
    }

    /// How far a page goes: as many rows as the list shows, which for a list shorter than a screen
    /// is all of them.
    pub(crate) fn palette_page(&self) -> isize {
        self.palette_rows().len().min(PAGE_ROWS) as isize
    }

    /// The pointer resting on a row selects it, the way it moves the quick pick's active item -
    /// drawn in `list.activeSelectionBackground`, not the accent colour.
    pub(crate) fn palette_hover(&mut self, position: usize, cx: &mut Context<Self>) {
        let count = self.palette_rows().len();
        if let Some(palette) = self.palette.as_mut() {
            if position < count && palette.index != position {
                palette.index = position;
                cx.notify();
            }
        }
    }

    /// Enter, and a click on a row: the palette closes first, so a command that opens another
    /// overlay cannot be closed again by the one it was run from.
    pub(crate) fn palette_accept(&mut self, position: usize, cx: &mut Context<Self>) {
        let item = self.palette_rows().get(position).map(|row| row.item);
        if let Some(item) = item {
            self.run_item(item, cx);
        }
    }

    fn run_item(&mut self, item: Item, cx: &mut Context<Self>) {
        self.palette = None;
        match item {
            Item::Run(command) => self.run_palette_command(command, cx),
            Item::Open(index) => self.open(index, cx),
            Item::Goto { line, column } => self.goto_line(line, column, cx),
            // Enter on the prompt row: no line was named, so there is nowhere to go.
            Item::Prompt => {}
        }
        cx.notify();
    }

    /// Runs one command through the entry point its accelerator uses, and records the run so the
    /// next palette ranks it up.
    fn run_palette_command(&mut self, command: Command, cx: &mut Context<Self>) {
        self.remember(command.id());
        match command {
            Command::Save => self.save(cx),
            Command::Compare => self.open_diff(cx),
            Command::Find => self.open_find(false, cx),
            Command::Replace => self.open_find(true, cx),
            Command::ToggleSidebar => self.toggle_sidebar(cx),
            Command::Undo => self.undo(cx),
            Command::Cut => self.clip(cx, true),
            Command::Copy => self.clip(cx, false),
            Command::Paste => self.paste(cx),
            Command::SelectAll => self.select_all(cx),
            Command::Close => {
                let index = self.active;
                self.close(index, cx);
            }
            Command::CloseOthers => {
                let index = self.active;
                self.close_others(index, cx);
            }
            Command::CloseAll => self.close_all(cx),
        }
    }

    /// `CommandsHistory.push`: the id goes to the front of an LRU of bounded length, once.
    fn remember(&mut self, id: &str) {
        self.recent.retain(|kept| kept != id);
        self.recent.insert(0, id.to_string());
        self.recent.truncate(RECENT_MAX);
    }

    /// Go to line: the caret moves to a 0-based line and character column, which is what
    /// `editor.setSelection` does on accept. The editor's own scroll-into-view follows the caret
    /// on the next frame, so the line lands in the middle of nothing it is not already showing.
    pub(crate) fn goto_line(&mut self, line: usize, column: usize, cx: &mut Context<Self>) {
        if !self.has_tab() {
            return;
        }
        let last = self.buffer().text.split('\n').count().saturating_sub(1);
        self.selection = None;
        self.set_caret(line.min(last), column, cx);
        cx.notify();
    }

    /// What the page reads as `globalThis.__rscodePalette`, or null while none is open.
    fn palette_state(&self) -> String {
        let Some(palette) = self.palette.as_ref() else {
            return "null".to_string();
        };
        let rows = self.palette_rows();
        let index = palette.index.min(rows.len().saturating_sub(1));
        let listed: Vec<String> = rows
            .iter()
            .map(|row| {
                format!(
                    "{{\"label\":{},\"keybinding\":{}}}",
                    json_string(&row.label),
                    match row.keybinding {
                        Some(text) => json_string(text),
                        None => "null".to_string(),
                    }
                )
            })
            .collect();
        let selected = rows
            .get(index)
            .map(|row| json_string(&row.label))
            .unwrap_or_else(|| "null".to_string());
        format!(
            "{{\"mode\":\"{}\",\"value\":{},\"filter\":{},\"index\":{index},\"selected\":{selected},\"rows\":[{}]}}",
            palette.mode().name(),
            json_string(&palette.value),
            json_string(palette.filter()),
            listed.join(",")
        )
    }

    /// The quick input, drawn over the workbench: a scrim that closes it on a press, the input row
    /// with the value - prefix included - and the rows below it.
    pub(crate) fn palette_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        publish(self.palette_state());
        let palette = self.palette.as_ref()?;
        let rows = self.palette_rows();
        let selected = palette.index.min(rows.len().saturating_sub(1));
        let mode = palette.mode();
        let value = palette.value.clone();
        // The box draws the value, and the provider's placeholder while the value is empty - which
        // only the file mode reaches, because the other two are opened with their prefix.
        let (shown, dim) = if value.is_empty() {
            (mode.placeholder().to_string(), true)
        } else {
            (value, false)
        };

        let mut drawn: Vec<AnyElement> = Vec::with_capacity(rows.len());
        for (position, row) in rows.iter().enumerate() {
            let active = position == selected;
            let keybinding = row.keybinding;
            drawn.push(
                div()
                    .id(("palette-row", position))
                    .h(px(ROW))
                    .px(px(PAD_X))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .text_size(px(TEXT))
                    .when(active, |element| element.bg(rgb(BG_SELECTED)))
                    .text_color(rgb(if active { FG } else { FG_DIM }))
                    // list.css: a row of a list with mouse support is `cursor: pointer`, which
                    // the quick pick's rows are - a click accepts the row.
                    .cursor_pointer()
                    .child(row.label.clone())
                    .child(match keybinding {
                        Some(text) => div()
                            .text_color(rgb(FG_DIM))
                            .child(text)
                            .into_any_element(),
                        None => div().into_any_element(),
                    })
                    .on_mouse_move(cx.listener(move |workbench, _event, _window, cx| {
                        workbench.palette_hover(position, cx);
                    }))
                    .on_click(cx.listener(move |workbench, _event, _window, cx| {
                        workbench.palette_accept(position, cx);
                    }))
                    .into_any_element(),
            );
        }

        Some(
            div()
                .id("palette")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                // A press outside the panel dismisses it and does not reach what is under it, the
                // way VS Code's quick input closes on a click elsewhere.
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|workbench, _event: &gpui::MouseDownEvent, _window, cx| {
                        workbench.palette = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .bg(rgb(0x000000))
                        .opacity(0.35),
                )
                .child(
                    div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .child(div().h(px(TOP)))
                        .child(
                            div()
                                .id("palette-panel")
                                .w(px(WIDTH))
                                .bg(rgb(BG_PALETTE))
                                .border_1()
                                .border_color(rgb(BORDER))
                                .flex()
                                .flex_col()
                                // A press inside the panel belongs to the panel: it must not
                                // reach the scrim that closes it.
                                .occlude()
                                .child(
                                    div()
                                        .h(px(INPUT))
                                        .px(px(PAD_X))
                                        .flex()
                                        .items_center()
                                        // The quick input's own field, an `<input>` upstream.
                                        .cursor_text()
                                        .text_size(px(TEXT))
                                        .text_color(rgb(if dim { FG_DIM } else { FG }))
                                        .child(shown),
                                )
                                .children(drawn),
                        ),
                )
                .into_any_element(),
        )
    }
}

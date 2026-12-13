use std::borrow::Cow;
use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Application, Bounds, Context, FocusHandle, HighlightStyle, KeyDownEvent,
    MouseButton, Point, Render, StyledText, Window, WindowBounds, WindowOptions, div, font, px, rgb,
    size,
};
use gpui_web::{WebBackendPreference, WebPlatform};

mod fs;
mod selection;
mod syntax;

use selection::Selection;

const LINE_HEIGHT: f32 = 20.0;
const CHROME_HEIGHT: f32 = 78.0;
const EDITOR_X: f32 = 238.0;
const EDITOR_Y: f32 = 56.0;
const GUTTER_WIDTH: f32 = 64.0;
const FONT_SIZE: f32 = 12.0;
const BG: u32 = 0x1e1e1e;
const BG_BAR: u32 = 0x323233;
const BG_SIDE: u32 = 0x252526;
const BG_TAB_ACTIVE: u32 = 0x1e1e1e;
const BG_TAB_IDLE: u32 = 0x2d2d2d;
const BG_ACTIVE_ROW: u32 = 0x37373d;
const BG_PALETTE: u32 = 0x252526;
const BG_SELECTED: u32 = 0x094771;
const BORDER: u32 = 0x454545;
const FG: u32 = 0xd4d4d4;
const FG_DIM: u32 = 0x858585;
const FG_GUTTER: u32 = 0x6e7681;
const ACCENT: u32 = 0x007acc;
const CARET: u32 = 0x264f78;

// The storage seam. The page opens the folder and reads its files before `init()`, so
// these four are the only places that reach it: `load_text`/`load_index` read the listing
// the page prepared, `save_text` writes one buffer back through its file handle. There is
// no index to keep any more - the folder listing is the index - so `save_index` stays as
// the call site it always had and does nothing.
fn save_text(name: &str, text: &str) {
    fs::write(name, text);
}

fn load_text(name: &str) -> Option<String> {
    fs::read(name)
}

fn save_index(_names: &[String]) {}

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

fn load_index() -> Option<Vec<String>> {
    fs::names()
}

struct Buffer {
    name: String,
    text: String,
    cursor: usize,
    undo: Vec<(String, usize)>,
}

impl Buffer {
    fn new(name: &str, text: &str) -> Self {
        Self {
            name: name.to_string(),
            text: text.to_string(),
            cursor: 0,
            undo: Vec::new(),
        }
    }

    fn persist(&self) {
        save_text(&self.name, &self.text);
    }

    fn line_column(&self) -> (usize, usize) {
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

    fn line_start(&self, line: usize) -> usize {
        let mut at = 0;
        for _ in 0..line {
            match self.text[at..].find('\n') {
                Some(offset) => at += offset + 1,
                None => return at,
            }
        }
        at
    }

    fn line_length(&self, line: usize) -> usize {
        let start = self.line_start(line);
        self.text[start..]
            .find('\n')
            .unwrap_or(self.text.len() - start)
    }

    fn snapshot(&mut self) {
        self.undo.push((self.text.clone(), self.cursor));
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
    }

    fn revert(&mut self) -> bool {
        match self.undo.pop() {
            Some((text, cursor)) => {
                self.text = text;
                self.cursor = cursor.min(self.text.len());
                true
            }
            None => false,
        }
    }

    fn insert(&mut self, text: &str) {
        self.text.insert_str(self.cursor, text);
        self.cursor += text.len();
    }

    fn backspace(&mut self) {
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

    fn delete(&mut self) {
        if let Some((offset, character)) = self.text[self.cursor..].char_indices().next() {
            let from = self.cursor + offset;
            self.text.replace_range(from..from + character.len_utf8(), "");
        }
    }

    fn step(&mut self, forward: bool) {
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

    fn move_line(&mut self, forward: bool) {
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

    fn home(&mut self) {
        let (line, _) = self.line_column();
        self.cursor = self.line_start(line);
    }

    fn end(&mut self) {
        let (line, _) = self.line_column();
        self.cursor = self.line_start(line) + self.line_length(line);
    }

    fn syntax(&self) -> syntax::Language {
        syntax::Language::from_name(&self.name)
    }

    fn language(&self) -> &'static str {
        self.syntax().name()
    }
}

#[derive(Clone, Copy)]
enum Action {
    Save,
    Reset,
    Open(usize),
}

struct Palette {
    query: String,
    index: usize,
}

struct Workbench {
    files: Vec<Buffer>,
    active: usize,
    focus: FocusHandle,
    scroll_top: usize,
    saved: bool,
    palette: Option<Palette>,
    /// Where the last shift-click or shift-arrow left the anchor, if one is
    /// still being extended.
    selection: Option<Selection>,
    /// Set between a press on the editor and the button coming back up, so a
    /// pointer move in between extends the selection like a drag.
    dragging: bool,
}

impl Workbench {
    fn defaults() -> Vec<Buffer> {
        vec![
            Buffer::new(
                "main.rs",
                "fn main() {\n    // one canvas, one text system\n    let greeting = \"rscode on gpui_web\";\n    let answer = 42;\n    println!(\"{greeting} {answer}\");\n}\n",
            ),
            Buffer::new(
                "buffer.rs",
                "pub struct Buffer {\n    text: String,\n    cursor: usize,\n}\n\nimpl Buffer {\n    pub fn len(&self) -> usize {\n        self.text.len()\n    }\n}\n",
            ),
            Buffer::new(
                "README.md",
                "# rscode-web\n\nThe web target of RSCode, ported from `native/` to the browser.\n\n<!-- three buffers, one canvas, one set of colours -->\n\n- [x] P0: a view on a canvas\n- [x] tabs, explorer and a gutter\n- [x] edits survive a reload\n- [x] command palette\n- [ ] open a real folder\n",
            ),
            Buffer::new(
                "Cargo.toml",
                "[package]\nname = \"rscode-web-p0\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n# one canvas through WebGL2\n[dependencies]\nwasm-bindgen = \"0.2\"\n\n[profile.release]\nopt-level = \"s\"\nlto = true\ncodegen-units = 1\n",
            ),
        ]
    }

    fn new(cx: &mut Context<Self>) -> Self {
        let files = match load_index() {
            Some(names) => names
                .iter()
                .map(|name| Buffer::new(name, &load_text(name).unwrap_or_default()))
                .collect::<Vec<_>>(),
            None => {
                let defaults = Self::defaults();
                for file in &defaults {
                    file.persist();
                }
                save_index(&defaults.iter().map(|file| file.name.clone()).collect::<Vec<_>>());
                defaults
            }
        };
        Self {
            files,
            active: 0,
            focus: cx.focus_handle(),
            scroll_top: 0,
            saved: true,
            palette: None,
            selection: None,
            dragging: false,
        }
    }

    fn buffer(&self) -> &Buffer {
        &self.files[self.active]
    }

    fn buffer_mut(&mut self) -> &mut Buffer {
        &mut self.files[self.active]
    }

    fn persist(&self) {
        for file in &self.files {
            file.persist();
        }
        save_index(&self.files.iter().map(|file| file.name.clone()).collect::<Vec<_>>());
    }

    fn edit(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Buffer)) {
        self.selection = None;
        self.buffer_mut().snapshot();
        change(self.buffer_mut());
        self.saved = false;
        cx.notify();
    }

    /// One undoable step: `text` replaces the selection, or goes in at the
    /// caret when nothing is selected.
    fn replace(&mut self, cx: &mut Context<Self>, text: &str) {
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
    fn erase(&mut self, cx: &mut Context<Self>, motion: impl FnOnce(&mut Buffer)) {
        if self.selection.is_some_and(|selection| !selection.is_empty()) {
            self.replace(cx, "");
        } else {
            self.edit(cx, motion);
        }
    }

    /// Moves the caret. `extend` keeps the anchor where the previous selection
    /// started, which is what makes shift-arrows grow a selection one step at a
    /// time in either direction.
    fn move_caret(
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
    fn press(&mut self, line: usize, column: usize, shift: bool, cx: &mut Context<Self>) {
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
    fn extend_to(&mut self, line: usize, column: usize, cx: &mut Context<Self>) {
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
    fn clip(&mut self, cx: &mut Context<Self>, cut: bool) {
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
    fn paste(&mut self, cx: &mut Context<Self>) {
        selection::paste(cx, |workbench, cx, text| workbench.replace(cx, &text));
    }

    fn open(&mut self, index: usize, cx: &mut Context<Self>) {
        self.active = index.min(self.files.len().saturating_sub(1));
        self.saved = true;
        self.scroll_top = 0;
        self.selection = None;
        cx.notify();
    }

    fn commands(&self) -> Vec<(String, Action)> {
        let mut commands = vec![
            ("File: Save".to_string(), Action::Save),
            ("File: Reset Workspace".to_string(), Action::Reset),
        ];
        for (index, file) in self.files.iter().enumerate() {
            commands.push((format!("Go to File: {}", file.name), Action::Open(index)));
        }
        commands
    }

    fn matches(&self) -> Vec<(String, Action)> {
        let query = self
            .palette
            .as_ref()
            .map(|palette| palette.query.to_lowercase())
            .unwrap_or_default();
        self.commands()
            .into_iter()
            .filter(|(label, _)| label.to_lowercase().contains(&query))
            .collect()
    }

    fn run(&mut self, action: Action, cx: &mut Context<Self>) {
        match action {
            Action::Save => {
                self.persist();
                self.saved = true;
            }
            Action::Reset => {
                self.files = Self::defaults();
                self.active = 0;
                self.scroll_top = 0;
                self.saved = true;
                self.persist();
            }
            Action::Open(index) => {
                self.open(index, cx);
            }
        }
        self.palette = None;
        cx.notify();
    }

    fn on_palette_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        match keystroke.key.as_str() {
            "escape" => {
                self.palette = None;
                cx.notify();
            }
            "enter" => {
                let index = self.palette.as_ref().map(|palette| palette.index).unwrap_or(0);
                let action = self.matches().get(index).map(|(_, action)| *action);
                if let Some(action) = action {
                    self.run(action, cx);
                }
            }
            "up" => {
                if let Some(palette) = self.palette.as_mut() {
                    palette.index = palette.index.saturating_sub(1);
                }
                cx.notify();
            }
            "down" => {
                let count = self.matches().len();
                if let Some(palette) = self.palette.as_mut() {
                    if palette.index + 1 < count {
                        palette.index += 1;
                    }
                }
                cx.notify();
            }
            "backspace" => {
                if let Some(palette) = self.palette.as_mut() {
                    palette.query.pop();
                    palette.index = 0;
                }
                cx.notify();
            }
            "space" => {
                if let Some(palette) = self.palette.as_mut() {
                    palette.query.push(' ');
                    palette.index = 0;
                }
                cx.notify();
            }
            _ => {
                if let Some(text) = &keystroke.key_char {
                    if !keystroke.modifiers.control && !keystroke.modifiers.platform {
                        let text = text.clone();
                        if let Some(palette) = self.palette.as_mut() {
                            palette.query.push_str(&text);
                            palette.index = 0;
                        }
                        cx.notify();
                    }
                }
            }
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.on_palette_key(event, cx);
            return;
        }

        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        let extend = modifiers.shift;
        match keystroke.key.as_str() {
            "backspace" => self.erase(cx, |buffer| buffer.backspace()),
            "delete" => self.erase(cx, |buffer| buffer.delete()),
            "left" => self.move_caret(cx, extend, |buffer| buffer.step(false)),
            "right" => self.move_caret(cx, extend, |buffer| buffer.step(true)),
            "up" => self.move_caret(cx, extend, |buffer| buffer.move_line(false)),
            "down" => self.move_caret(cx, extend, |buffer| buffer.move_line(true)),
            "home" => self.move_caret(cx, extend, |buffer| buffer.home()),
            "end" => self.move_caret(cx, extend, |buffer| buffer.end()),
            "enter" => self.replace(cx, "\n"),
            "tab" => self.replace(cx, "    "),
            "space" => self.replace(cx, " "),
            "c" if modifiers.platform || modifiers.control => self.clip(cx, false),
            "x" if modifiers.platform || modifiers.control => self.clip(cx, true),
            "v" if modifiers.platform || modifiers.control => self.paste(cx),
            "s" if modifiers.platform || modifiers.control => {
                self.persist();
                self.saved = true;
                cx.notify();
            }
            "p" if (modifiers.platform || modifiers.control) && modifiers.shift => {
                self.palette = Some(Palette {
                    query: String::new(),
                    index: 0,
                });
                cx.notify();
            }
            "z" if modifiers.platform || modifiers.control => {
                if self.buffer_mut().revert() {
                    self.saved = false;
                    cx.notify();
                }
            }
            _ => {
                if let Some(text) = &keystroke.key_char {
                    if !modifiers.control && !modifiers.platform {
                        let text = text.clone();
                        self.replace(cx, &text);
                    }
                }
            }
        }
    }

    fn caret_from_point(&self, point: Point<gpui::Pixels>, window: &Window) -> (usize, usize) {
        let text_system = window.text_system();
        let advance = text_system
            .em_width(text_system.resolve_font(&font("Lilex")), px(FONT_SIZE))
            .map(|width| width.as_f32())
            .unwrap_or(FONT_SIZE * 0.6)
            .max(1.0);
        let y = point.y.as_f32() - EDITOR_Y;
        let x = point.x.as_f32() - EDITOR_X - GUTTER_WIDTH;
        let visible_line = (y / LINE_HEIGHT).floor().max(0.0) as usize;
        let last_line = self.buffer().text.split('\n').count().saturating_sub(1);
        let line = (self.scroll_top + visible_line).min(last_line);
        let column = (x / advance).round().max(0.0) as usize;
        (line, column)
    }

    fn set_caret(&mut self, line: usize, column: usize, cx: &mut Context<Self>) {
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

    fn visible_lines(&self, window: &Window) -> usize {
        (((window.bounds().size.height.as_f32() - CHROME_HEIGHT) / LINE_HEIGHT).floor() as usize)
            .max(4)
    }

    fn tab(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let active = index == self.active;
        let name = self.files[index].name.clone();
        div()
            .id(("tab", index))
            .h_full()
            .px_3()
            .flex()
            .items_center()
            .bg(rgb(if active { BG_TAB_ACTIVE } else { BG_TAB_IDLE }))
            .text_color(rgb(if active { FG } else { FG_DIM }))
            .text_xs()
            .cursor_pointer()
            .border_t_1()
            .when(active, |element| element.border_color(rgb(ACCENT)))
            .when(!active, |element| element.border_color(rgb(BG_TAB_IDLE)))
            .child(name)
            .on_click(cx.listener(move |workbench, _event, _window, cx| {
                workbench.open(index, cx);
            }))
            .into_any_element()
    }

    fn file_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let active = index == self.active;
        let name = self.files[index].name.clone();
        div()
            .id(("file", index))
            .h(px(22.))
            .px_3()
            .flex()
            .items_center()
            .text_xs()
            .text_color(rgb(if active { FG } else { FG_DIM }))
            .when(active, |element| element.bg(rgb(BG_ACTIVE_ROW)))
            .cursor_pointer()
            .hover(|element| element.bg(rgb(0x2a2d2e)))
            .child(name)
            .on_click(cx.listener(move |workbench, _event, window, cx| {
                window.focus(&workbench.focus, cx);
                workbench.open(index, cx);
            }))
            .into_any_element()
    }

    fn icon(&self, glyph: &str, active: bool) -> AnyElement {
        div()
            .w(px(48.))
            .h(px(44.))
            .flex()
            .items_center()
            .justify_center()
            .text_lg()
            .text_color(rgb(if active { FG } else { FG_DIM }))
            .when(active, |element| element.border_l_2())
            .when(active, |element| element.border_color(rgb(FG)))
            .child(glyph.to_string())
            .into_any_element()
    }

    fn line_row(
        &self,
        line: usize,
        text: &str,
        start: usize,
        caret: Option<usize>,
        selection: Option<Selection>,
        language: syntax::Language,
    ) -> AnyElement {
        let number = div()
            .w(px(52.))
            .flex_shrink_0()
            .pr_3()
            .text_color(rgb(if caret.is_some() { FG_DIM } else { FG_GUTTER }))
            .child(format!("{}", line + 1));

        // The line is drawn as its syntax spans, with the selection behind the characters it
        // covers and the caret as a block over the character it sits on. A span is cut wherever
        // either background starts or stops, so a selected keyword keeps its own colour.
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
            let background = if caret == Some(offset) {
                Some(CARET)
            } else if selected {
                Some(BG_SELECTED)
            } else {
                None
            };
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
        if caret == Some(start + text.len()) {
            push_run(
                &mut line_text,
                &mut highlights,
                &syntax::Span {
                    text: " ".to_string(),
                    kind: syntax::Kind::Plain,
                },
                Some(CARET),
            );
        }

        div()
            .h(px(LINE_HEIGHT))
            .flex()
            .items_center()
            .text_xs()
            .text_color(rgb(FG))
            .child(number)
            .child(
                div()
                    .whitespace_nowrap()
                    .child(StyledText::new(line_text).with_highlights(highlights)),
            )
            .into_any_element()
    }

    fn editor(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let visible = self.visible_lines(window);
        let (cursor_line, _) = self.buffer().line_column();
        if cursor_line < self.scroll_top {
            self.scroll_top = cursor_line;
        } else if cursor_line >= self.scroll_top + visible {
            self.scroll_top = cursor_line + 1 - visible;
        }

        let language = self.buffer().syntax();
        let lines: Vec<String> = self.buffer().text.split('\n').map(str::to_string).collect();
        let first = self.scroll_top.min(lines.len().saturating_sub(1));
        let last = (first + visible).min(lines.len());
        let caret = self.buffer().cursor;
        let selection = self.selection;
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut start = self.buffer().line_start(first);
        for line in first..last {
            let on_line = (line == cursor_line).then_some(caret);
            rows.push(self.line_row(line, &lines[line], start, on_line, selection, language));
            start += lines[line].len() + 1;
        }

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

    fn palette_overlay(&self) -> Option<AnyElement> {
        let palette = self.palette.as_ref()?;
        let entries = self.matches();
        let selected = palette.index.min(entries.len().saturating_sub(1));
        let query = palette.query.clone();

        let mut rows: Vec<AnyElement> = Vec::new();
        for (position, (label, _)) in entries.iter().enumerate() {
            let active = position == selected;
            rows.push(
                div()
                    .h(px(24.))
                    .px_3()
                    .flex()
                    .items_center()
                    .text_xs()
                    .when(active, |element| element.bg(rgb(BG_SELECTED)))
                    .text_color(rgb(if active { FG } else { FG_DIM }))
                    .child(label.clone())
                    .into_any_element(),
            );
        }

        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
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
                        .child(div().h(px(48.)))
                        .child(
                            div()
                                .w(px(560.))
                                .bg(rgb(BG_PALETTE))
                                .border_1()
                                .border_color(rgb(BORDER))
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .h(px(28.))
                                        .px_3()
                                        .flex()
                                        .items_center()
                                        .text_xs()
                                        .text_color(rgb(FG))
                                        .child(format!("> {query}")),
                                )
                                .children(rows),
                        ),
                )
                .into_any_element(),
        )
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }

        let (line, column) = self.buffer().line_column();
        let name = self.buffer().name.clone();
        let language = self.buffer().language();
        let characters = self.buffer().text.chars().count();
        let saved = self.saved;

        let mut files: Vec<AnyElement> = Vec::new();
        for index in 0..self.files.len() {
            files.push(self.file_row(index, cx));
        }
        let mut tabs: Vec<AnyElement> = Vec::new();
        for index in 0..self.files.len() {
            tabs.push(self.tab(index, cx));
        }
        let editor = self.editor(window, cx);
        let palette = self.palette_overlay();

        div()
            .id("workbench")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|workbench, _event, _window, _cx| workbench.dragging = false),
            )
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BG))
            .text_color(rgb(FG))
            .font_family("Lilex")
            .child(
                div()
                    .h(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgb(0x3c3c3c))
                    .text_xs()
                    .text_color(rgb(FG_DIM))
                    .child("rscode-web — P0 spike"),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .child(
                        div()
                            .w(px(48.))
                            .h_full()
                            .flex()
                            .flex_col()
                            .bg(rgb(BG_BAR))
                            .child(self.icon("▤", true))
                            .child(self.icon("⌕", false))
                            .child(self.icon("⑂", false))
                            .child(self.icon("▷", false)),
                    )
                    .child(
                        div()
                            .w(px(190.))
                            .h_full()
                            .flex()
                            .flex_col()
                            .bg(rgb(BG_SIDE))
                            .child(
                                div()
                                    .h(px(26.))
                                    .px_3()
                                    .flex()
                                    .items_center()
                                    .text_xs()
                                    .text_color(rgb(FG_DIM))
                                    .child("EXPLORER"),
                            )
                            .child(
                                div()
                                    .h(px(22.))
                                    .px_3()
                                    .flex()
                                    .items_center()
                                    .text_xs()
                                    .text_color(rgb(FG))
                                    .child(fs::folder().to_uppercase()),
                            )
                            .children(files),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(div().h(px(30.)).flex().bg(rgb(BG_SIDE)).children(tabs))
                            .child(editor),
                    ),
            )
            .child(
                div()
                    .h(px(22.))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_4()
                    .bg(rgb(ACCENT))
                    .text_color(rgb(0xffffff))
                    .text_xs()
                    .child(format!("{} {}", if saved { "✓" } else { "●" }, name))
                    .child(format!("Ln {}, Col {}", line + 1, column + 1))
                    .child(format!("{} chars", characters))
                    .child(language)
                    .child(fs::describe()),
            )
            .children(palette)
    }
}

fn main() {
    console_error_panic_hook::set_once();
    gpui_web::init_logging();
    let platform = Rc::new(WebPlatform::new_with_backend(
        false,
        WebBackendPreference::Auto,
    ));
    let handle = Application::with_platform(platform).run_embedded(|cx: &mut App| {
        cx.text_system()
            .add_fonts(vec![
                Cow::Borrowed(include_bytes!(
                    "../../../../native/vendor/gpui-fast/assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf"
                )),
                Cow::Borrowed(include_bytes!(
                    "../../../../native/vendor/gpui-fast/assets/fonts/lilex/Lilex-Regular.ttf"
                )),
            ])
            .expect("add fonts");
        let bounds = Bounds::centered(None, size(px(1100.), px(720.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| cx.new(Workbench::new),
        )
        .expect("open_window");
        cx.activate(true);
    });
    std::mem::forget(handle);
}

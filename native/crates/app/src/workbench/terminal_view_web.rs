//! The terminal's grid in the workbench's panel part (`web/terminal.md`, `web/plan.md` N20): `alacritty_terminal`
//! inside `app.wasm`, its cells drawn by GPUI.
//!
//! The page writes every byte that reaches this grid - the prompt, the echo of what was typed, each command's output -
//! and nothing here writes one of its own: the view interprets the stream (colour, cursor motion, erase, scroll regions,
//! the alternate screen, scrollback) and forwards keystrokes to the page's line editor through
//! `crate::terminal_bridge`. A browser has no pty, so this is not `terminal_view.rs`, which draws a pty's `ghostty_vt`
//! terminal on the desktops: `workbench.rs` names one module per target and both are `terminal_view`.

use futures::StreamExt;
use gpui::{
    Bounds, Context, Div, FocusHandle, Font, FontWeight, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Rgba, ScrollDelta, ScrollEvent, ShapedLine,
    TextRun, Window, canvas, div, fill, font, point, prelude::*, px,
};

use super::Workbench;
use super::editor_view::font_info::EditorFont;
use super::panel::PanelView;
use super::view_ids::TERMINAL_VIEW_ID;
use crate::commands::Outcome;
use crate::menus::MenuAction;
use crate::terminal_bridge;
use terminal::keys::{self, Key};
use terminal::{Color, Damage, NamedColor, Palette, Rgb, Size as Cells, Terminal};

/// The grid a page starts with, before the panel has been laid out once.
const START_COLUMNS: u16 = 80;
const START_ROWS: u16 = 24;
/// The scrollback a page keeps: ten thousand lines at 200 columns is tens of megabytes, so it is capped rather than
/// guessed (`web/decisions.md`, "Scrollback is the memory knob - ten thousand lines at 200 columns is tens of
/// megabytes, so a page caps it").
const HISTORY: usize = 10_000;
/// `cursorStyle: line`'s bar, one CSS pixel of xterm's 2px at 1x in a terminal drawn by the editor's font.
const CURSOR_BAR_WIDTH: f32 = 2.;

/// The monospace cell the grid is laid out in: the editor font's advance and the `editor.lineHeight` it is drawn at.
#[derive(Clone, PartialEq)]
struct CellMetrics {
    family: &'static str,
    weight: FontWeight,
    font_size: f32,
    /// The advance of one cell in px, on whole device pixels as xterm's WebglRenderer rounds it.
    width: f32,
    /// One row's height in px: `editor.lineHeight`, which is already pixels (`font_info.rs` `bare_font_info`).
    height: f32,
    /// Where the font's baseline sits in a row, from the row's top.
    baseline: f32,
}

impl CellMetrics {
    /// The cell of `font_info` in `window`'s text system: `advance('x')` for the width, the font's ascent and descent
    /// for where the baseline sits in the row.
    fn measure(window: &Window, font_info: EditorFont) -> Self {
        let text_system = window.text_system();
        let text_font = Font { weight: font_info.weight, ..font(font_info.family) };
        let font_size = px(font_info.size);
        let font_id = text_system.resolve_font(&text_font);
        let advance = text_system.advance(font_id, font_size, 'x').map_or(font_info.size * 0.6, |advance| f32::from(advance.width));
        let ascent = f32::from(text_system.ascent(font_id, font_size));
        let descent = f32::from(text_system.descent(font_id, font_size)).abs();
        let height = font_info.line_height.max(1.);
        let scale = window.scale_factor();
        CellMetrics {
            family: font_info.family,
            weight: font_info.weight,
            font_size: font_info.size,
            width: (advance * scale).floor() / scale,
            height,
            baseline: ((height - (ascent + descent)) / 2. + ascent).max(0.),
        }
    }

    /// The columns and rows a panel of this size fits, as `web/terminal.md` states them: `width / advance` and
    /// `height / line height`, rounded down and never below one.
    fn grid_size(&self, bounds: Bounds<Pixels>) -> (u16, u16) {
        let columns = (f32::from(bounds.size.width) / self.width).floor().clamp(1., f32::from(u16::MAX));
        let rows = (f32::from(bounds.size.height) / self.height).floor().clamp(1., f32::from(u16::MAX));
        (columns as u16, rows as u16)
    }

    fn font(&self) -> Font {
        Font { weight: self.weight, ..font(self.family) }
    }
}

/// One viewport row as it was last drawn: its text shaped once, the colour each glyph starts at, and the background
/// spans between them. An undamaged row is painted from here, so the row is neither read from the engine nor shaped
/// again - `crate::terminal::Terminal::row` and the text system are called only for the rows the engine's damage
/// names.
#[derive(Clone, Default)]
struct Row {
    /// The row's characters shaped with one run per colour, without the blanks the background already carries:
    /// what an undamaged frame paints.
    shaped: ShapedLine,
    glyphs: Vec<Glyph>,
    fills: Vec<Fill>,
}

/// One drawn character: where its bytes start in its row's text, which column it sits in, and its colour.
#[derive(Clone, Copy)]
struct Glyph {
    start: usize,
    column: usize,
    fg: Rgba,
}

/// A run of neighbouring cells that share one background, painted as a single quad.
#[derive(Clone, Copy)]
struct Fill {
    column: usize,
    cells: usize,
    color: Rgba,
}

/// The terminal's grid and the state the panel needs to draw it: the engine, the size it was last given, the cell it
/// was last laid out in, and the rows drawn since.
pub(super) struct TerminalView {
    /// The engine: the grid, the scrollback, the modes and the damage (`crates/terminal`).
    engine: Terminal,
    /// The panel's size in cells, as the engine last heard it.
    size: Cells,
    /// The cell the panel was last laid out in; the grid is read from scratch when it changes.
    metrics: Option<CellMetrics>,
    /// The rows as last drawn, one per viewport line.
    rows: Vec<Row>,
    /// A fingerprint of the palette the rows were drawn in, so a theme switch redraws them.
    palette: Option<u64>,
    /// The panel element's focus: the keys reach the grid only through it.
    focus: FocusHandle,
    /// The fraction of a line a pixel-precise wheel has not scrolled yet.
    carry: f32,
}

impl TerminalView {
    /// The engine, the focus, and the hook the page's writes wake: the export calls it, and it marks the workbench
    /// dirty so the next frame drains what the page wrote (`crate::terminal_bridge`).
    pub(super) fn new(cx: &mut Context<Workbench>) -> Self {
        let (wake, mut woken) = futures::channel::mpsc::unbounded::<()>();
        cx.spawn(async move |workbench, cx| {
            while woken.next().await.is_some() {
                let _ = workbench.update(cx, |_workbench, cx| cx.notify());
            }
        })
        .detach();
        terminal_bridge::set_notify(move || {
            let _ = wake.unbounded_send(());
        });
        TerminalView {
            engine: Terminal::new(Cells { cols: START_COLUMNS, rows: START_ROWS }, HISTORY),
            size: Cells { cols: START_COLUMNS, rows: START_ROWS },
            metrics: None,
            rows: Vec::new(),
            palette: None,
            focus: cx.focus_handle(),
            carry: 0.,
        }
    }

    /// What the page has written since the last frame, into the engine. Output that arrives while the viewport sits at
    /// the bottom keeps it there; one the user scrolled away from stays where they left it.
    fn drain(&mut self) {
        let bytes = terminal_bridge::take();
        if bytes.is_empty() {
            return;
        }
        self.engine.feed(&bytes);
        if self.engine.display_offset() == 0 {
            self.engine.scroll_to_bottom();
        }
    }

    /// The grid for this frame: the engine is sized from the panel's rectangle and the measured cell, and every row
    /// the engine's damage names is read again - all of them after a `Damage::Full` or a resize.
    fn layout(&mut self, bounds: Bounds<Pixels>, font_info: EditorFont, palette: Palette, window: &Window) {
        self.drain();
        let measured = CellMetrics::measure(window, font_info);
        let remeasured = self.metrics.as_ref() != Some(&measured);
        if remeasured {
            self.metrics = Some(measured);
        }
        let metrics = self.metrics.clone().expect("measured above");
        let (columns, rows) = metrics.grid_size(bounds);
        let resized = remeasured || self.size.cols != columns || self.size.rows != rows;
        if resized {
            self.size = Cells { cols: columns, rows };
            self.engine.resize(Cells { cols: columns, rows });
            self.rows = vec![Row::default(); rows as usize];
        }
        // The theme is the palette's, and a switch recolours every cell without the engine being damaged.
        let fingerprint = fingerprint(&palette);
        let recoloured = self.palette != Some(fingerprint);
        self.palette = Some(fingerprint);
        let damaged = match self.engine.damage() {
            Damage::Full => (0..rows as usize).collect(),
            Damage::Rows(lines) => lines,
        };
        self.engine.reset_damage();
        let damaged = if resized || recoloured { (0..rows as usize).collect() } else { damaged };
        for row in damaged.into_iter().filter(|row| *row < rows as usize) {
            let built = build_row(&self.engine, &palette, columns, row, &metrics, window);
            self.rows[row] = built;
        }
        if recoloured {
            // The engine's own copy, for the answers it gives itself (an OSC colour query, a reverse-video cell); the
            // grid is drawn from the counters this view resolved.
            self.engine.set_palette(palette);
        }
    }

    /// The grid, its cell backgrounds, the cursor under the character at its position, and the rows' text.
    fn paint(&mut self, bounds: Bounds<Pixels>, font_info: EditorFont, palette: Palette, cursor: Rgba, window: &mut Window) {
        let background = rgba_of(palette.background);
        self.layout(bounds, font_info, palette, window);
        let metrics = self.metrics.clone().expect("laid out above");
        window.paint_quad(fill(bounds, background));
        let top_of = |row: usize| bounds.origin.y + px(row as f32 * metrics.height);
        for (row, line) in self.rows.iter().enumerate() {
            for span in &line.fills {
                let origin = point(bounds.origin.x + px(span.column as f32 * metrics.width), top_of(row));
                window.paint_quad(fill(Bounds::new(origin, gpui::size(px(span.cells as f32 * metrics.width), px(metrics.height))), span.color));
            }
        }
        let at = self.engine.cursor();
        if at.visible && at.column < self.size.cols as usize && at.line < self.size.rows as usize {
            let origin = point(bounds.origin.x + px(at.column as f32 * metrics.width), top_of(at.line));
            let cell = match at.bar {
                true => gpui::size(px(CURSOR_BAR_WIDTH), px(metrics.height)),
                false => gpui::size(px(metrics.width), px(metrics.height)),
            };
            window.paint_quad(fill(Bounds::new(origin, cell), cursor));
        }
        for (row, line) in self.rows.iter().enumerate() {
            paint_row(line, bounds.origin.x, top_of(row), &metrics, window);
        }
    }

    /// One keystroke: the terminal's bytes go to the page's line editor, and a keystroke that encodes to nothing is
    /// left to the workbench. `Ctrl+\`` is the page's and `Ctrl+J` the panel part's
    /// (`workbench.action.togglePanel`), so neither is sent to the page.
    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Workbench>) -> bool {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        let key = keystroke.key.as_str();
        if modifiers.control && !modifiers.alt && !modifiers.shift && matches!(key, "`" | "j") {
            return false;
        }
        // `Ctrl+Shift+V` in the terminal's own keymap (`Cmd+V` where the platform key is the command one): the page's
        // line editor gets the text, bracketed or not, and decides what to do with it.
        if key == "v" && !modifiers.alt && ((modifiers.control && modifiers.shift) || (modifiers.platform && !modifiers.control)) {
            self.paste(cx);
            return true;
        }
        if modifiers.shift && !modifiers.control && !modifiers.alt {
            match key {
                "pageup" => {
                    self.scroll_lines(self.size.rows.saturating_sub(1) as i32, cx);
                    return true;
                }
                "pagedown" => {
                    self.scroll_lines(-(self.size.rows.saturating_sub(1) as i32), cx);
                    return true;
                }
                _ => {}
            }
        }
        let key = Key { key, ctrl: modifiers.control, alt: modifiers.alt, shift: modifiers.shift, platform: modifiers.platform };
        let bytes = keys::encode(&key, &self.engine.mode());
        if bytes.is_empty() {
            return false;
        }
        terminal_bridge::send_key(&bytes);
        true
    }

    /// A paste from the clipboard, through the page's line editor (`terminal_bridge::send_paste`).
    fn paste(&mut self, cx: &mut Context<Workbench>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            terminal_bridge::send_paste(&text);
        }
    }

    /// The wheel and `Shift+PageUp`/`PageDown` move the viewport through the scrollback in whole lines; the engine
    /// clamps it, and a viewport at the bottom follows whatever arrives next.
    fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Workbench>) {
        let height = self.metrics.as_ref().map_or(1., |metrics| metrics.height).max(1.);
        let lines = match event.delta {
            // Up is the scrollback: a wheel towards the user is a positive y in the browser, and the engine counts
            // positive lines back into the history.
            ScrollDelta::Lines(delta) => -delta.y,
            ScrollDelta::Pixels(delta) => -f32::from(delta.y) / height,
        };
        self.carry += lines;
        let whole = self.carry.trunc();
        self.carry -= whole;
        if whole == 0. {
            return;
        }
        self.scroll_lines(whole as i32, cx);
    }

    fn scroll_lines(&mut self, lines: i32, cx: &mut Context<Workbench>) {
        if lines == 0 {
            return;
        }
        self.engine.scroll(lines);
        cx.notify();
    }
}

impl Workbench {
    /// terminal.contribution.ts registers the Terminal view container in the panel, as `isDefault`. In a page it is
    /// the one the grid draws: the panel's own splitter, tab and `Ctrl+J` are the workbench's, and nothing here is an
    /// overlay (`web/terminal.md`).
    pub(super) fn register_terminal_panel_view(&mut self, cx: &mut Context<Self>) {
        self.panel.terminal = Some(TerminalView::new(cx));
        self.commands.register("workbench.action.terminal.paste", |workbench, _, _, cx| {
            if let Some(view) = workbench.panel.terminal.as_mut() {
                view.paste(cx);
            }
            Outcome::done()
        });
        self.commands.register("workbench.action.terminal.toggleTerminal", |workbench, _, _, cx| {
            match workbench.panel_view_visible(TERMINAL_VIEW_ID) {
                true => workbench.close_panel_view(TERMINAL_VIEW_ID, cx),
                false => workbench.open_panel_view(TERMINAL_VIEW_ID, cx),
            }
            Outcome::done()
        });
        self.register_panel_view(PanelView {
            id: TERMINAL_VIEW_ID,
            view_id: TERMINAL_VIEW_ID,
            title: "Terminal",
            open: |workbench, window, cx| {
                workbench.open_panel_view(TERMINAL_VIEW_ID, cx);
                if let Some(view) = workbench.panel.terminal.as_ref() {
                    window.focus(&view.focus, cx);
                }
                cx.notify();
            },
            render: |workbench, _window, cx| workbench.terminal_panel_body(cx).into_any_element(),
            actions: |_, _, _| div().into_any_element(),
            visible: |_| true,
            badge: |_| None,
        });
    }

    /// The Terminal view's body: the grid, the focus its keys need, the wheel, and the paste its context menu offers.
    pub(super) fn terminal_panel_body(&mut self, cx: &mut Context<Self>) -> Div {
        let Some(focus) = self.panel.terminal.as_ref().map(|view| view.focus.clone()) else {
            return div().size_full();
        };
        let entity = cx.entity();
        let background = self.theme.color("terminal.background").unwrap_or_else(|| rgba_of(Palette::default().background));
        div()
            .size_full()
            .bg(background)
            .track_focus(&focus)
            .cursor_text()
            .on_key_down(cx.listener(|workbench, event: &KeyDownEvent, _window, cx| {
                let Some(view) = workbench.panel.terminal.as_mut() else { return };
                if view.key_down(event, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_scroll(cx.listener(|workbench, event: &ScrollEvent, _window, cx| {
                if let Some(view) = workbench.panel.terminal.as_mut() {
                    view.wheel(event, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener({
                    let focus = focus.clone();
                    move |_workbench, _event: &MouseDownEvent, window, cx| window.focus(&focus, cx)
                }),
            )
            .on_mouse_down(MouseButton::Right, cx.listener(move |workbench, event: &MouseDownEvent, window, cx| workbench.terminal_context_menu(event, window, cx)))
            .child(canvas(|_, _, _| (), move |bounds, _, window, cx| entity.update(cx, |workbench, _| workbench.paint_terminal(bounds, window))).size_full())
    }

    /// Paints one frame of the grid: the theme's palette and the editor font are the workbench's, and the engine, the
    /// rows and the damage are the view's.
    fn paint_terminal(&mut self, bounds: Bounds<Pixels>, window: &mut Window) {
        let font_info = self.global_editor_font_info();
        let palette = self.terminal_palette();
        let cursor = self.theme.color("terminalCursor.foreground").unwrap_or_else(|| rgba_of(palette.cursor));
        if let Some(view) = self.panel.terminal.as_mut() {
            view.paint(bounds, font_info, palette, cursor, window);
        }
    }

    /// The grid's palette: `crate::terminal`'s default, with the theme's terminal colours wherever it has them
    /// (`terminal.ansiRed` and the rest of ANSI, `terminal.foreground` and `terminal.background`), as xterm.js reads
    /// `terminal.integrated.drawBoldTextInBrightColors` off `IColorTheme`.
    fn terminal_palette(&self) -> Palette {
        let mut palette = Palette::default();
        for (index, key) in ANSI_KEYS.iter().enumerate() {
            if let Some(color) = self.theme.color(key) {
                palette.ansi[index] = rgb(color);
            }
        }
        if let Some(color) = self.theme.color("terminal.foreground") {
            palette.foreground = rgb(color);
        }
        if let Some(color) = self.theme.color("terminal.background") {
            palette.background = rgb(color);
        }
        if let Some(color) = self.theme.color("terminalCursor.foreground") {
            palette.cursor = rgb(color);
        }
        palette
    }

    /// The terminal's context menu: its paste, which is the one item the page's line editor can take today.
    fn terminal_context_menu(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.panel.terminal.as_ref() {
            window.focus(&view.focus, cx);
        }
        let paste = MenuAction::Command { id: "workbench.action.terminal.paste".to_owned(), title: "Paste".to_owned(), enabled: true, checked: false, alt: None };
        self.show_context_menu_actions(vec![paste], &Default::default(), Bounds { origin: event.position, size: Default::default() }, Vec::new(), window, cx);
    }
}

/// The sixteen ANSI colours, in `NamedColor`'s own order so `palette.ansi` is indexed the way the engine is.
const ANSI_KEYS: [&str; 16] = [
    "terminal.ansiBlack",
    "terminal.ansiRed",
    "terminal.ansiGreen",
    "terminal.ansiYellow",
    "terminal.ansiBlue",
    "terminal.ansiMagenta",
    "terminal.ansiCyan",
    "terminal.ansiWhite",
    "terminal.ansiBrightBlack",
    "terminal.ansiBrightRed",
    "terminal.ansiBrightGreen",
    "terminal.ansiBrightYellow",
    "terminal.ansiBrightBlue",
    "terminal.ansiBrightMagenta",
    "terminal.ansiBrightCyan",
    "terminal.ansiBrightWhite",
];

/// A row of the engine as the view draws it: the cells' backgrounds coalesced into spans, and one glyph per drawn
/// character so a row is shaped once and painted with a handful of runs rather than one run per cell.
fn build_row(engine: &Terminal, palette: &Palette, columns: u16, row: usize, metrics: &CellMetrics, window: &Window) -> Row {
    let mut built = Row::default();
    let mut text = String::new();
    for (column, cell) in engine.row(row).into_iter().take(columns as usize).enumerate() {
        match (built.fills.last_mut(), background(cell.bg, palette)) {
            (Some(span), Some(color)) if span.color == color && span.column + span.cells == column => span.cells += 1,
            (_, Some(color)) => built.fills.push(Fill { column, cells: 1, color }),
            (_, None) => {}
        }
        if cell.c == ' ' || cell.c == '\0' {
            continue;
        }
        built.glyphs.push(Glyph { start: text.len(), column, fg: foreground(cell.fg, palette) });
        text.push(cell.c);
    }
    if !built.glyphs.is_empty() {
        let mut runs: Vec<TextRun> = Vec::new();
        for (index, glyph) in built.glyphs.iter().enumerate() {
            let end = built.glyphs.get(index + 1).map_or(text.len(), |next| next.start);
            match runs.last_mut() {
                Some(run) if run.color == Hsla::from(glyph.fg) => run.len += end - glyph.start,
                _ => runs.push(text_run(glyph, end - glyph.start, metrics)),
            }
        }
        built.shaped = window.text_system().shape_line(text.into(), px(metrics.font_size), &runs, None);
    }
    built
}

/// One run of a row, one colour wide: the row is shaped in a handful of these rather than one per cell.
fn text_run(glyph: &Glyph, len: usize, metrics: &CellMetrics) -> TextRun {
    TextRun { len, font: metrics.font(), color: Hsla::from(glyph.fg), background_color: None, underline: None, strikethrough: None }
}

/// A fingerprint of every colour in the palette: the rows are redrawn when the theme's differ, and nothing else.
fn fingerprint(palette: &Palette) -> u64 {
    palette
        .ansi
        .iter()
        .chain([&palette.foreground, &palette.background, &palette.cursor])
        .flat_map(|color| [color.r, color.g, color.b])
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x1_0000_0001_b3))
}

/// Shapes a row's text once, with one run per colour, and paints each glyph at its own cell so the grid stays aligned
/// whatever the font's advance rounds to.
fn paint_row(line: &Row, left: Pixels, top: Pixels, metrics: &CellMetrics, window: &mut Window) {
    if line.glyphs.is_empty() {
        return;
    }
    let shaped = &line.shaped;
    let font_size = px(metrics.font_size);
    let baseline = top + px(metrics.baseline);
    let mut cell = 0;
    let mut cluster_x = px(0.);
    for run in &shaped.runs {
        for glyph in &run.glyphs {
            while cell + 1 < line.glyphs.len() && line.glyphs[cell + 1].start <= glyph.index {
                cell += 1;
                cluster_x = glyph.position.x;
            }
            if cell == 0 && glyph.index == 0 {
                cluster_x = px(0.).min(glyph.position.x);
            }
            let at = &line.glyphs[cell];
            let origin = point(left + px(at.column as f32 * metrics.width) + (glyph.position.x - cluster_x), baseline);
            let painted = match glyph.is_emoji {
                true => window.paint_emoji(origin, run.font_id, glyph.id, font_size),
                false => window.paint_glyph(origin, run.font_id, glyph.id, font_size, Hsla::from(at.fg)),
            };
            if let Err(error) = painted {
                eprintln!("[terminal] painting a glyph: {error}");
            }
        }
    }
}

/// A cell's background, and none where it is the terminal's own: the panel is already filled with it.
fn background(color: Color, palette: &Palette) -> Option<Rgba> {
    match color {
        Color::Named(NamedColor::Background) => None,
        color => Some(foreground(color, palette)),
    }
}

fn foreground(color: Color, palette: &Palette) -> Rgba {
    match color {
        Color::Spec(rgb) => rgba_of(rgb),
        Color::Indexed(index) => rgba_of(indexed(index, palette)),
        Color::Named(NamedColor::Foreground | NamedColor::BrightForeground | NamedColor::DimForeground) => rgba_of(palette.foreground),
        Color::Named(NamedColor::Cursor) => rgba_of(palette.cursor),
        Color::Named(named) => rgba_of(named_ansi(named, palette)),
    }
}

/// `Black` to `BrightWhite` are the palette's own order; the dim ones are those sixteen at their own index.
fn named_ansi(named: NamedColor, palette: &Palette) -> Rgb {
    let index = named as usize;
    let index = match index < 16 {
        true => index,
        false => (index - NamedColor::DimBlack as usize) % 8,
    };
    palette.ansi[index % 16]
}

/// xterm's 256 colours: the palette's sixteen, the 6x6x6 cube, then the grey ramp - what a cell's `Indexed` colour
/// names above the palette (`xterm.js` `colors.ts` `color.setIndex`).
fn indexed(index: u8, palette: &Palette) -> Rgb {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    match index {
        0..=15 => palette.ansi[index as usize],
        16..=231 => {
            let cube = index - 16;
            Rgb { r: LEVELS[(cube / 36) as usize], g: LEVELS[((cube / 6) % 6) as usize], b: LEVELS[(cube % 6) as usize] }
        }
        index => {
            let grey = 8 + (index - 232) * 10;
            Rgb { r: grey, g: grey, b: grey }
        }
    }
}

fn rgba_of(color: Rgb) -> Rgba {
    Rgba { r: f32::from(color.r) / 255., g: f32::from(color.g) / 255., b: f32::from(color.b) / 255., a: 1. }
}

/// A theme colour as the palette's own bytes.
fn rgb(color: Rgba) -> Rgb {
    let byte = |channel: f32| (channel.clamp(0., 1.) * 255.).round() as u8;
    Rgb { r: byte(color.r), g: byte(color.g), b: byte(color.b) }
}

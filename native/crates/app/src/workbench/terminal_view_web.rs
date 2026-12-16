//! The terminal's grid (`web/terminal.md`, `web/plan.md` N20 and N21): `alacritty_terminal` inside `app.wasm`, its
//! cells drawn by GPUI, and the two hosts that place it - the panel's `Terminal` view and an editor-area tab.
//!
//! The page writes every byte that reaches this grid - the prompt, the echo of what was typed, each command's output -
//! and nothing here writes one of its own: the view interprets the stream (colour, cursor motion, erase, scroll regions,
//! the alternate screen, scrollback) and forwards keystrokes to the page's line editor through
//! `crate::terminal_bridge`. A browser has no pty, so this is not `terminal_view.rs`, which draws a pty's `ghostty_vt`
//! terminal on the desktops: `workbench.rs` names one module per target and both are `terminal_view`.
//!
//! There is one grid and one shell behind it: `crate::terminal_bridge` is a singleton, with one queue, one engine and one
//! `web/app/terminal.js` line editor holding the shell's cwd and history. So the grid is not copied per host - the same
//! `TerminalView` is drawn by whichever host holds it ([`TerminalLocation`]), and moving the terminal between the panel
//! and an editor-area tab (`terminal_editor.rs`, `terminal_editor_web.rs` in a page) only changes that, leaving the
//! engine, the scrollback and the shell's state untouched. A host owns where the grid sits and whether it is visible;
//! the grid owns the engine, the rows, the cell metrics, the palette, the focus and the keys.
//!
//! What the engine does and what is left here (`crates/terminal`): the engine resolves every cell's colour through the
//! palette and flattens the flags into a `Style`, so this file supplies the palette, swaps `inverse` once per cell and
//! draws. That split is why `Style` keeps `inverse` as a flag - only the view knows the selection's colours too.

use futures::StreamExt;
use gpui::{
    Bounds, Context, Div, FocusHandle, Font, FontStyle, FontWeight, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Rgba, ScrollDelta, ScrollEvent, ShapedLine,
    StrikethroughStyle, TextRun, UnderlineStyle, Window, canvas, div, fill, font, point, prelude::*, px,
};

use super::Workbench;
use super::editor_view::font_info::EditorFont;
use super::panel::PanelView;
use super::view_ids::TERMINAL_VIEW_ID;
use crate::commands::Outcome;
use crate::menus::MenuAction;
use crate::terminal_bridge;
use terminal::keys::{self, Key};
use terminal::{Damage, Palette, Rgb, Size as Cells, Terminal};

/// The grid a page starts with, before its host has been laid out once.
const START_COLUMNS: usize = 80;
const START_ROWS: usize = 24;
/// The scrollback a page keeps: `web/decisions.md` calls it the memory knob, so it is capped rather than guessed.
const HISTORY: usize = 10_000;
/// The caret's `beam` and `underline` shapes, in CSS pixels as xterm's 1x `cursorWidth: 2` and underline are.
const CURSOR_BEAM_WIDTH: f32 = 2.;
const CURSOR_UNDERLINE_HEIGHT: f32 = 2.;
/// A decoration's thickness (`underline` and `strikeout`), as xterm draws them.
const DECORATION_THICKNESS: f32 = 1.;

/// Where the page's one terminal is drawn: `TerminalLocation` of `platform/terminal/common/terminal.ts`, without the
/// panes a browser cannot run. `Panel` is the bottom panel's `Terminal` view (`terminal.contribution.ts`), `Editor` the
/// editor-area tab `menuId.TerminalTabContext`'s "Move Terminal into Editor Area" opens (`terminalService.ts`
/// `moveToEditor`). One terminal, so this is a property of the grid rather than of each instance.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum TerminalLocation {
    Panel,
    Editor,
}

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
    /// Where an underline or an `underline`-shaped caret sits, from the row's top: below the baseline, which is where
    /// xterm's underline is.
    underline: f32,
}

impl CellMetrics {
    /// The cell of `font_info` in `window`'s text system: `advance('x')` for the width, the font's ascent and descent
    /// for where the baseline and the underline sit in the row.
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
            underline: (height - descent.max(2.) + DECORATION_THICKNESS).clamp(0., height - DECORATION_THICKNESS),
        }
    }

    /// The columns and rows the rect the host gave (- a panel's body, an editor's tab) fits, as `web/terminal.md` states
    /// them: `width / advance` and `height / line height`, rounded down and never below one.
    fn grid_size(&self, bounds: Bounds<Pixels>) -> (usize, usize) {
        let columns = (f64::from(bounds.size.width) / f64::from(self.width)).floor().max(1.);
        let rows = (f64::from(bounds.size.height) / f64::from(self.height)).floor().max(1.);
        (columns as usize, rows as usize)
    }

    /// The font one run is shaped in: the editor's weight, and the cell's own `bold` and `italic`.
    fn font(&self, bold: bool, italic: bool) -> Font {
        Font {
            weight: if bold { FontWeight::BOLD } else { self.weight },
            style: if italic { FontStyle::Italic } else { FontStyle::Normal },
            ..font(self.family)
        }
    }
}

/// One viewport row as it was last drawn: its text shaped once, the colour and the decoration each glyph starts at, and
/// the background spans between them. An undamaged row is painted from here, so the row is neither read from the engine
/// nor shaped again - `Terminal::row` and the text system are called only for the rows the engine's damage names.
#[derive(Clone, Default)]
struct Row {
    /// The row's characters shaped with one run per (colour, weight, slant), without the blanks the background already
    /// carries and without a wide character's continuation cell: what an undamaged frame paints.
    shaped: ShapedLine,
    glyphs: Vec<Glyph>,
    fills: Vec<Span>,
    underlines: Vec<Span>,
    strikeouts: Vec<Span>,
}

/// One drawn character: where its bytes start in its row's text, which column it sits in, and how it is drawn.
#[derive(Clone, Copy)]
struct Glyph {
    start: usize,
    column: usize,
    fg: Rgba,
    bold: bool,
    italic: bool,
}

/// A run of neighbouring cells that share one background, one underline colour or one strikeout colour, painted or
/// drawn as a single quad or rule.
#[derive(Clone, Copy)]
struct Span {
    column: usize,
    cells: usize,
    color: Rgba,
}

/// The terminal's grid and the state it needs to draw: the engine, the size it was last given, the cell it was last laid
/// out in, and the rows drawn since. One per page, drawn by whichever host holds it.
pub(super) struct TerminalView {
    /// The engine: the grid, the scrollback, the modes and the damage (`crates/terminal`).
    engine: Terminal,
    /// Which host draws this grid, and so whether it is on screen at all.
    location: TerminalLocation,
    /// The size in cells, as the engine last heard it.
    size: Cells,
    /// The cell the grid was last laid out in; the rows are read from scratch when it changes.
    metrics: Option<CellMetrics>,
    /// The rows as last drawn, one per viewport line.
    rows: Vec<Row>,
    /// A fingerprint of the palette the rows were drawn in, so a theme switch redraws them.
    palette: Option<u64>,
    /// The grid element's focus: the keys reach it only through it, and it is the same handle in both hosts.
    focus: FocusHandle,
    /// The fraction of a line a pixel-precise wheel has not scrolled yet.
    carry: f32,
    /// The page's Ctrl+grave, a move or a toggle asked for the focus with no window to give it: the next frame that has
    /// one takes it.
    wants_focus: bool,
}

impl TerminalView {
    /// The engine, the focus, and the hook the page's writes wake: the export calls it, and it marks the workbench
    /// dirty so the next frame drains what the page wrote (`crate::terminal_bridge`).
    pub(super) fn new(cx: &mut Context<Workbench>) -> Self {
        let (wake, mut woken) = futures::channel::mpsc::unbounded::<()>();
        cx.spawn(async move |workbench, cx| {
            while woken.next().await.is_some() {
                // The page's chord is taken here rather than in the frame that drains its bytes, because the grid's
                // paint only runs while a host draws it, and the chord is what brings it back. `rscode_term_done`'s
                // code is taken and dropped for the same reason the queue is emptied: the grid draws no running
                // indicator, and a code left behind would be read as the next command's.
                let _finished = terminal_bridge::take_finished();
                let toggle = terminal_bridge::take_toggle();
                let _ = workbench.update(cx, |workbench, cx| {
                    if toggle {
                        workbench.toggle_terminal(cx);
                    }
                    // The engine reads what the page wrote even while no host draws the grid - the panel hidden, or the
                    // tab in a group that is not the one on screen - so the page's queue stays bounded and the
                    // scrollback holds what arrived meanwhile.
                    if let Some(terminal) = workbench.terminal.as_mut() {
                        terminal.drain();
                    }
                    cx.notify();
                });
            }
        })
        .detach();
        terminal_bridge::set_notify(std::rc::Rc::new(move || {
            let _ = wake.unbounded_send(());
        }));
        TerminalView {
            engine: Terminal::new(Cells { cols: START_COLUMNS, rows: START_ROWS }, HISTORY),
            location: TerminalLocation::Panel,
            size: Cells { cols: START_COLUMNS, rows: START_ROWS },
            metrics: None,
            rows: Vec::new(),
            palette: None,
            focus: cx.focus_handle(),
            carry: 0.,
            wants_focus: false,
        }
    }

    /// Where the grid is drawn, which its two hosts and the chord both follow.
    pub(super) fn drawn_at(&self) -> TerminalLocation {
        self.location
    }

    /// Puts the grid under the other host: the whole of a move, and the only thing it changes about the terminal.
    pub(super) fn draw_at(&mut self, location: TerminalLocation) {
        self.location = location;
    }

    /// The grid's focus, which the editor-area host takes for its body (`TerminalEditor.focus`).
    pub(super) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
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

    /// The grid for this frame: the engine is sized from the rect the host gave and the measured cell, and every row the
    /// engine's damage names is read again - all of them after a `Damage::Full` or a resize, none on `Damage::None`.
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
            self.rows = vec![Row::default(); rows];
        }
        // The theme is the palette's, and a switch recolours every cell without the engine being damaged.
        let fingerprint = fingerprint(&palette);
        let recoloured = self.palette != Some(fingerprint);
        self.palette = Some(fingerprint);
        let damaged: Vec<usize> = match self.engine.damage() {
            Damage::None => Vec::new(),
            Damage::Full => (0..rows).collect(),
            // Both ends inclusive, and neither trusted to be inside this frame's viewport: the engine reports the
            // grid's lines, which a resize can leave past the last row the host now has.
            Damage::Lines { first, last } => (first..=last).filter(|row| *row < rows).collect(),
        };
        self.engine.reset_damage();
        let damaged = if resized || recoloured { (0..rows).collect() } else { damaged };
        for row in damaged {
            let built = build_row(&self.engine, &palette, columns, row, &metrics, window);
            self.rows[row] = built;
        }
        if recoloured {
            // The engine's own copy, which every cell's colours resolve through from now on.
            self.engine.set_palette(palette);
        }
    }

    /// The grid, its cell backgrounds, the caret under the character at its position, and the rows' text and rules, in
    /// the rect the host gave.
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
        // The caret is a cell under the character at its position: `shape` 0 a block, 1 a beam at the cell's left edge,
        // 2 an underline on the baseline (`crates/terminal::Cursor`).
        let at = self.engine.cursor();
        if at.visible && at.col < self.size.cols && at.row < self.size.rows {
            let left = bounds.origin.x + px(at.col as f32 * metrics.width);
            let top = top_of(at.row);
            let (origin, size) = match at.shape {
                1 => (point(left, top), gpui::size(px(CURSOR_BEAM_WIDTH), px(metrics.height))),
                2 => (point(left, top + px(metrics.underline)), gpui::size(px(metrics.width), px(CURSOR_UNDERLINE_HEIGHT))),
                _ => (point(left, top), gpui::size(px(metrics.width), px(metrics.height))),
            };
            window.paint_quad(fill(Bounds::new(origin, size), cursor));
        }
        for (row, line) in self.rows.iter().enumerate() {
            let top = top_of(row);
            paint_row(line, bounds.origin.x, top, &metrics, window);
            // The rules are the cells' own, so `Cell`'s underline and strikeout reach the screen.
            for span in &line.underlines {
                let origin = point(bounds.origin.x + px(span.column as f32 * metrics.width), top + px(metrics.underline));
                let style = UnderlineStyle { thickness: px(DECORATION_THICKNESS), color: Some(Hsla::from(span.color)), wavy: false };
                window.paint_underline(origin, px(span.cells as f32 * metrics.width), &style);
            }
            for span in &line.strikeouts {
                let origin = point(bounds.origin.x + px(span.column as f32 * metrics.width), top + px((metrics.height / 2.).round()));
                let style = StrikethroughStyle { thickness: px(DECORATION_THICKNESS), color: Some(Hsla::from(span.color)) };
                window.paint_strikethrough(origin, px(span.cells as f32 * metrics.width), &style);
            }
        }
    }

    /// One keystroke: the terminal's bytes go to the page's line editor, and a keystroke that encodes to nothing is
    /// left to the workbench. Ctrl+grave is the page's - it matches the chord by `event.code`, for the layouts whose
    /// grave is a shifted key, and answers with `terminal_bridge::take_toggle` - and Ctrl+J is the panel part's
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
                // The engine counts a positive delta towards the live screen and a negative one back into the history.
                "pageup" => {
                    self.scroll_lines(-(self.size.rows.saturating_sub(1) as i32), cx);
                    return true;
                }
                "pagedown" => {
                    self.scroll_lines(self.size.rows.saturating_sub(1) as i32, cx);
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

    /// The wheel moves the viewport through the scrollback in whole lines. GPUI reports a wheel away from the user as
    /// a positive `y` (`gpui_web` negates the DOM's), which is earlier content, and the engine counts a negative delta
    /// back into the history - so the two conventions are one sign apart.
    fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Workbench>) {
        let height = self.metrics.as_ref().map_or(1., |metrics| metrics.height).max(1.);
        let lines = match event.delta {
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
    /// terminal.contribution.ts registers the Terminal view container in the panel, as `isDefault`. In a page it is the
    /// one the grid draws, and the grid draws it while the terminal is the panel's: a container whose view is elsewhere
    /// hides its tab, as `hideIfEmpty` leaves it upstream. The panel's own splitter, tab and `Ctrl+J` are the
    /// workbench's, and nothing here is an overlay (`web/terminal.md`).
    pub(super) fn register_terminal_panel_view(&mut self, cx: &mut Context<Self>) {
        self.terminal = Some(TerminalView::new(cx));
        self.commands.register("workbench.action.terminal.paste", |workbench, _, _, cx| {
            if let Some(view) = workbench.terminal.as_mut() {
                view.paste(cx);
            }
            Outcome::done()
        });
        self.commands.register("workbench.action.terminal.toggleTerminal", |workbench, _, _, cx| workbench.toggle_terminal(cx));
        self.register_panel_view(PanelView {
            id: TERMINAL_VIEW_ID,
            view_id: TERMINAL_VIEW_ID,
            title: "Terminal",
            open: |workbench, window, cx| {
                workbench.open_panel_view(TERMINAL_VIEW_ID, cx);
                if let Some(view) = workbench.terminal.as_ref() {
                    window.focus(&view.focus, cx);
                }
                cx.notify();
            },
            render: |workbench, _window, cx| workbench.terminal_panel_body(cx).into_any_element(),
            actions: |_, _, _| div().into_any_element(),
            visible: |workbench| workbench.terminal_in_panel(),
            badge: |_| None,
        });
    }

    /// Whether the one terminal is the panel's, which its tab and its body both follow. Before its container registers
    /// there is no grid and no editor tab either, and the panel is the answer nothing shows.
    pub(super) fn terminal_in_panel(&self) -> bool {
        self.terminal.as_ref().is_none_or(|terminal| terminal.location == TerminalLocation::Panel)
    }

    /// Asks the grid to take the focus on the next frame that draws it. Both hosts draw the same handle, so a move or a
    /// chord takes the focus with it and the keys keep reach the shell.
    pub(super) fn focus_terminal(&mut self, cx: &mut Context<Self>) {
        if let Some(terminal) = self.terminal.as_mut() {
            terminal.wants_focus = true;
        }
        cx.notify();
    }

    /// `workbench.action.terminal.toggleTerminal`, and the page's Ctrl+grave through `terminal_bridge::take_toggle`.
    ///
    /// terminal.contribution.ts makes this the Terminal container's open command: it shows the panel's terminal or hides
    /// the panel, and `TerminalViewPane._initializeTerminal` starts a panel terminal when the panel has none. A page
    /// starts no second shell, so with the one terminal in the editor area the chord does what upstream's pane does
    /// there - puts the terminal in front of the user - without a move: the terminal's tab comes forward and its grid
    /// takes the focus, and the terminal stays where it was put. The panel's half is unchanged: it shows its `Terminal`
    /// tab, or hides.
    pub(super) fn toggle_terminal(&mut self, cx: &mut Context<Self>) -> Outcome {
        if !self.terminal_in_panel() {
            match self.terminal_editor_tab() {
                Some((group, index)) => {
                    self.activate_group(group);
                    self.editors.activate(index);
                    self.focus_terminal(cx);
                }
                // The editor area's tab is gone but the grid still counts itself its - a close that ran no editors'
                // sync - so the panel takes the terminal back rather than leaving it drawn nowhere.
                None => return self.move_terminal_to_panel(cx),
            }
            return Outcome::done();
        }
        match self.panel_view_visible(TERMINAL_VIEW_ID) {
            true => self.close_panel_view(TERMINAL_VIEW_ID, cx),
            false => {
                self.open_panel_view(TERMINAL_VIEW_ID, cx);
                self.focus_terminal(cx);
            }
        }
        Outcome::done()
    }

    /// The Terminal view's body: the grid, which owns the focus its keys need, the wheel and the paste its context menu
    /// offers. It is empty while the terminal lives in the editor area - the panel has no grid to draw then.
    pub(super) fn terminal_panel_body(&mut self, cx: &mut Context<Self>) -> Div {
        match self.terminal_in_panel() {
            true => self.terminal_grid(cx),
            false => div().size_full(),
        }
    }

    /// The grid element both hosts place: it fills the rect it is given, tracks the focus the keys arrive through,
    /// sends each keystroke to the engine, scrolls the scrollback, focuses and opens its menu on a click, and paints
    /// itself into that rect. A host adds only the frame around it.
    pub(super) fn terminal_grid(&self, cx: &mut Context<Self>) -> Div {
        let Some(focus) = self.terminal.as_ref().map(|view| view.focus.clone()) else {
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
                let Some(view) = workbench.terminal.as_mut() else { return };
                if view.key_down(event, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_scroll(cx.listener(|workbench, event: &ScrollEvent, _window, cx| {
                if let Some(view) = workbench.terminal.as_mut() {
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
            .child(canvas(|_, _, _| (), move |bounds, _, window, cx| entity.update(cx, |workbench, cx| workbench.paint_terminal(bounds, window, cx))).size_full())
    }

    /// Paints one frame of the grid in the rect the drawn host gave it: the theme's palette and the editor font are the
    /// workbench's, and the engine, the rows and the damage are the view's.
    fn paint_terminal(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let font_info = self.global_editor_font_info();
        let palette = self.terminal_palette();
        let cursor = self.theme.color("terminalCursor.foreground").unwrap_or_else(|| rgba_of(palette.cursor));
        if let Some(view) = self.terminal.as_mut() {
            if std::mem::take(&mut view.wants_focus) {
                window.focus(&view.focus, cx);
            }
            view.paint(bounds, font_info, palette, cursor, window);
        }
    }

    /// The grid's palette: `crate::terminal`'s default, with the theme's terminal colours wherever it has them
    /// (`terminal.ansiRed` and the rest of ANSI, `terminal.foreground` and `terminal.background`). The engine resolves
    /// every cell through it, so this is the one place the theme reaches the grid's colours.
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
        if let Some(view) = self.terminal.as_ref() {
            window.focus(&view.focus, cx);
        }
        let paste = MenuAction::Command { id: "workbench.action.terminal.paste".to_owned(), title: "Paste".to_owned(), enabled: true, checked: false, alt: None };
        self.show_context_menu_actions(vec![paste], &Default::default(), Bounds { origin: event.position, size: Default::default() }, Vec::new(), window, cx);
    }
}

/// The sixteen ANSI colours, in `Palette::ansi`'s own order (which is `NamedColor`'s) so the engine resolves an index
/// the way the theme names it.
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

/// A row of the engine as the view draws it: the cells' backgrounds, underlines and strikeouts coalesced into spans, one
/// glyph per drawn character, and the row shaped once so it is painted with a handful of runs rather than one per cell.
fn build_row(engine: &Terminal, palette: &Palette, columns: usize, row: usize, metrics: &CellMetrics, window: &Window) -> Row {
    let mut built = Row::default();
    let mut text = String::new();
    for (column, cell) in engine.row(row).into_iter().take(columns).enumerate() {
        let style = cell.style;
        // `fg` and `bg` are always `Some` out of the engine; `None` is "the palette's", which is what a caller that
        // built a `Style` itself means by it. `inverse` swaps the two, and it is swapped once per cell: the run's
        // colour and the quad's are the same decision.
        let (fg, bg) = match style.inverse {
            true => (style.bg.unwrap_or(palette.background), style.fg.unwrap_or(palette.foreground)),
            false => (style.fg.unwrap_or(palette.foreground), style.bg.unwrap_or(palette.background)),
        };
        let (fg, bg) = (rgba_of(fg), rgba_of(bg));
        // The background first, so a continuation cell carries its half of a wide character's background too.
        if bg != rgba_of(palette.background) {
            push_span(&mut built.fills, column, bg);
        }
        if style.underline {
            push_span(&mut built.underlines, column, fg);
        }
        if style.strikeout {
            push_span(&mut built.strikeouts, column, fg);
        }
        // A wide character's second half is already covered by the glyph to its left, and a blank cell has no glyph:
        // neither draws a character, both kept their span above.
        if cell.wide_continuation || cell.ch == ' ' || cell.ch == '\0' {
            continue;
        }
        built.glyphs.push(Glyph { start: text.len(), column, fg, bold: style.bold, italic: style.italic });
        text.push(cell.ch);
    }
    if !built.glyphs.is_empty() {
        let len = text.len();
        built.shaped = window.text_system().shape_line(text.into(), px(metrics.font_size), &runs(&built.glyphs, len, metrics), None);
    }
    built
}

/// One more cell of a span, or a new span where the colour changed or the cells are no longer neighbours.
fn push_span(spans: &mut Vec<Span>, column: usize, color: Rgba) {
    match spans.last_mut() {
        Some(span) if span.color == color && span.column + span.cells == column => span.cells += 1,
        _ => spans.push(Span { column, cells: 1, color }),
    }
}

/// A row's runs, coalesced by what the text system has to shape differently: the colour, the weight and the slant. One
/// run per change, so a row of a hundred cells with three colours is three runs.
fn runs(glyphs: &[Glyph], len: usize, metrics: &CellMetrics) -> Vec<TextRun> {
    let mut runs: Vec<TextRun> = Vec::new();
    let mut last: Option<(Hsla, bool, bool)> = None;
    for (index, glyph) in glyphs.iter().enumerate() {
        let end = glyphs.get(index + 1).map_or(len, |next| next.start);
        let style = (Hsla::from(glyph.fg), glyph.bold, glyph.italic);
        match runs.last_mut() {
            Some(run) if last == Some(style) => run.len += end - glyph.start,
            _ => {
                runs.push(TextRun { len: end - glyph.start, font: metrics.font(glyph.bold, glyph.italic), color: style.0, background_color: None, underline: None, strikethrough: None });
                last = Some(style);
            }
        }
    }
    runs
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

/// Paints a row's shaped text glyph by glyph, each at its own cell so the grid stays aligned whatever the font's advance
/// rounds to and however wide a character is.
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

fn rgba_of(color: Rgb) -> Rgba {
    Rgba { r: f32::from(color.r) / 255., g: f32::from(color.g) / 255., b: f32::from(color.b) / 255., a: 1. }
}

/// A theme colour as the palette's own bytes.
fn rgb(color: Rgba) -> Rgb {
    let byte = |channel: f32| (channel.clamp(0., 1.) * 255.).round() as u8;
    Rgb { r: byte(color.r), g: byte(color.g), b: byte(color.b) }
}

//! The terminal's engine: `alacritty_terminal` behind the small surface a GPUI grid needs, and the
//! keystroke-to-bytes table beside it.
//!
//! Nothing here knows about GPUI or about the page: bytes go in, cells and a cursor come out
//! (`web/terminal.md`, `web/decisions.md`). The view draws [`Terminal::row`] for the rows
//! [`Terminal::damage`] names, and reads [`Terminal::cursor`] for the caret.
//!
//! What is this file's decision rather than the engine's:
//!
//! - **Colours are resolved here**, because the palette is here and the engine stores a colour as
//!   an index: a cell's `Color` becomes an [`Rgb`] through the program's own OSC 4/10/11/12 override
//!   first (the engine keeps those), then the [`Palette`], then the xterm 256-colour cube for the
//!   indices the palette does not name. `DIM` and `BOLD` choose the palette entry the way VS Code's
//!   terminal does - dim text takes the dim colour, bold takes the bright one - and `INVERSE` is
//!   left as a flag for the view to swap, since only the view knows the selection's colours.
//! - **`fg` and `bg` are always `Some`.** `None` would mean "the caller picks one", and the caller
//!   has no palette of its own to pick from.
//! - **A wide character's continuation cell keeps its `' '`** and is marked
//!   [`Cell::wide_continuation`] instead, so the view draws the glyph once, on the cell before it.
//! - **Damage is the engine's**, passed through unsummarised: the view repaints the lines it names
//!   and nothing else. The engine adds the cursor's own cell to every read of it (so the caret's old
//!   and new cells are always included), which is why a [`Terminal`] whose contents did not change
//!   still reports the cursor's line.

pub mod keys;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell as TermCell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::{self, Config, Term, TermDamage, TermMode, point_to_viewport};
use alacritty_terminal::vte::ansi::{
    Color, CursorShape, NamedColor, Processor, Rgb as VteRgb, Timeout,
};
use web_time::Instant;

/// How much of a colour's intensity a `DIM` cell keeps, Alacritty's `DIM_FACTOR`.
const DIM_FACTOR: f32 = 0.66;

/// The terminal's grid size, in cells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Size {
    pub cols: usize,
    pub rows: usize,
}

impl Size {
    /// A size the engine can hold: it needs two columns for a wide character and one line for the
    /// cursor, so a panel laid out at zero is given the minimum instead of panicking in the grid.
    fn clamped(self) -> Self {
        Self {
            cols: self.cols.max(term::MIN_COLUMNS),
            rows: self.rows.max(term::MIN_SCREEN_LINES),
        }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.cols
    }
}

/// A colour, the way a grid cell needs it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    /// The colour at `factor` of its intensity, rounded: the dim variant of a colour that has no
    /// dim entry of its own.
    fn scaled(self, factor: f32) -> Self {
        let channel = |value: u8| (value as f32 * factor).round().clamp(0.0, 255.0) as u8;
        Self { r: channel(self.r), g: channel(self.g), b: channel(self.b) }
    }
}

impl From<VteRgb> for Rgb {
    fn from(color: VteRgb) -> Self {
        Self { r: color.r, g: color.g, b: color.b }
    }
}

/// What a cell looks like, with the palette already resolved into its colours.
///
/// `inverse` is a flag rather than the swap it stands for: the view has the selection's colours as
/// well as these, and it is the only one that can swap the two consistently.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    pub fg: Option<Rgb>,
    pub bg: Option<Rgb>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
    pub dim: bool,
    pub inverse: bool,
}

/// One cell of a visible row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Cell {
    /// The cell's character. A continuation cell of a wide character holds a space; the glyph is on
    /// the cell before it.
    pub ch: char,
    pub style: Style,
    /// The second half of a wide character: the view has already drawn this column as part of the
    /// glyph to its left.
    pub wide_continuation: bool,
}

impl Default for Cell {
    fn default() -> Self {
        Self { ch: ' ', style: Style::default(), wide_continuation: false }
    }
}

/// The colours a cell's indices resolve through, in VS Code's shape: three the grid names and the
/// sixteen ANSI ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Palette {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    pub ansi: [Rgb; 16],
}

impl Default for Palette {
    /// VS Code's Default Dark Modern terminal: `terminal.foreground` `#cccccc`,
    /// `terminal.background` falling back to `panel.background` `#181818`, `terminalCursor.foreground`
    /// falling back to the foreground, and the `terminal.ansi*` defaults of the dark variant
    /// (`crates/app/src/ansi.rs`, `crates/color_theme/registry.tsv`). The view builds the theme's
    /// palette and calls [`Terminal::set_palette`]; this is what a terminal with no theme has.
    fn default() -> Self {
        const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
            Rgb { r, g, b }
        }

        Self {
            foreground: rgb(0xcc, 0xcc, 0xcc),
            background: rgb(0x18, 0x18, 0x18),
            cursor: rgb(0xcc, 0xcc, 0xcc),
            ansi: [
                rgb(0x00, 0x00, 0x00),
                rgb(0xcd, 0x31, 0x31),
                rgb(0x0d, 0xbc, 0x79),
                rgb(0xe5, 0xe5, 0x10),
                rgb(0x24, 0x72, 0xc8),
                rgb(0xbc, 0x3f, 0xbc),
                rgb(0x11, 0xa8, 0xcd),
                rgb(0xe5, 0xe5, 0xe5),
                rgb(0x66, 0x66, 0x66),
                rgb(0xf1, 0x4c, 0x4c),
                rgb(0x23, 0xd1, 0x8b),
                rgb(0xf5, 0xf5, 0x43),
                rgb(0x3b, 0x8e, 0xea),
                rgb(0xd6, 0x70, 0xd6),
                rgb(0x29, 0xb8, 0xdb),
                rgb(0xe5, 0xe5, 0xe5),
            ],
        }
    }
}

/// Where the caret is, in visible rows and columns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Cursor {
    pub col: usize,
    pub row: usize,
    /// `false` while the program hid the caret (`ESC [ ? 25 l`) or while the viewport shows history
    /// rather than the live screen.
    pub visible: bool,
    /// `0` block, `1` beam, `2` underline.
    pub shape: u8,
}

/// Which rows the view has to draw again since [`Terminal::reset_damage`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Damage {
    /// Nothing to redraw: no row of the viewport changed, or none can be named.
    None,
    /// Everything changed: every row of every column.
    Full,
    /// Rows `first` through `last`, both inclusive, in visible-row indices.
    Lines { first: usize, last: usize },
}

/// A terminal: the engine, the parser in front of it, and the palette its colours resolve through.
pub struct Terminal {
    /// The engine. Behind a `RefCell` because [`Term::damage`] needs `&mut self` while the view
    /// asks for damage through `&self`: reading damage is how the engine learns which cells it has
    /// already reported.
    term: RefCell<Term<Events>>,
    /// The escape-sequence parser, kept between [`Terminal::feed`] calls so a sequence split across
    /// two writes still lands as one: a `\x1b[` in one chunk and a `31m` in the next is a colour.
    parser: Processor<WebTimeout>,
    palette: Palette,
    size: Size,
    /// The title the program set (OSC 0/2), kept by the event sink.
    events: Events,
}

impl Terminal {
    /// A terminal of `size` cells, with `history` lines of scrollback behind it.
    pub fn new(size: Size, history: usize) -> Self {
        let size = size.clamped();
        let events = Events::default();
        let config = Config { scrolling_history: history, ..Config::default() };
        let term = Term::new(config, &size, events.clone());
        Self {
            term: RefCell::new(term),
            parser: Processor::new(),
            palette: Palette::default(),
            size,
            events,
        }
    }

    /// Interpret `bytes` as the program wrote them: text, escape sequences, partial sequences.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut *self.term.borrow_mut(), bytes);
    }

    /// Reflow the grid to `size`. Every row is damaged afterwards, since reflow rewraps them.
    pub fn resize(&mut self, size: Size) {
        let size = size.clamped();
        self.term.borrow_mut().resize(size);
        self.size = size;
    }

    /// The grid's size, as the engine holds it: never narrower than two columns or shorter than one
    /// row, whatever size was asked for.
    pub fn size(&self) -> Size {
        self.size
    }

    /// Where the caret is, and whether the view should draw it.
    pub fn cursor(&self) -> Cursor {
        let term = self.term.borrow();
        let content = term.renderable_content();
        let point = content.cursor.point;
        // The caret is at a grid line, which is only a row of the viewport while the viewport sits
        // on the live screen: scrolled back by one line it is below the last row.
        let row = point_to_viewport(content.display_offset, point)
            .map(|point| point.line)
            .filter(|line| *line < self.size.rows);
        Cursor {
            col: point.column.0,
            row: row.unwrap_or(0),
            visible: content.cursor.shape != CursorShape::Hidden && row.is_some(),
            shape: shape(content.cursor.shape),
        }
    }

    /// One visible row, `y` counted from the top of the viewport, with colours resolved. Empty when
    /// `y` is past the last row.
    ///
    /// This allocates: it is called for the rows [`Terminal::damage`] names, not for the whole
    /// screen.
    pub fn row(&self, y: usize) -> Vec<Cell> {
        if y >= self.size.rows {
            return Vec::new();
        }

        let term = self.term.borrow();
        let grid = term.grid();
        let line = Line(y as i32 - grid.display_offset() as i32);
        let overrides = term.colors();
        let row = &grid[line];
        (0..self.size.cols).map(|col| self.resolve_cell(&row[Column(col)], overrides)).collect()
    }

    /// What changed since the last [`Terminal::reset_damage`].
    pub fn damage(&self) -> Damage {
        match self.term.borrow_mut().damage() {
            TermDamage::Full => Damage::Full,
            TermDamage::Partial(lines) => {
                let mut bounds: Option<(usize, usize)> = None;
                for line in lines {
                    bounds = Some(match bounds {
                        None => (line.line, line.line),
                        Some((first, last)) => (first.min(line.line), last.max(line.line)),
                    });
                }
                match bounds {
                    Some((first, last)) => Damage::Lines { first, last },
                    None => Damage::None,
                }
            }
        }
    }

    /// Forget the damage [`Terminal::damage`] reported, so the next read names only what changed
    /// after this point.
    pub fn reset_damage(&mut self) {
        self.term.borrow_mut().reset_damage();
    }

    /// Scroll the viewport by `lines`: negative scrolls back into the history, positive towards the
    /// live screen.
    pub fn scroll(&mut self, lines: i32) {
        self.term.borrow_mut().scroll_display(Scroll::Delta(lines.saturating_neg()));
    }

    /// Put the viewport back on the live screen.
    pub fn scroll_to_bottom(&mut self) {
        self.term.borrow_mut().scroll_display(Scroll::Bottom);
    }

    /// How far the viewport sits above the live screen, in lines: `0` at the bottom.
    pub fn display_offset(&self) -> usize {
        self.term.borrow().grid().display_offset()
    }

    /// The window title the program set with OSC 0/2, if it set one.
    pub fn title(&self) -> Option<String> {
        self.events.title()
    }

    /// Resolve the grid's named and indexed colours through `palette` from now on. Cells already on
    /// screen change with it, because they hold indices, not colours.
    pub fn set_palette(&mut self, palette: Palette) {
        self.palette = palette;
    }

    /// The modes that change what a keystroke means, for `keys::encode`.
    pub fn mode(&self) -> keys::Mode {
        let mode = *self.term.borrow().mode();
        keys::Mode {
            application_cursor: mode.contains(TermMode::APP_CURSOR),
            bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
        }
    }

    /// A cell with its colours resolved and its flags flattened.
    fn resolve_cell(&self, cell: &TermCell, overrides: &Colors) -> Cell {
        let flags = cell.flags;
        let bg = self.resolve(cell.bg, overrides);
        // A hidden cell is its own background: the character is not drawn, whatever it is.
        let fg = if flags.contains(Flags::HIDDEN) {
            bg
        } else {
            self.foreground(cell.fg, flags, overrides)
        };

        Cell {
            ch: cell.c,
            style: Style {
                fg: Some(fg),
                bg: Some(bg),
                bold: flags.contains(Flags::BOLD),
                italic: flags.contains(Flags::ITALIC),
                underline: flags.intersects(Flags::ALL_UNDERLINES),
                strikeout: flags.contains(Flags::STRIKEOUT),
                dim: flags.contains(Flags::DIM),
                inverse: flags.contains(Flags::INVERSE),
            },
            wide_continuation: flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER),
        }
    }

    /// A colour as the grid stores it, resolved to RGB.
    fn resolve(&self, color: Color, overrides: &Colors) -> Rgb {
        match color {
            Color::Spec(rgb) => rgb.into(),
            Color::Named(named) => self.named(named, overrides),
            Color::Indexed(index) => self.indexed(index, overrides),
        }
    }

    /// A cell's foreground, where `DIM` and `BOLD` pick a different entry of the palette.
    ///
    /// Bold text in the bright colour is VS Code's default (`drawBoldTextInBrightColors`), and dim
    /// text takes the palette's dim entry as xterm's does. An explicit RGB value has no entry to
    /// pick, so `DIM` scales it.
    fn foreground(&self, color: Color, flags: Flags, overrides: &Colors) -> Rgb {
        let dim = flags.contains(Flags::DIM);
        let bold = flags.contains(Flags::BOLD);
        match color {
            Color::Spec(rgb) => {
                if dim {
                    Rgb::from(rgb).scaled(DIM_FACTOR)
                } else {
                    rgb.into()
                }
            },
            Color::Named(named) => {
                if dim {
                    self.named(named.to_dim(), overrides)
                } else if bold {
                    self.named(named.to_bright(), overrides)
                } else {
                    self.named(named, overrides)
                }
            },
            Color::Indexed(index) => {
                let index = match (dim, bold, index) {
                    // The bright half dims to the normal one, and the normal half has dim entries
                    // of its own (`NamedColor::DimBlack` onwards). The cube and the grays have
                    // neither, so they keep the colour they name.
                    (true, _, 8..=15) => index - 8,
                    (true, _, 0..=7) => return self.dim_ansi(index as usize, overrides),
                    (false, true, 0..=7) => index + 8,
                    _ => index,
                };
                self.indexed(index, overrides)
            },
        }
    }

    /// A named colour: the program's OSC override first, then the palette.
    fn named(&self, named: NamedColor, overrides: &Colors) -> Rgb {
        if let Some(rgb) = overrides[named] {
            return rgb.into();
        }

        let index = named as usize;
        match index {
            0..=15 => self.palette.ansi[index],
            index if index == NamedColor::Foreground as usize => self.palette.foreground,
            index if index == NamedColor::Background as usize => self.palette.background,
            index if index == NamedColor::Cursor as usize => self.palette.cursor,
            index if index == NamedColor::BrightForeground as usize => self.palette.foreground,
            index if index == NamedColor::DimForeground as usize => {
                self.palette.foreground.scaled(DIM_FACTOR)
            },
            // `DimBlack` through `DimWhite`, in the same order as the ANSI ones.
            index
                if index >= NamedColor::DimBlack as usize
                    && index < NamedColor::DimForeground as usize =>
            {
                self.dim_ansi(index - NamedColor::DimBlack as usize, overrides)
            },
            // Which leaves nothing the enum can hold: a named colour resolves to the foreground.
            _ => self.palette.foreground,
        }
    }

    /// A 256-colour index: the override, then the sixteen ANSI colours, the 6x6x6 cube, the grays.
    fn indexed(&self, index: u8, overrides: &Colors) -> Rgb {
        if let Some(rgb) = overrides[index as usize] {
            return rgb.into();
        }

        match index {
            0..=15 => self.palette.ansi[index as usize],
            16..=231 => {
                let index = index as usize - 16;
                let step = |value: usize| {
                    if value == 0 { 0 } else { (value * 40 + 55) as u8 }
                };
                Rgb { r: step(index / 36), g: step(index / 6 % 6), b: step(index % 6) }
            },
            // 232 through 255: eight plus ten a step.
            _ => {
                let level = (8 + (index as u16 - 232) * 10) as u8;
                Rgb { r: level, g: level, b: level }
            },
        }
    }

    /// The dim variant of one of the sixteen ANSI colours.
    fn dim_ansi(&self, index: usize, overrides: &Colors) -> Rgb {
        debug_assert!(index < self.palette.ansi.len(), "an ANSI colour index");
        let dim_index = NamedColor::DimBlack as usize + index;
        overrides[dim_index].map_or_else(|| self.palette.ansi[index].scaled(DIM_FACTOR), Rgb::from)
    }
}

/// `0` block, `1` beam, `2` underline: the three shapes the view draws.
fn shape(shape: CursorShape) -> u8 {
    match shape {
        CursorShape::Beam => 1,
        CursorShape::Underline => 2,
        // A hollow block is a block, and a hidden cursor is not drawn at all.
        CursorShape::Block | CursorShape::HollowBlock | CursorShape::Hidden => 0,
    }
}

/// Where the engine's events go: there is no pty and no window behind this terminal, so the title is
/// the one event a page acts on. Clipboard writes (OSC 52), pty replies (`ESC [ 6 n`, the colour
/// queries) and the bell are dropped: nothing is listening on the other side.
#[derive(Clone, Default)]
struct Events {
    title: Rc<RefCell<Option<String>>>,
}

impl Events {
    fn title(&self) -> Option<String> {
        self.title.borrow().clone()
    }
}

impl EventListener for Events {
    fn send_event(&self, event: Event) {
        match event {
            Event::Title(title) => *self.title.borrow_mut() = Some(title),
            Event::ResetTitle => *self.title.borrow_mut() = None,
            _ => (),
        }
    }
}

/// `vte`'s synchronized-update timeout, on the page's clock.
///
/// `vte`'s own `StdSyncHandler` reads `std::time::Instant`, whose `now()` panics with "time not
/// implemented on this platform" on `wasm32-unknown-unknown`, so the embedder supplies the clock:
/// `web_time::Instant` is `std::time::Instant` off wasm and `performance.now()` on it
/// (`crates/app/src/clock.rs`).
///
/// What it buys: the bytes between `CSI ? 2026 h` and `CSI ? 2026 l` are buffered and interpreted
/// as one update instead of as they arrive, so a program that brackets a repaint - a progress bar,
/// `vim` - is painted once rather than mid-update. `pending_timeout` answers whether an update is
/// open, as `vte`'s own handler does: the deadline is set for a clock a caller may read, and an
/// update is closed by its terminating `l` or by `vte` when the buffer passes its size ceiling.
#[derive(Default)]
pub struct WebTimeout {
    timeout: Option<Instant>,
}

impl Timeout for WebTimeout {
    fn set_timeout(&mut self, duration: Duration) {
        self.timeout = Some(Instant::now() + duration);
    }

    fn clear_timeout(&mut self) {
        self.timeout = None;
    }

    fn pending_timeout(&self) -> bool {
        self.timeout.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terminal(cols: usize, rows: usize) -> Terminal {
        Terminal::new(Size { cols, rows }, 64)
    }

    /// The visible text of a row, with the grid's padding spaces taken off the end.
    fn text(term: &Terminal, row: usize) -> String {
        term.row(row).iter().map(|cell| cell.ch).collect::<String>().trim_end().to_string()
    }

    #[test]
    fn sgr_names_a_colour_and_sets_the_attributes() {
        let mut term = terminal(16, 2);
        term.feed(b"\x1b[31mR\x1b[0m");
        let cell = term.row(0)[0];
        assert_eq!(cell.ch, 'R');
        assert_eq!(cell.style.fg, Some(Palette::default().ansi[1]));
        assert_eq!(cell.style.bg, Some(Palette::default().background));
        // Reset took the attributes with it: the cell after it is plain.
        let plain = Style {
            fg: Some(Palette::default().foreground),
            bg: Some(Palette::default().background),
            ..Style::default()
        };
        assert_eq!(term.row(0)[1].style, plain);

        term.feed(b"\x1b[3;4;9mI");
        let style = term.row(0)[1].style;
        assert!(style.italic && style.underline && style.strikeout);
        assert!(!style.bold && !style.dim && !style.inverse);

        term.feed(b"\x1b[0;1mB");
        let style = term.row(0)[2].style;
        assert!(style.bold);
    }

    #[test]
    fn bold_takes_the_bright_colour_and_dim_the_dim_one() {
        let palette = Palette::default();
        let mut term = terminal(16, 2);
        term.feed(b"\x1b[1;31mB");
        assert_eq!(term.row(0)[0].style.fg, Some(palette.ansi[9]), "bold red is bright red");

        term.feed(b"\x1b[0;2mD");
        let style = term.row(0)[1].style;
        assert!(style.dim);
        assert_eq!(style.fg, Some(Rgb { r: 135, g: 135, b: 135 }), "dim foreground");

        // 256-colour bold: the normal half moves to the bright one, and the bright half dims to
        // the normal one.
        term.feed(b"\x1b[0;1;38;5;1mI");
        assert_eq!(term.row(0)[2].style.fg, Some(palette.ansi[9]));
        term.feed(b"\x1b[0;2;38;5;9mI");
        assert_eq!(term.row(0)[3].style.fg, Some(palette.ansi[1]), "bright dims to normal");

        // An index in the cube has no dim entry of its own: it keeps the colour it names.
        term.feed(b"\x1b[0;2;38;5;196mC");
        assert_eq!(term.row(0)[4].style.fg, Some(Rgb { r: 255, g: 0, b: 0 }));
    }

    #[test]
    fn cursor_follows_carriage_return_line_feed_and_cup() {
        let mut term = terminal(16, 4);
        term.feed(b"ab");
        assert_eq!((term.cursor().col, term.cursor().row), (2, 0));

        term.feed(b"\r");
        assert_eq!((term.cursor().col, term.cursor().row), (0, 0));

        term.feed(b"\n");
        assert_eq!((term.cursor().col, term.cursor().row), (0, 1), "a line feed keeps the column");

        term.feed(b"cd\r\n");
        assert_eq!((term.cursor().col, term.cursor().row), (0, 2));
        assert_eq!(text(&term, 1), "cd");

        term.feed(b"\x1b[H");
        assert_eq!((term.cursor().col, term.cursor().row), (0, 0), "ESC [ H is home");

        term.feed(b"\x1b[3;4H");
        assert_eq!((term.cursor().col, term.cursor().row), (3, 2), "ESC [ row ; column H is 1-based");
        assert!(term.cursor().visible);
        assert_eq!(term.cursor().shape, 0);
    }

    #[test]
    fn the_cursor_can_be_hidden_and_reshaped() {
        let mut term = terminal(8, 2);
        term.feed(b"\x1b[?25l");
        assert!(!term.cursor().visible);
        term.feed(b"\x1b[?25h");
        assert!(term.cursor().visible);

        term.feed(b"\x1b[4 q");
        assert_eq!(term.cursor().shape, 2, "a steady underline");
        term.feed(b"\x1b[5 q");
        assert_eq!(term.cursor().shape, 1, "a blinking beam");
        term.feed(b"\x1b[2 q");
        assert_eq!(term.cursor().shape, 0, "a steady block");
    }

    #[test]
    fn erase_in_line_clears_from_the_cursor_to_the_end() {
        let mut term = terminal(16, 2);
        term.feed(b"abcdef");
        assert_eq!(text(&term, 0), "abcdef");
        term.feed(b"\r\x1b[2C\x1b[K");
        assert_eq!(text(&term, 0), "ab", "ESC [ K erased from column 2");

        term.feed(b"\x1b[2K");
        assert_eq!(text(&term, 0), "", "ESC [ 2 K erased the whole line");

        term.feed(b"\x1b[Habcdef\r\x1b[3C\x1b[1K");
        assert_eq!(text(&term, 0), "    ef", "ESC [ 1 K erased up to the cursor");
    }

    #[test]
    fn the_alternate_screen_gives_the_normal_grid_back() {
        let mut term = terminal(16, 3);
        term.feed(b"main\r\n$ ");
        assert_eq!(text(&term, 0), "main");

        term.feed(b"\x1b[?1049h");
        assert_eq!(text(&term, 0), "", "the alternate screen starts clear");
        term.feed(b"\x1b[Halternate");
        assert_eq!(text(&term, 0), "alternate");

        term.feed(b"\x1b[?1049l");
        assert_eq!(text(&term, 0), "main", "the normal grid comes back");
        assert_eq!(text(&term, 1), "$");
    }

    #[test]
    fn a_wide_character_marks_its_continuation_cell() {
        let mut term = terminal(16, 2);
        term.feed("漢字".as_bytes());
        let row = term.row(0);
        assert_eq!(row[0].ch, '漢');
        assert!(!row[0].wide_continuation);
        assert_eq!(row[1].ch, ' ');
        assert!(row[1].wide_continuation, "the second half of a wide glyph is not drawn twice");
        assert_eq!(row[2].ch, '字');
        assert!(row[3].wide_continuation);
        assert_eq!(term.cursor().col, 4);
    }

    #[test]
    fn indexed_and_true_colour() {
        let palette = Palette::default();
        let mut term = terminal(16, 2);
        // 196 is the cube's pure red, 232 its darkest gray.
        term.feed(b"\x1b[38;5;196mR\x1b[48;5;232m.");
        let row = term.row(0);
        assert_eq!(row[0].style.fg, Some(Rgb { r: 255, g: 0, b: 0 }));
        assert_eq!(row[1].style.bg, Some(Rgb { r: 8, g: 8, b: 8 }));

        term.feed(b"\x1b[0;38;2;1;2;3mT");
        assert_eq!(term.row(0)[2].style.fg, Some(Rgb { r: 1, g: 2, b: 3 }));

        // 8 is the bright black of the palette, not one of the cube's colours.
        term.feed(b"\x1b[0;38;5;8m8");
        assert_eq!(term.row(0)[3].style.fg, Some(palette.ansi[8]));
    }

    #[test]
    fn a_colour_the_program_sets_wins_over_the_palette() {
        let mut term = terminal(16, 2);
        term.feed(b"\x1b]4;1;#00ff00\x07");
        term.feed(b"\x1b[31mG");
        assert_eq!(term.row(0)[0].style.fg, Some(Rgb { r: 0, g: 255, b: 0 }));
    }

    #[test]
    fn set_palette_resolves_the_cells_already_on_screen() {
        let mut term = terminal(16, 2);
        term.feed(b"\x1b[31mr");
        let mut palette = Palette::default();
        palette.ansi[1] = Rgb { r: 1, g: 2, b: 3 };
        palette.background = Rgb { r: 4, g: 5, b: 6 };
        palette.foreground = Rgb { r: 7, g: 8, b: 9 };
        term.set_palette(palette);

        let cell = term.row(0)[0];
        assert_eq!(cell.style.fg, Some(Rgb { r: 1, g: 2, b: 3 }));
        assert_eq!(cell.style.bg, Some(Rgb { r: 4, g: 5, b: 6 }));
        assert_eq!(term.row(0)[1].style.fg, Some(Rgb { r: 7, g: 8, b: 9 }));
    }

    #[test]
    fn inverse_is_flagged_not_swapped() {
        let mut term = terminal(16, 2);
        term.feed(b"\x1b[7mI");
        let style = term.row(0)[0].style;
        assert!(style.inverse);
        assert_eq!(style.fg, Some(Palette::default().foreground));
        assert_eq!(style.bg, Some(Palette::default().background));
    }

    #[test]
    fn scroll_backs_into_the_history_and_returns() {
        let mut term = terminal(8, 2);
        term.feed(b"one\r\ntwo\r\nthree");
        assert_eq!(text(&term, 0), "two");
        assert_eq!(text(&term, 1), "three");
        assert_eq!(term.display_offset(), 0);

        term.scroll(-1);
        assert_eq!(term.display_offset(), 1);
        assert_eq!(text(&term, 0), "one");
        assert_eq!(text(&term, 1), "two");
        assert!(!term.cursor().visible, "the caret is not in a history viewport");

        // Back past the top of the history clamps at the oldest line.
        term.scroll(-100);
        assert_eq!(term.display_offset(), 1);

        term.scroll(1);
        assert_eq!(term.display_offset(), 0);
        term.scroll(-1);
        term.scroll_to_bottom();
        assert_eq!(term.display_offset(), 0);
        assert_eq!(text(&term, 0), "two");
    }

    #[test]
    fn damage_is_the_lines_that_changed() {
        let mut term = terminal(16, 3);
        assert_eq!(term.damage(), Damage::Full, "a new terminal is fully damaged");
        term.reset_damage();

        term.feed(b"one line");
        assert_eq!(term.damage(), Damage::Lines { first: 0, last: 0 });
        term.reset_damage();

        term.feed(b"\r\nsecond");
        assert_eq!(term.damage(), Damage::Lines { first: 0, last: 1 }, "the caret left row 0");
        term.reset_damage();

        // What `reset_damage` cleared is the rows that changed; the engine reports the caret's own
        // cell on every read, so the view always repaints it.
        assert_eq!(term.damage(), Damage::Lines { first: 1, last: 1 });

        term.reset_damage();
        term.resize(Size { cols: 16, rows: 2 });
        assert_eq!(term.damage(), Damage::Full, "a resize rewraps every row");
    }

    #[test]
    fn damage_is_none_over_a_viewport_that_shows_only_history() {
        let mut term = terminal(8, 2);
        term.feed(b"one\r\ntwo\r\nthree\r\nfour");
        term.scroll(-3);
        assert_eq!(term.display_offset(), 2, "the two lines that scrolled out of a two-row grid");
        // Scrolling marks everything as damaged; reading it and resetting leaves nothing to say,
        // because the engine does not track damage for a viewport that is all history.
        assert_eq!(term.damage(), Damage::Full);
        term.reset_damage();
        assert_eq!(term.damage(), Damage::None);
    }

    #[test]
    fn a_sequence_split_across_two_writes_still_lands() {
        let mut term = terminal(8, 2);
        term.feed(b"a\x1b[");
        term.feed(b"31mR");
        assert_eq!(term.row(0)[0].ch, 'a');
        assert_eq!(term.row(0)[1].style.fg, Some(Palette::default().ansi[1]));
    }

    #[test]
    fn a_synchronized_update_is_painted_in_one_go() {
        let mut term = terminal(16, 2);
        term.feed(b"\x1b[?2026hhalf");
        assert_eq!(text(&term, 0), "", "an open update holds its bytes instead of painting them");
        term.feed(b" a line\x1b[?2026l");
        assert_eq!(text(&term, 0), "half a line", "and paints them together when it closes");
    }

    #[test]
    fn the_sync_timeout_is_a_clock_and_not_a_constant() {
        let mut timeout = WebTimeout::default();
        // The deadline is the page's clock: this line stops compiling if the field ever goes back to
        // `std::time::Instant`, whose `now()` panics on `wasm32-unknown-unknown`.
        let _: Option<web_time::Instant> = timeout.timeout;
        assert!(!timeout.pending_timeout(), "no update is open");
        timeout.set_timeout(Duration::from_millis(150));
        assert!(timeout.pending_timeout(), "an update is open once a deadline is set");
        timeout.clear_timeout();
        assert!(!timeout.pending_timeout(), "and closed once it is cleared");

        // An expiry the clock itself would notice cannot be tested without a sleep: `pending_timeout`
        // answers whether an update is open, as `vte`'s own `StdSyncHandler` does, and `vte` reads the
        // deadline nowhere, so nothing here consults the clock after `set_timeout` returns.
    }

    #[test]
    fn the_title_is_what_the_program_set() {
        let mut term = terminal(8, 2);
        assert_eq!(term.title(), None);
        term.feed(b"\x1b]0;a title\x07");
        assert_eq!(term.title(), Some("a title".to_string()));
        term.feed(b"\x1b]2;another\x1b\\");
        assert_eq!(term.title(), Some("another".to_string()));
    }

    #[test]
    fn mode_reports_application_cursor_and_bracketed_paste() {
        let mut term = terminal(8, 2);
        assert!(!term.mode().application_cursor && !term.mode().bracketed_paste);
        term.feed(b"\x1b[?1h\x1b[?2004h");
        assert!(term.mode().application_cursor && term.mode().bracketed_paste);
        term.feed(b"\x1b[?1l\x1b[?2004l");
        assert!(!term.mode().application_cursor && !term.mode().bracketed_paste);
    }

    #[test]
    fn resize_refits_the_grid_and_the_rows() {
        let mut term = terminal(16, 3);
        term.feed(b"abcdefghij\r\nsecond");
        term.resize(Size { cols: 6, rows: 2 });
        assert_eq!(term.size(), Size { cols: 6, rows: 2 });
        assert_eq!(term.row(0).len(), 6);
        // The long row wraps into two, so the viewport keeps its last two lines.
        assert_eq!(text(&term, 0), "ghij");
        assert_eq!(text(&term, 1), "second");

        // A panel laid out at nothing is given the smallest grid the engine holds.
        term.resize(Size { cols: 0, rows: 0 });
        assert_eq!(term.size(), Size { cols: term::MIN_COLUMNS, rows: term::MIN_SCREEN_LINES });
        assert_eq!(term.row(0).len(), term::MIN_COLUMNS);
        assert!(term.row(1).is_empty(), "a row past the viewport has no cells");
    }
}

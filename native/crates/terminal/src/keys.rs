//! A keystroke to the bytes a terminal sends.
//!
//! The table is xterm.js's, because the terminal this one stands in for is VS Code's: `evaluateKeyboardEvent` in
//! `upstream/node_modules/.pnpm/@xterm+xterm@*/node_modules/@xterm/xterm/src/common/input/Keyboard.ts`, and
//! `prepareTextForTerminal`/`bracketTextForPaste` in its `browser/Clipboard.ts` for a paste. Where the engine's own
//! terminal app overlaps it agrees: `alacritty/src/config/bindings.rs` sends `ESC O H`, `ESC O F` and `ESC O A`..`ESC O D`
//! for Home, End and the arrows under `APP_CURSOR`, and `alacritty/src/event.rs`'s `paste` brackets with `ESC [ 200 ~`
//! and `ESC [ 201 ~` in the same mode.
//!
//! `Alt` is the meta prefix in front of a character and the `2` bit of a sequence's parameter on a named key: `Alt+a`
//! is `ESC a`, and `Alt+Up` is `ESC [ 1 ; 3 A` rather than `ESC ESC [ A`. That is xterm.js's answer and xterm's
//! `modifyCursorKeys` resource, where `Alt` is part of the parameter so a program can tell `Alt+Left` from `Left`.
//!
//! A keystroke the terminal does not own answers no bytes, and the view hands it back to the workbench: a chord the
//! page keeps for itself ([`reserved`]), anything with the platform's own modifier held (`Cmd`, `Win`), and any name
//! this table does not hold (`capslock`, `f13`, `dead`, a multi-code-point grapheme).

/// The byte that starts every sequence here, and the answer for `Escape` itself.
const ESC: u8 = 0x1b;

/// What the workbench knows about a keystroke, flattened so this crate needs no gpui dependency and can
/// be tested on the host.
///
/// `key` is gpui's keystroke name, lowercased: a single character as itself (`a`, `1`, `[`, `é`), and `enter`,
/// `tab`, `backspace`, `escape`, `space`, `delete`, `insert`, `home`, `end`, `pageup`, `pagedown`, `left`, `right`,
/// `up`, `down`, `f1`..`f12` for the rest. `shift` is separate from the character the way gpui reports it.
#[derive(Clone, Copy, Debug)]
pub struct Key<'a> {
    pub key: &'a str,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub platform: bool,
}

/// The modes that change what a key means: `TermMode::APP_CURSOR` sends `ESC O A` where the normal mode
/// sends `ESC [ A`, and bracketed paste wraps a paste in `ESC [ 200 ~` … `ESC [ 201 ~`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mode {
    pub application_cursor: bool,
    pub bracketed_paste: bool,
}

/// The bytes to write for `key`, or none when the keystroke is not the terminal's to send.
pub fn encode(key: &Key<'_>, mode: &Mode) -> Vec<u8> {
    // `Cmd` and `Win` are the platform's before they are anyone else's: a terminal never receives them (a macOS
    // terminal's `Cmd+C` is a copy, not a byte), and a page's `Cmd` chord is the browser's or the workbench's.
    if key.platform || reserved(key) {
        return Vec::new();
    }

    match key.key {
        // The keys whose answer is a control byte, where `Alt` is the meta prefix on that byte.
        "enter" => prefixed(key.alt, b"\r"),
        "tab" if key.shift => b"\x1b[Z".to_vec(),
        "tab" => prefixed(key.alt, b"\t"),
        "backspace" if key.ctrl => prefixed(key.alt, &[0x08]),
        "backspace" => prefixed(key.alt, &[0x7f]),
        "escape" => prefixed(key.alt, &[ESC]),
        "space" => character(key, ' '),

        // The cursor keys and Home/End: `ESC O x` under application cursor mode, `ESC [ x` otherwise, and the
        // modifier parameter once Shift, Alt or Ctrl is held - application mode does not change that form.
        "up" => cursor(key, mode, b'A'),
        "down" => cursor(key, mode, b'B'),
        "right" => cursor(key, mode, b'C'),
        "left" => cursor(key, mode, b'D'),
        "home" => cursor(key, mode, b'H'),
        "end" => cursor(key, mode, b'F'),

        // The `~` keys. xterm's terminfo gives Insert, Delete, PageUp and PageDown one spelling each, so
        // application cursor mode does not reach them.
        "insert" => tilde(key, 2),
        "delete" => tilde(key, 3),
        "pageup" => tilde(key, 5),
        "pagedown" => tilde(key, 6),

        // F1-F4 are the SS3 pair `ESC O P`..`ESC O S`; F5-F12 the `~` numbering that skips 16 and 22.
        "f1" => function(key, b'P'),
        "f2" => function(key, b'Q'),
        "f3" => function(key, b'R'),
        "f4" => function(key, b'S'),
        "f5" => tilde(key, 15),
        "f6" => tilde(key, 17),
        "f7" => tilde(key, 18),
        "f8" => tilde(key, 19),
        "f9" => tilde(key, 20),
        "f10" => tilde(key, 21),
        "f11" => tilde(key, 23),
        "f12" => tilde(key, 24),

        // Anything else is one character, or a name this table does not hold - which is the workbench's.
        name => match one(name) {
            Some(c) => character(key, c),
            None => Vec::new(),
        },
    }
}

/// The bytes to write for a paste: the text itself, wrapped in `ESC [ 200 ~` … `ESC [ 201 ~` when the program on
/// the other side asked for bracketed paste (`DECSET 2004`), so it can tell a paste from typing.
pub fn paste(text: &str, mode: &Mode) -> Vec<u8> {
    // A line break is the carriage return Enter sends, in a paste as in a keystroke: a copied three-line script
    // is three commands in a shell, not one line with `\n` in the middle of it.
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if !mode.bracketed_paste {
        return text.into_bytes();
    }

    let mut out = Vec::with_capacity(text.len() + 12);
    out.extend_from_slice(b"\x1b[200~");
    // An `ESC` in the pasted text is shown as `␛` (U+241B) rather than sent: a paste is data, and one that held a
    // sequence could end the bracket it is inside, or send what it reads as. xterm.js does the same, and the text
    // a user sees is unchanged.
    let text = text.replace(ESC as char, "\u{241b}");
    out.extend_from_slice(text.as_bytes());
    out.extend_from_slice(b"\x1b[201~");
    out
}

/// One character: a C0 control under `Ctrl`, its own UTF-8 otherwise, and `ESC` in front of either under `Alt`.
fn character(key: &Key<'_>, c: char) -> Vec<u8> {
    if key.ctrl {
        // `Ctrl` + `Shift` is not a C0 control - `Ctrl+Shift+C` is a copy, not `^C` - so a terminal sends the three
        // chords that are the only way a keyboard produces `^@`, `^^` and `^_`, and nothing for the rest. With `Alt`
        // held the control wins and the meta prefix goes in front of it, which is how a shell reads `ESC ^A`.
        let byte = if key.shift && !key.alt {
            shifted_control(c)
        } else {
            control(c)
        };
        return match byte {
            Some(byte) => prefixed(key.alt, &[byte]),
            None => Vec::new(),
        };
    }

    let c = if key.shift { shifted(c) } else { c };
    let mut buf = [0u8; 4];
    prefixed(key.alt, c.encode_utf8(&mut buf).as_bytes())
}

/// The C0 control a `Ctrl` + character sends, which is ASCII's own table: `Ctrl` clears bits 6 and 7, so `Ctrl+a`
/// is 0x01, `Ctrl+[` is `ESC` and `Ctrl+space` is NUL. The punctuation is here both as itself (`^`, `_`, `?`, `/`)
/// and on the digit or symbol that produces it on the arrangement a terminal assumes (`6`, `-`, `8`), because gpui's
/// key is whichever the layout yields; `Ctrl+2` and `Ctrl+@` are NUL because xterm's own table says so.
fn control(c: char) -> Option<u8> {
    Some(match c {
        ' ' | '@' | '2' => 0x00,
        'a'..='z' => c as u8 - b'a' + 1,
        'A'..='Z' => c as u8 - b'A' + 1,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' => 0x1e,
        '_' | '-' | '/' | '7' => 0x1f,
        '?' | '8' => 0x7f,
        _ => return None,
    })
}

/// The C0 control `Ctrl` + `Shift` sends, which in a terminal's table is three chords and no others.
fn shifted_control(c: char) -> Option<u8> {
    Some(match c {
        '2' | '@' => 0x00,
        '6' | '^' => 0x1e,
        '-' | '_' => 0x1f,
        _ => return None,
    })
}

/// The character a `Shift`ed key produces, because gpui reports the unshifted one: `Shift+a` is `A` and `Shift+1`
/// is `!` on the arrangement a terminal assumes. A character that is already shifted is not a key here and passes
/// through, so a view that hands over the shifted character instead gets the same bytes.
fn shifted(c: char) -> char {
    match c {
        'a'..='z' => c.to_ascii_uppercase(),
        '1' => '!',
        '2' => '@',
        '3' => '#',
        '4' => '$',
        '5' => '%',
        '6' => '^',
        '7' => '&',
        '8' => '*',
        '9' => '(',
        '0' => ')',
        '-' => '_',
        '=' => '+',
        '[' => '{',
        ']' => '}',
        '\\' => '|',
        ';' => ':',
        '\'' => '"',
        ',' => '<',
        '.' => '>',
        '/' => '?',
        '`' => '~',
        other => other,
    }
}

/// The chords a page keeps for itself, so the view can hand them back to the workbench instead of typing them into a
/// shell nobody is looking at.
///
/// `native/crates/app/src/keybindings/web.json` names the eight a browser acts on before a page's listener runs -
/// `Ctrl+W`, `Ctrl+T`, `Ctrl+N`, their shifted forms, and `Ctrl+Tab`/`Ctrl+Shift+Tab` - and the page takes `Ctrl+``
/// itself in the capture phase to toggle the terminal (`web/app/index.html`, which matches every spelling the key has
/// on a layout). None of them keeps `Alt`, which is why an `Alt` chord is the shell's again: `Ctrl+Alt+A` sends `ESC`
/// `^A` where `Ctrl+W` sends nothing at all.
fn reserved(key: &Key<'_>) -> bool {
    if !key.ctrl || key.alt {
        return false;
    }
    matches!(key.key, "`" | "´" | "dead" | "w" | "t" | "n" | "tab")
}

/// A byte with the meta prefix `Alt` puts in front of it.
fn prefixed(alt: bool, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 1);
    if alt {
        out.push(ESC);
    }
    out.extend_from_slice(bytes);
    out
}

/// What a modifier is worth in a sequence's parameter: `1 + Shift + 2 Alt + 4 Ctrl`, and 1 when none is held.
fn parameter(key: &Key<'_>) -> u8 {
    1 + u8::from(key.shift) + 2 * u8::from(key.alt) + 4 * u8::from(key.ctrl)
}

/// A cursor key: `ESC O <last>` under application cursor mode, `ESC [ <last>` otherwise, and `ESC [ 1 ; <n> <last>`
/// once a modifier is held.
fn cursor(key: &Key<'_>, mode: &Mode, last: u8) -> Vec<u8> {
    let n = parameter(key);
    if n == 1 {
        return vec![ESC, if mode.application_cursor { b'O' } else { b'[' }, last];
    }
    parameterized(b"\x1b[1;", n, last)
}

/// A `~` key, with the modifier parameter when one is held: `ESC [ 5 ~`, `ESC [ 5 ; 2 ~`.
fn tilde(key: &Key<'_>, code: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(8);
    out.push(ESC);
    out.push(b'[');
    number(&mut out, code);
    let n = parameter(key);
    if n != 1 {
        out.push(b';');
        number(&mut out, n);
    }
    out.push(b'~');
    out
}

/// F1-F4: `ESC O <last>` with nothing held, and the parameterized form once a modifier is.
fn function(key: &Key<'_>, last: u8) -> Vec<u8> {
    let n = parameter(key);
    if n == 1 {
        return vec![ESC, b'O', last];
    }
    parameterized(b"\x1b[1;", n, last)
}

/// `ESC [ 1 ; <n> <last>`, the shape the arrows, Home, End and F1-F4 share once a modifier is held.
fn parameterized(open: &[u8], n: u8, last: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(open.len() + 2);
    out.extend_from_slice(open);
    number(&mut out, n);
    out.push(last);
    out
}

/// A sequence's number in decimal. Every number here is 1..=24, so at most two digits and no `format!` per keystroke.
fn number(out: &mut Vec<u8>, value: u8) {
    if value >= 10 {
        out.push(b'0' + value / 10);
    }
    out.push(b'0' + value % 10);
}

/// The one character a key name stands for, or none when the name is not a character.
fn one(name: &str) -> Option<char> {
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => Some(c),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A keystroke, spelled out: the modifiers it takes are the ones the test says it has.
    fn key(name: &'static str, ctrl: bool, alt: bool, shift: bool) -> Key<'static> {
        Key {
            key: name,
            ctrl,
            alt,
            shift,
            platform: false,
        }
    }

    fn plain(name: &'static str) -> Key<'static> {
        key(name, false, false, false)
    }

    fn ctrl(name: &'static str) -> Key<'static> {
        key(name, true, false, false)
    }

    fn alt(name: &'static str) -> Key<'static> {
        key(name, false, true, false)
    }

    fn shift(name: &'static str) -> Key<'static> {
        key(name, false, false, true)
    }

    fn ctrl_alt(name: &'static str) -> Key<'static> {
        key(name, true, true, false)
    }

    fn ctrl_shift(name: &'static str) -> Key<'static> {
        key(name, true, false, true)
    }

    fn alt_shift(name: &'static str) -> Key<'static> {
        key(name, false, true, true)
    }

    fn ctrl_alt_shift(name: &'static str) -> Key<'static> {
        key(name, true, true, true)
    }

    fn platform(name: &'static str) -> Key<'static> {
        Key {
            key: name,
            ctrl: false,
            alt: false,
            shift: false,
            platform: true,
        }
    }

    fn assert_cases(cases: &[(Key<'static>, &[u8])], mode: &Mode) {
        for (key, expected) in cases {
            assert_eq!(encode(key, mode).as_slice(), *expected, "{key:?}");
        }
    }

    /// The table: every keystroke the terminal owns, as the exact bytes a shell receives for it.
    #[test]
    fn the_table_is_the_bytes_a_terminal_sends() {
        let cases: &[(Key<'static>, &[u8])] = &[
            // A printable character is its own UTF-8, and `Shift` is the character a terminal assumes.
            (plain("a"), b"a"),
            (plain("7"), b"7"),
            (shift("a"), b"A"),
            (shift("z"), b"Z"),
            (shift("1"), b"!"),
            (shift("6"), b"^"),
            (shift(";"), b":"),
            (shift("`"), b"~"),
            (shift("A"), b"A"),
            (plain("é"), "é".as_bytes()),
            (plain("space"), b" "),
            (shift("space"), b" "),
            // `Ctrl` clears the top two bits of an ASCII character: the C0 control a shell reads.
            (ctrl("a"), b"\x01"),
            (ctrl("c"), b"\x03"),
            (ctrl("d"), b"\x04"),
            (ctrl("h"), b"\x08"),
            (ctrl("u"), b"\x15"),
            (ctrl("z"), b"\x1a"),
            (ctrl("A"), b"\x01"),
            (ctrl("space"), b"\x00"),
            (ctrl("2"), b"\x00"),
            (ctrl("@"), b"\x00"),
            (ctrl("["), b"\x1b"),
            (ctrl("3"), b"\x1b"),
            (ctrl("\\"), b"\x1c"),
            (ctrl("]"), b"\x1d"),
            (ctrl("6"), b"\x1e"),
            (ctrl("^"), b"\x1e"),
            (ctrl("-"), b"\x1f"),
            (ctrl("_"), b"\x1f"),
            (ctrl("/"), b"\x1f"),
            (ctrl("?"), b"\x7f"),
            (ctrl("8"), b"\x7f"),
            (ctrl_shift("6"), b"\x1e"),
            (ctrl_shift("-"), b"\x1f"),
            (ctrl_shift("2"), b"\x00"),
            // `Alt` is the meta prefix in front of a character, and in front of a control.
            (alt("a"), b"\x1ba"),
            (alt("["), b"\x1b["),
            (alt_shift("a"), b"\x1bA"),
            (alt_shift("1"), b"\x1b!"),
            (ctrl_alt("a"), b"\x1b\x01"),
            (ctrl_alt("w"), b"\x1b\x17"),
            // Enter, Tab, Backspace and Escape send a byte, not a name.
            (plain("enter"), b"\r"),
            (shift("enter"), b"\r"),
            (ctrl("enter"), b"\r"),
            (alt("enter"), b"\x1b\r"),
            (plain("tab"), b"\t"),
            (shift("tab"), b"\x1b[Z"),
            (alt("tab"), b"\x1b\t"),
            (plain("backspace"), b"\x7f"),
            (ctrl("backspace"), b"\x08"),
            (alt("backspace"), b"\x1b\x7f"),
            (plain("escape"), b"\x1b"),
            (alt("escape"), b"\x1b\x1b"),
            // The arrows: `ESC [ x` normally, and the parameter once a modifier is held.
            (plain("up"), b"\x1b[A"),
            (plain("down"), b"\x1b[B"),
            (plain("right"), b"\x1b[C"),
            (plain("left"), b"\x1b[D"),
            (shift("up"), b"\x1b[1;2A"),
            (alt("up"), b"\x1b[1;3A"),
            (ctrl("left"), b"\x1b[1;5D"),
            (ctrl_shift("down"), b"\x1b[1;6B"),
            (ctrl_alt("right"), b"\x1b[1;7C"),
            (ctrl_alt_shift("right"), b"\x1b[1;8C"),
            // Home and End, normal form and parameterized.
            (plain("home"), b"\x1b[H"),
            (plain("end"), b"\x1b[F"),
            (ctrl("home"), b"\x1b[1;5H"),
            (alt("end"), b"\x1b[1;3F"),
            (shift("home"), b"\x1b[1;2H"),
            // Insert, Delete, PageUp and PageDown are the `~` keys.
            (plain("insert"), b"\x1b[2~"),
            (plain("delete"), b"\x1b[3~"),
            (plain("pageup"), b"\x1b[5~"),
            (plain("pagedown"), b"\x1b[6~"),
            (ctrl("delete"), b"\x1b[3;5~"),
            (ctrl("pageup"), b"\x1b[5;5~"),
            (shift("pageup"), b"\x1b[5;2~"),
            (alt("pagedown"), b"\x1b[6;3~"),
            // F1-F4 are the SS3 pair, F5-F12 the `~` numbering that skips 16 and 22.
            (plain("f1"), b"\x1bOP"),
            (plain("f2"), b"\x1bOQ"),
            (plain("f3"), b"\x1bOR"),
            (plain("f4"), b"\x1bOS"),
            (shift("f1"), b"\x1b[1;2P"),
            (plain("f5"), b"\x1b[15~"),
            (plain("f6"), b"\x1b[17~"),
            (plain("f7"), b"\x1b[18~"),
            (plain("f8"), b"\x1b[19~"),
            (plain("f9"), b"\x1b[20~"),
            (plain("f10"), b"\x1b[21~"),
            (plain("f11"), b"\x1b[23~"),
            (plain("f12"), b"\x1b[24~"),
            (ctrl("f12"), b"\x1b[24;5~"),
            (alt("f5"), b"\x1b[15;3~"),
        ];
        assert!(
            cases.len() >= 30,
            "the table holds {} keystrokes",
            cases.len()
        );
        assert_cases(cases, &Mode::default());
    }

    /// Application cursor mode is what a full-screen program sets (`DECSET 1`): the same keys, `ESC O` for the six
    /// that have a second spelling, and nothing else.
    #[test]
    fn application_cursor_mode_changes_the_six_cursor_keys_and_nothing_else() {
        let mode = Mode {
            application_cursor: true,
            ..Mode::default()
        };
        let cases: &[(Key<'static>, &[u8])] = &[
            (plain("up"), b"\x1bOA"),
            (plain("down"), b"\x1bOB"),
            (plain("right"), b"\x1bOC"),
            (plain("left"), b"\x1bOD"),
            (plain("home"), b"\x1bOH"),
            (plain("end"), b"\x1bOF"),
            // No second spelling: xterm's terminfo gives these four one `~` sequence each, so the mode misses them.
            (plain("insert"), b"\x1b[2~"),
            (plain("delete"), b"\x1b[3~"),
            (plain("pageup"), b"\x1b[5~"),
            (plain("pagedown"), b"\x1b[6~"),
            // `ESC O` carries no modifier parameter, so a modified key keeps the CSI form.
            (ctrl("up"), b"\x1b[1;5A"),
            (shift("home"), b"\x1b[1;2H"),
            (alt("end"), b"\x1b[1;3F"),
            // And the keys that were never cursor keys are untouched.
            (plain("f1"), b"\x1bOP"),
            (plain("enter"), b"\r"),
            (plain("a"), b"a"),
            (ctrl("a"), b"\x01"),
        ];
        assert_cases(cases, &mode);
    }

    /// The chords the page reserves answer nothing, so the view hands them back to the workbench: a `^W` typed into
    /// a shell behind a user who pressed a tab close is worse than a chord that does nothing.
    #[test]
    fn a_chord_the_page_keeps_answers_no_bytes() {
        let mode = Mode::default();
        // `web.json`'s eight, and the page's own `Ctrl+`` in every spelling a layout produces for it.
        let reserved: &[Key<'static>] = &[
            ctrl("w"),
            ctrl("t"),
            ctrl("n"),
            ctrl_shift("w"),
            ctrl_shift("t"),
            ctrl_shift("n"),
            ctrl("tab"),
            ctrl_shift("tab"),
            ctrl("`"),
            ctrl("´"),
            ctrl("dead"),
        ];
        for key in reserved {
            assert!(encode(key, &mode).is_empty(), "{key:?} is the page's");
        }
        // Each one would have been a control byte, so the list is a deliberate omission and not a `Ctrl` path that
        // lost its table: the letters keep the byte ASCII gives them, and `Ctrl+U` still sends `^U`.
        assert_eq!(super::control('w'), Some(0x17));
        assert_eq!(super::control('t'), Some(0x14));
        assert_eq!(super::control('n'), Some(0x0e));
        assert_eq!(encode(&ctrl("u"), &mode).as_slice(), b"\x15");
        assert_eq!(encode(&ctrl("["), &mode).as_slice(), b"\x1b");
        // `Ctrl+Tab` is the same chord as `Tab`, and the page keeps it for the browser's tab switch.
        assert_eq!(encode(&plain("tab"), &mode).as_slice(), b"\t");
    }

    /// A name this table does not hold is the workbench's, and so is any chord with the platform's modifier.
    #[test]
    fn a_key_the_terminal_does_not_hold_answers_no_bytes() {
        let mode = Mode::default();
        let unknown: &[Key<'static>] = &[
            plain("capslock"),
            plain("numlock"),
            plain("shift"),
            plain("control"),
            plain("alt"),
            plain("super"),
            plain("menu"),
            plain("printscreen"),
            plain("scrolllock"),
            plain("pause"),
            plain("f13"),
            plain("f24"),
            plain("dead"),
            plain(""),
        ];
        for key in unknown {
            assert!(
                encode(key, &mode).is_empty(),
                "{key:?} is not the terminal's"
            );
        }
        for key in [
            platform("a"),
            platform("up"),
            platform("enter"),
            platform("f1"),
            platform("space"),
        ] {
            assert!(
                encode(&key, &mode).is_empty(),
                "{key:?} belongs to the platform"
            );
        }
        // A character the keyboard cannot produce as a control: `Ctrl` + a letter has a byte, `Ctrl` + a composed
        // character does not.
        assert!(encode(&ctrl("é"), &mode).is_empty());
        assert!(encode(&ctrl("0"), &mode).is_empty());
        assert!(
            encode(&ctrl_shift("a"), &mode).is_empty(),
            "Ctrl+Shift+C is a copy, not ^C"
        );
    }

    /// A paste is the text itself, and the bracket only when the program on the other side asked for it.
    #[test]
    fn a_paste_is_bracketed_only_when_the_program_asked_for_it() {
        let plain = Mode::default();
        let bracketed = Mode {
            bracketed_paste: true,
            ..Mode::default()
        };

        assert_eq!(paste("ls -l", &plain).as_slice(), b"ls -l");
        assert_eq!(paste("", &plain).as_slice(), b"");
        assert_eq!(
            paste("ls -l", &bracketed).as_slice(),
            b"\x1b[200~ls -l\x1b[201~"
        );
        assert_eq!(paste("", &bracketed).as_slice(), b"\x1b[200~\x1b[201~");
        // A line break is the carriage return Enter produces, inside the bracket too.
        assert_eq!(paste("a\nb", &plain).as_slice(), b"a\rb");
        assert_eq!(paste("a\r\nb", &plain).as_slice(), b"a\rb");
        assert_eq!(
            paste("a\r\nb\n", &bracketed).as_slice(),
            b"\x1b[200~a\rb\r\x1b[201~"
        );
        // A multi-byte character is not touched.
        assert_eq!(paste("héllo", &plain).as_slice(), "héllo".as_bytes());
        // An `ESC` in the pasted text cannot leave the bracket it is inside; it is shown, not sent.
        assert_eq!(
            paste("a\x1b[201~b", &bracketed).as_slice(),
            "\x1b[200~a\u{241b}[201~b\x1b[201~".as_bytes()
        );
        // Without the bracket the bytes are the clipboard's own, escapes included: nothing asked for them to change.
        assert_eq!(paste("a\x1b[201~b", &plain).as_slice(), b"a\x1b[201~b");
    }

    /// The modes are independent: bracketed paste is not application cursor mode, and the two together are the
    /// state a full-screen program that reads a paste leaves the terminal in.
    #[test]
    fn the_two_modes_do_not_read_each_other() {
        let mode = Mode {
            application_cursor: true,
            bracketed_paste: true,
        };
        assert_eq!(encode(&plain("up"), &mode).as_slice(), b"\x1bOA");
        assert_eq!(paste("x", &mode).as_slice(), b"\x1b[200~x\x1b[201~");
        assert_eq!(
            Mode::default(),
            Mode {
                application_cursor: false,
                bracketed_paste: false
            }
        );
    }
}

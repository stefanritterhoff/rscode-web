//! The key handling: every keystroke the workbench acts on, in three sets - the palette's and the
//! find widget's, while they are open, and the editor's.

use gpui::{Context, KeyDownEvent, Window};

use crate::find::Field;
use crate::palette::Mode;
use crate::workbench::Workbench;

impl Workbench {
    /// The keys an open quick input owns, the same shape as the find widget's: the palette takes
    /// every keystroke it is given, so a query can never type into the file under it.
    ///
    /// Up and Down move one row and PageUp and PageDown a page - VS Code's quick pick moves the
    /// active item by the rows its list shows and does not wrap; Enter runs the selected row,
    /// Backspace and Space edit the input like any other character, and Escape closes it, which
    /// hands the keyboard back to the editor on the very next keystroke. A modified key no arm
    /// claims is a shortcut this input does not have rather than a character to type.
    pub(crate) fn on_palette_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        let command = modifiers.platform || modifiers.control;
        match keystroke.key.as_str() {
            "escape" => {
                self.palette = None;
                cx.notify();
            }
            "enter" => {
                let index = self.palette.as_ref().map(|palette| palette.index).unwrap_or(0);
                self.palette_accept(index, cx);
            }
            "up" => self.palette_step(-1, cx),
            "down" => self.palette_step(1, cx),
            "pageup" => self.palette_step(-self.palette_page(), cx),
            "pagedown" => self.palette_step(self.palette_page(), cx),
            "backspace" => self.palette_backspace(cx),
            "space" => self.palette_type(" ", cx),
            _ => {
                if command || modifiers.alt {
                    return;
                }
                if let Some(text) = &keystroke.key_char {
                    let text = text.clone();
                    self.palette_type(&text, cx);
                }
            }
        }
    }

    /// The keys an open find widget owns, the same shape as the palette's: the widget takes every
    /// keystroke it is given, and one it does not use goes nowhere rather than into the buffer, so
    /// typing a query cannot type into the file.
    ///
    /// The two replace accelerators are VS Code's own: `replaceAll` on Ctrl/Cmd Alt Enter and
    /// `replaceOne` on Ctrl/Cmd Shift 1, which arrives here as Ctrl/Cmd 1 (see the arm below). Alt+C
    /// is its `toggleFindCaseSensitive`, Tab moves between the query and the replace input, and the
    /// widget has no text undo or selection of its own yet, so Ctrl+Z and Ctrl+A reach nothing while
    /// it is open - Escape first, the way a user leaves the widget.
    pub(crate) fn on_find_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        let command = modifiers.platform || modifiers.control;
        match keystroke.key.as_str() {
            "escape" => self.close_find(cx),
            "enter" if command && modifiers.alt => self.replace_all(cx),
            "enter" => self.find_step(!modifiers.shift, cx),
            // VS Code's `replaceOne` is Ctrl+Shift+1, but gpui_web drops Shift from a symbol
            // keystroke (`keystroke_modifiers`: a browser reports the shifted character as the key,
            // and `shift-!` matches no `!` binding), so the keystroke that arrives here is Ctrl+1
            // and the arm has no Shift to require.
            "1" if command => self.replace_current(cx),
            // Ctrl/Cmd F while the widget is open asks for the query input again rather than
            // opening a second widget.
            "f" if command => {
                self.find.field = Field::Query;
                cx.notify();
            }
            "h" if command => self.open_find(true, cx),
            "c" if modifiers.alt && !command => self.toggle_case(cx),
            "tab" => {
                self.find.field = match self.find.field {
                    Field::Query => Field::Replace,
                    Field::Replace => Field::Query,
                };
                cx.notify();
            }
            "backspace" => {
                self.find.field_mut().pop();
                self.find_land_origin(cx);
            }
            "space" => self.find_type(" ", cx),
            _ => {
                // A modified key that no arm above claimed - Ctrl+Z, Ctrl+A, Ctrl+S - is a
                // shortcut this widget does not have, not a character to type.
                if command || modifiers.alt {
                    return;
                }
                if let Some(text) = &keystroke.key_char {
                    let text = text.clone();
                    self.find_type(&text, cx);
                }
            }
        }
    }

    /// One typed character into the widget's active input. A query that changed lands on the first
    /// match at or after where the search started; the replace input edits nothing else.
    fn find_type(&mut self, text: &str, cx: &mut Context<Self>) {
        if !self.find.open {
            return;
        }
        let query = self.find.field == Field::Query;
        self.find.field_mut().push_str(text);
        if query {
            self.find_land_origin(cx);
        } else {
            cx.notify();
        }
    }

    pub(crate) fn on_key(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        // The workbench owns the keyboard, so the press stops here and the browser is told
        // not to act on it too. gpui_web only calls `prevent_default` for a keystroke whose
        // dispatch it is allowed to keep, and an Enter it does not keep goes on to the
        // browser's own `insertLineBreak` on the IME mirror, which comes back as a second,
        // synthetic Enter - one press typed two newlines, and it reached the buffer even
        // after a menu had already run the row.
        cx.stop_propagation();

        // An open menu owns the keyboard, the way the palette does: nothing it does not use
        // reaches the buffer.
        if self.menu.is_some() {
            self.on_menu_key(event, cx);
            return;
        }

        if self.palette.is_some() {
            self.on_palette_key(event, cx);
            return;
        }

        // The diff view is read-only and owns Escape; every other key stops here rather than
        // editing the buffer its own picture was taken from.
        if self.diff.is_some() {
            self.on_diff_key(event, cx);
            return;
        }

        // The find widget is the fourth owner of the keyboard, and it comes before the buffer:
        // typing a query must never type into the file. Only one overlay is ever open -
        // `open_find`, `open_menu` and `open_diff` close the others - so the order of these
        // does not decide anything a user can reach.
        if self.find.open {
            self.on_find_key(event, cx);
            return;
        }

        // Ctrl or Cmd with Shift and P is the command palette and Ctrl or Cmd P the same input
        // with no prefix, which lists the folder's files - VS Code's two doors. They are answered
        // before the guard below, because an empty workbench still opens its quick input in VS
        // Code, and the palette is how a file comes back after Close All.
        let mods = &event.keystroke.modifiers;
        if (mods.platform || mods.control) && event.keystroke.key == "p" {
            let mode = if mods.shift { Mode::Commands } else { Mode::Files };
            self.open_palette(mode, cx);
            return;
        }

        // No tab open: an empty editor takes no edit and has no buffer to save. Ctrl+W with
        // nothing to close is a no-op, the way VS Code's is.
        if !self.has_tab() {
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
            "a" if modifiers.platform || modifiers.control => self.select_all(cx),
            "x" if modifiers.platform || modifiers.control => self.clip(cx, true),
            "v" if modifiers.platform || modifiers.control => self.paste(cx),
            "s" if modifiers.platform || modifiers.control => self.save(cx),
            // Ctrl or Cmd W closes the active tab. The browser claims this shortcut when the
            // page is a tab of its own, so there it closes the browser's tab instead: the X
            // on the tab is the affordance that always works.
            "w" if modifiers.platform || modifiers.control => {
                let index = self.active;
                self.close(index, cx);
            }
            // Ctrl or Cmd with Shift and D: "Compare Active File with Saved", the diff view.
            "d" if (modifiers.platform || modifiers.control) && modifiers.shift => self.open_diff(cx),
            // Ctrl or Cmd F opens the find widget, Ctrl or Cmd H the same widget with its replace
            // row. Shift is held off F because Ctrl+Shift+F is Find in Files upstream, which this
            // spike has no surface for.
            "f" if (modifiers.platform || modifiers.control) && !modifiers.shift => {
                self.open_find(false, cx);
            }
            "h" if modifiers.platform || modifiers.control => self.open_find(true, cx),
            "z" if modifiers.platform || modifiers.control => self.undo(cx),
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
}

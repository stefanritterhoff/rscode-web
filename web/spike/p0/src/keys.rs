//! The key handling: one keystroke in, one owner out.
//!
//! The workbench owns the keyboard, and what a keystroke means is the registry's answer
//! (`keybindings.rs`), not a `match` arm's: `keys` holds only the order in which the surfaces are
//! offered it. A workbench command - save, the palette, find, the preferences editors - runs from
//! any surface, which is what makes a rebound key rebound everywhere. Everything else is offered
//! to whichever surface owns the keyboard: the menu, the settings editor, the keybindings editor,
//! the palette, the diff view, the find widget, and finally the editor, whose editing commands and
//! typed characters are the registry's too.

use gpui::{Context, KeyDownEvent, Window};

use crate::find::Field;
use crate::keybindings::Resolution;
use crate::workbench::Workbench;

impl Workbench {
    pub(crate) fn on_palette_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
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

        // Resolved once, so the surfaces below all see the same answer - and so a chord's first
        // half is one keystroke, not two lookups.
        let resolution = self.keymap.press(&event.keystroke);
        if let Resolution::Command(command) = resolution {
            if command.workbench() {
                self.perform(command, cx);
                return;
            }
        } else if resolution == Resolution::Chord {
            // Ctrl+K on its way to Ctrl+K Ctrl+S: swallowed, so it types nothing and no widget
            // reads it as a character.
            return;
        }

        // An open menu owns the keyboard, the way the palette does: nothing it does not use
        // reaches the buffer.
        if self.menu.is_some() {
            self.on_menu_key(event, cx);
            return;
        }

        // The two preferences editors come next: the settings editor and the keybindings editor
        // each take every keystroke, and neither edits a buffer.
        if self.settings_view.is_some() {
            self.on_settings_key(event, cx);
            return;
        }

        if self.keyboard_view.is_some() {
            self.on_keyboard_key(event, cx);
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

        // The find widget is the next owner of the keyboard, and it comes before the buffer:
        // typing a query must never type into the file. Only one overlay is ever open -
        // `open_find`, `open_menu` and `open_diff` close the others - so the order of these
        // does not decide anything a user can reach.
        if self.find.open {
            self.on_find_key(event, cx);
            return;
        }

        // No tab open: an empty editor takes no edit and has no buffer to save.
        if !self.has_tab() {
            return;
        }

        // The editor's own commands, by id, and a typed character when the table named nothing.
        if let Resolution::Command(command) = resolution {
            self.run_editor_command(command, event, cx);
            return;
        }
        // A keystroke with no binding is a character the keyboard produced - unless a modifier
        // says it was a shortcut this table does not have, which types nothing rather than the
        // letter under the finger.
        let modifiers = event.keystroke.modifiers;
        if !modifiers.control && !modifiers.platform && !modifiers.alt {
            self.type_keystroke(event, cx);
        }
    }
}

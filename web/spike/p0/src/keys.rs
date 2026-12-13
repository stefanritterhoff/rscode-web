//! The key handling: every keystroke the workbench acts on, in three sets - the palette's and the
//! find widget's, while they are open, and the editor's.

use gpui::{Context, KeyDownEvent, Window};

use crate::find::Field;
use crate::palette::Palette;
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

    pub(crate) fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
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
            // VS Code's scrolling keys (editor/browser/coreCommands.ts): PageUp and PageDown move
            // the caret a page and the view reveals it, Ctrl or Cmd with Up or Down scrolls a line
            // without moving the caret (`scrollLineUp`/`scrollLineDown`, `revealCursor: false`), and
            // Ctrl or Cmd with Home or End puts the caret on the first or last line (`cursorTop`,
            // `cursorBottom`). Shift extends, the way Shift does for the arrows.
            "pageup" => self.move_page(true, extend, window, cx),
            "pagedown" => self.move_page(false, extend, window, cx),
            "up" if modifiers.platform || modifiers.control => self.scroll_line(false, window, cx),
            "down" if modifiers.platform || modifiers.control => self.scroll_line(true, window, cx),
            "home" if modifiers.platform || modifiers.control => self.buffer_end(true, extend, cx),
            "end" if modifiers.platform || modifiers.control => self.buffer_end(false, extend, cx),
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
            "s" if modifiers.platform || modifiers.control => {
                self.persist();
                self.saved = true;
                cx.notify();
            }
            // Ctrl or Cmd W closes the active tab. The browser claims this shortcut when the
            // page is a tab of its own, so there it closes the browser's tab instead: the X
            // on the tab is the affordance that always works.
            "w" if modifiers.platform || modifiers.control => {
                let index = self.active;
                self.close(index, cx);
            }
            // Ctrl or Cmd with Shift and D: "Compare Active File with Saved", the diff view.
            "d" if (modifiers.platform || modifiers.control) && modifiers.shift => self.open_diff(cx),
            "p" if (modifiers.platform || modifiers.control) && modifiers.shift => {
                self.palette = Some(Palette {
                    query: String::new(),
                    index: 0,
                });
                cx.notify();
            }
            // Ctrl or Cmd F opens the find widget, Ctrl or Cmd H the same widget with its replace
            // row. Shift is held off F because Ctrl+Shift+F is Find in Files upstream, which this
            // spike has no surface for.
            "f" if (modifiers.platform || modifiers.control) && !modifiers.shift => {
                self.open_find(false, cx);
            }
            "h" if modifiers.platform || modifiers.control => self.open_find(true, cx),
            // Redo is VS Code's `redo`: Ctrl or Cmd with Shift and Z, and Ctrl or Cmd with Y,
            // both the same entry point the editor menu's Redo row runs.
            "z" if (modifiers.platform || modifiers.control) && modifiers.shift => self.redo(cx),
            "y" if modifiers.platform || modifiers.control => self.redo(cx),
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

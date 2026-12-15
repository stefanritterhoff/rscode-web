//! The key handling: one keystroke in, one owner out.
//!
//! The workbench owns the keyboard, and what a keystroke means is the registry's answer
//! (`keybindings.rs`), not a `match` arm's: `keys` holds only the order in which the surfaces are
//! offered it. The quick input comes first and takes every keystroke while it is open - VS Code's
//! quick pick has the focus, so nothing behind it runs, which is why a palette's Ctrl+F is not the
//! find widget's. Then a workbench command - save, the palette, find, the preferences editors -
//! runs from whichever surface has the keyboard, which is what makes a rebound key rebound
//! everywhere. Everything else is offered in turn: the menu, the settings editor, the keybindings
//! editor, the diff view, the find widget, and finally the editor, whose editing commands and
//! typed characters are the registry's too.

use gpui::{Context, KeyDownEvent, Window};

use crate::find::Field;
use crate::keybindings::Resolution;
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

    /// The keys the Search view's query box owns, the same shape as the find widget's: while it has the
    /// keyboard it takes every keystroke it is given, so a query can never type into the file, and one
    /// it does not use goes nowhere rather than into the buffer.
    ///
    /// Typing re-runs the search as it goes (`search.searchOnType`, on by default), Backspace shortens
    /// the query, Space is a character the browser reports by name, and Escape leaves the box: the
    /// workbench's focus handle never moved, so the next keystroke is the editor's.
    pub(crate) fn on_search_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        let command = modifiers.platform || modifiers.control;
        match keystroke.key.as_str() {
            "escape" => self.blur_search(cx),
            "backspace" => self.search_backspace(cx),
            "space" => self.search_type(" ", cx),
            _ => {
                // A modified key no arm above claimed is a shortcut this input does not have, not a
                // character to type.
                if command || modifiers.alt {
                    return;
                }
                if let Some(text) = &keystroke.key_char {
                    let text = text.clone();
                    self.search_type(&text, cx);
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

        // An open quick input owns the keyboard before the registry sees the keystroke: VS Code's
        // quick pick has the focus, so a palette's Ctrl+F is not the find widget's and its Ctrl+S
        // is not a save. Every key it is given is the input's, and one it does not use is a
        // shortcut it does not have.
        if self.palette.is_some() {
            self.on_palette_key(event, cx);
            return;
        }

        // The tab strip's list of open editors is a pointer surface, so it does not own the
        // keyboard the way the palette and a menu do: Escape closes it, and any other key means the
        // user has gone back to the editor, which closes it too.
        if self.show_more {
            self.show_more = false;
            if event.keystroke.key == "escape" {
                cx.notify();
                return;
            }
        }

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
            self.on_menu_key(event, window, cx);
            return;
        }

        // The menu bar's own keys, after the popup's: Alt plus a title's mnemonic opens that menu from
        // anywhere, F10 puts the keyboard on the bar when it is not there, and while the bar has the
        // focus it takes every keystroke - so nothing typed while a menu title is focused reaches the
        // buffer. This is `base/browser/ui/menu/menubar.ts`'s own key handling, which is a widget's and
        // not a set of commands upstream either.
        if self.on_menubar_key(event, window, cx) {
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

        // The diff view is read-only and owns Escape; every other key stops here rather than
        // editing the buffer its own picture was taken from.
        if self.diff.is_some() {
            self.on_diff_key(event, cx);
            return;
        }

        // The Search view's query box, while it has the keyboard: the drawer is the sidebar's, and the
        // editor keeps drawing beside it, so the query is where a keystroke goes. It comes before the
        // find widget because an input that was clicked or focused by `workbench.action.findInFiles`
        // has the focus, and Escape hands it back to the editor.
        if self.search.focused {
            self.on_search_key(event, cx);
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
            self.run_editor_command(command, event, window, cx);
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

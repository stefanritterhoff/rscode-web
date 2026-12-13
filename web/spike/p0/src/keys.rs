//! The key handling: every keystroke the workbench acts on, in two sets - the palette's,
//! while it is open, and the editor's.

use gpui::{Context, KeyDownEvent, Window};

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

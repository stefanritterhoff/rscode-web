//! terminalEditorService.ts, terminalEditorInput.ts and terminalEditor.ts in a page: the one terminal as an
//! editor-area tab, in the editor grid beside the code (`web/terminal.md`, `web/plan.md` N21).
//!
//! A page has no pty and one shell behind the `terminal_bridge` singleton, so there is nothing here to create, revive or
//! serialise - the desktop's `terminal_editor.rs` owns that list of `vscode-terminal` editors and their panes. The tab
//! is one resource in the editor area whose body is the grid the panel's `Terminal` view also draws
//! (`super::terminal_view`), so the tab is an ordinary editor: it keeps its place across a repaint, tiles with the code,
//! and moves between groups like a file's tab.
//!
//! A move is where the grid is drawn and nothing else, which is what keeps the shell's cwd, its history and the
//! scrollback across it (`TerminalView::drawn_at`). Closing the tab is not a move: a page has no second shell to start,
//! so the tab hands the terminal back to the panel instead of killing it, and `sync_terminal_editor` does that wherever
//! the tab closes from - `Ctrl+W`, Close Others, Close All.

use std::path::Path;

use gpui::{Context, Div, Rgba, Window, div, prelude::*};

use super::Workbench;
use super::editor_groups::MAIN_PART;
use super::editor_ids::TERMINAL_EDITOR_SCHEME;
use super::layout::Part;
use super::terminal_view::TerminalLocation;
use super::view_ids::TERMINAL_VIEW_ID;
use crate::commands::Outcome;
use crate::editor::{OpenEditor, TextDocument};

/// terminalUri.ts `getTerminalUri`: `/{workspaceId}/{instanceId}`. A page runs one terminal and has no workspace id to
/// put in the path, so the resource is the same one on every page - which is the tab's identity, whichever group of the
/// editor area holds it.
pub(super) const TERMINAL_EDITOR_PATH: &str = "/terminal/1";

impl Workbench {
    /// terminalActions.ts `MoveToEditorAction` and `MoveToTerminalPanelAction`, the two moves a page can make: a page has
    /// no group to side with and no second window, so `createTerminalEditor`, `createTerminalEditorSide` and
    /// `moveIntoNewWindow` stay out with the terminals they would create.
    pub(super) fn register_terminal_editor_actions(&mut self) {
        self.commands.register("workbench.action.terminal.moveToEditor", |workbench, _, _, cx| workbench.move_terminal_to_editor(cx));
        self.commands.register("workbench.action.terminal.moveToTerminalPanel", |workbench, _, _, cx| workbench.move_terminal_to_panel(cx));
    }

    /// The terminal editor's tab wherever the editor area holds it: its group and its index in that group's tabs. The
    /// resource is one, so a group of the grid is found rather than a list searched (`terminalEditorService.ts`
    /// `_editorInputs`, which a page does not need).
    pub(super) fn terminal_editor_tab(&self) -> Option<(u32, usize)> {
        let path = Path::new(TERMINAL_EDITOR_PATH);
        self.editors.group_ids_mru().into_iter().find_map(|group| {
            let (editors, _) = self.editors.group_tabs(group);
            let index = editors.iter().position(|editor| editor.document().is(TERMINAL_EDITOR_SCHEME, path))?;
            Some((group, index))
        })
    }

    /// `workbench.action.terminal.moveToEditor` (terminalActions.ts `MoveToEditorAction`, `terminalService.ts`
    /// `moveToEditor`): the terminal leaves the panel for an editor tab. It is the same grid, so nothing about the shell
    /// changes; the panel hides when the terminal was the last view in it, and the grid takes the focus.
    pub(super) fn move_terminal_to_editor(&mut self, cx: &mut Context<Self>) -> Outcome {
        let Some(terminal) = self.terminal.as_mut() else { return Outcome::done() };
        // `moveToEditor`: `if (source.target === TerminalLocation.Editor) { return }`.
        if terminal.drawn_at() == TerminalLocation::Editor {
            return Outcome::done();
        }
        terminal.draw_at(TerminalLocation::Editor);
        self.open_terminal_editor(cx);
        // `sourceGroup.removeInstance(source)` takes the last group out of the panel, and paneCompositePart.ts hides a
        // part left without a view: the panel goes only when the terminal was the last one in it.
        if self.part_tabs(Part::Panel).is_empty() {
            self.hide_panel(cx);
        }
        self.focus_terminal(cx);
        Outcome::done()
    }

    /// `workbench.action.terminal.moveToTerminalPanel` (terminalActions.ts `MoveToTerminalPanelAction`, `terminalService.ts`
    /// `moveToTerminalView`): the editor closes - without the instance, which a pty-less page cannot restart - and the
    /// terminal joins the panel, which shows.
    pub(super) fn move_terminal_to_panel(&mut self, cx: &mut Context<Self>) -> Outcome {
        let Some(terminal) = self.terminal.as_mut() else { return Outcome::done() };
        if terminal.drawn_at() == TerminalLocation::Panel {
            return Outcome::done();
        }
        terminal.draw_at(TerminalLocation::Panel);
        self.close_terminal_editor(cx);
        self.show_view_container(TERMINAL_VIEW_ID, cx);
        self.focus_terminal(cx);
        Outcome::done()
    }

    /// After a change of the editors (terminalEditorService.ts `onDidCloseEditor`): with the tab gone the terminal is
    /// back in the panel. Upstream disposes the instance there; a page's one shell cannot be started again, so the panel
    /// takes the terminal back and the prompt, the cwd and the scrollback stay where they were.
    pub(super) fn sync_terminal_editor(&mut self, cx: &mut Context<Self>) {
        if self.terminal_in_panel() {
            return;
        }
        if self.terminal_editor_tab().is_some() {
            return;
        }
        if let Some(terminal) = self.terminal.as_mut() {
            terminal.draw_at(TerminalLocation::Panel);
        }
        self.show_view_container(TERMINAL_VIEW_ID, cx);
    }

    /// terminalEditorService.ts `openEditor`: the tab in the active group of the editor area, or the group that holds it.
    fn open_terminal_editor(&mut self, cx: &mut Context<Self>) {
        // `ACTIVE_GROUP`: the active group, and the group below when it is locked.
        self.leave_side_group();
        self.leave_locked_group(TERMINAL_EDITOR_SCHEME, Path::new(TERMINAL_EDITOR_PATH));
        // A terminal is not a `RequiresModal` editor, so the modal part is not where it goes; `openEditor` with no group
        // named takes the active one of the main area.
        if self.part_of_group(self.editors.id) != Some(MAIN_PART)
            && let Some(group) = self.editors.group_ids_mru().into_iter().find(|group| self.part_of_group(*group) == Some(MAIN_PART))
        {
            self.activate_group(group);
        }
        match self.terminal_editor_tab() {
            Some((group, index)) => {
                self.activate_group(group);
                self.editors.activate(index);
            }
            None => {
                let path = Path::new(TERMINAL_EDITOR_PATH);
                let document = TextDocument::from_text(TERMINAL_EDITOR_SCHEME, path, "", "utf8".into(), None, &self.languages, &self.settings.lock().unwrap());
                self.editors.open(document, false);
            }
        }
        self.editors_changed(cx);
    }

    /// terminalEditorService.ts `detachInstance` and `TerminalEditorInput.dispose`: every tab of the terminal closes, in
    /// whichever group of the editor area holds it.
    fn close_terminal_editor(&mut self, cx: &mut Context<Self>) {
        let path = Path::new(TERMINAL_EDITOR_PATH);
        for group in self.editors.group_ids_mru() {
            self.with_group(group, |workbench| {
                while let Some(index) = workbench.editors.editors.iter().position(|editor| editor.document().is(TERMINAL_EDITOR_SCHEME, path)) {
                    workbench.editors.close(index);
                }
            });
        }
        self.editors_changed(cx);
    }

    /// `TerminalEditorInput.getName`: the instance's title, which for a page's one terminal with the default profile is
    /// terminal.contribution.ts's own `Terminal`.
    pub(super) fn terminal_editor_name(&self, _path: &Path) -> String {
        "Terminal".to_owned()
    }

    /// `TerminalEditorInput.getIcon`: the terminal's own codicon (`terminalIcons.ts`), under the tab's label.
    pub(super) fn terminal_editor_icon(&self, _editor: &OpenEditor, line_height: f32, foreground: Rgba) -> Option<Div> {
        self.predefined_file_icon("terminal", line_height, foreground)
    }

    /// terminalEditor.ts: the grid fills the editor, on `terminal.background` over the editor's. The grid is the panel's
    /// one (`super::terminal_view`) and takes the focus from the editor area when the terminal's tab is the one being
    /// edited - `TerminalEditor.focus`, whose focus is its terminal's.
    pub(super) fn terminal_editor_body(&self, _editor: &OpenEditor, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let background = self.theme.color("terminal.background").unwrap_or_else(|| self.color("editor.background"));
        // A split copies the tab into the new group (`copies_into_split`), and a page has one grid: the group that holds
        // the terminal draws it - the copy you last activated, which is the one `terminal_editor_tab` finds first - and
        // another copy is an empty floor rather than a second viewport resizing the engine against the first.
        //
        // The question is which group is drawing, and `self.editors.id` answers it because a group's body is drawn
        // inside `with_group` (`editor_groups.rs`). `drawing_inactive` is *not* that question: it is set for every
        // editor while the workbench has no focus at all, so a grid that asked it turned into a bare background the
        // moment the focus left for the side bar or the menu bar.
        if self.terminal_editor_tab().is_some_and(|(group, _)| group != self.editors.id) {
            return div().flex_1().min_h_0().flex().bg(background);
        }
        // `TerminalEditor.focus`: the editor's focus is its terminal's.
        let path = Path::new(TERMINAL_EDITOR_PATH);
        if self.editor_focus.is_focused(window) && self.editors.active().is_some_and(|active| active.document().is(TERMINAL_EDITOR_SCHEME, path)) {
            cx.defer_in(window, |workbench, window, cx| {
                if let Some(terminal) = workbench.terminal.as_ref() {
                    window.focus(&terminal.focus_handle(), cx);
                }
            });
        }
        div().flex_1().min_h_0().flex().bg(background).child(self.terminal_grid(cx))
    }
}

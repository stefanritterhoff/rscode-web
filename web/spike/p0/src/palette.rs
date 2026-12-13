//! The command palette: the commands it offers, the filter, the arrow keys' index and the
//! overlay it draws.

use gpui::prelude::*;
use gpui::{AnyElement, Context, div, px, rgb};

use crate::keybindings::Command;
use crate::theme::*;
use crate::workbench::Workbench;

#[derive(Clone, Copy)]
pub(crate) enum Action {
    Save,
    Reset,
    Open(usize),
    /// "Compare Active File with Saved": the diff view (`diff_view.rs`).
    Compare,
    /// A row that is a command of the registry: the two preferences editors. It runs through
    /// `Workbench::perform`, the same path a keystroke takes, so a palette row and a key are one
    /// implementation of a command.
    Command(Command),
}

pub(crate) struct Palette {
    pub(crate) query: String,
    pub(crate) index: usize,
}

impl Workbench {
    pub(crate) fn commands(&self) -> Vec<(String, Action)> {
        let mut commands = vec![
            ("File: Save".to_string(), Action::Save),
            ("File: Reset Workspace".to_string(), Action::Reset),
        ];
        // fileActions.contribution.ts lists "Compare Active File with Saved" in the File
        // category; with no tab open there is no file to compare.
        if self.has_tab() {
            commands.push(("File: Compare Active File with Saved".to_string(), Action::Compare));
        }
        // preferencesActions.ts: the two editors of the preferences, in VS Code's own titles.
        commands.push((
            "Preferences: Open Settings (UI)".to_string(),
            Action::Command(Command::OpenSettings),
        ));
        commands.push((
            "Preferences: Open Keyboard Shortcuts".to_string(),
            Action::Command(Command::OpenKeybindings),
        ));
        for (index, file) in self.files.iter().enumerate() {
            commands.push((format!("Go to File: {}", file.name), Action::Open(index)));
        }
        commands
    }

    pub(crate) fn matches(&self) -> Vec<(String, Action)> {
        let query = self
            .palette
            .as_ref()
            .map(|palette| palette.query.to_lowercase())
            .unwrap_or_default();
        self.commands()
            .into_iter()
            .filter(|(label, _)| label.to_lowercase().contains(&query))
            .collect()
    }

    pub(crate) fn run(&mut self, action: Action, cx: &mut Context<Self>) {
        match action {
            Action::Save => self.perform(Command::Save, cx),
            Action::Reset => {
                self.files = Self::defaults();
                self.active = 0;
                self.scroll_top = 0;
                self.saved = true;
                self.persist();
            }
            Action::Open(index) => {
                self.open(index, cx);
            }
            Action::Compare => self.perform(Command::CompareSaved, cx),
            Action::Command(command) => self.perform(command, cx),
        }
        self.palette = None;
        cx.notify();
    }

    pub(crate) fn palette_overlay(&self) -> Option<AnyElement> {
        let palette = self.palette.as_ref()?;
        let entries = self.matches();
        let selected = palette.index.min(entries.len().saturating_sub(1));
        let query = palette.query.clone();

        let mut rows: Vec<AnyElement> = Vec::new();
        for (position, (label, _)) in entries.iter().enumerate() {
            let active = position == selected;
            rows.push(
                div()
                    .h(px(24.))
                    .px_3()
                    .flex()
                    .items_center()
                    .text_xs()
                    .when(active, |element| element.bg(rgb(BG_SELECTED)))
                    .text_color(rgb(if active { FG } else { FG_DIM }))
                    .child(label.clone())
                    .into_any_element(),
            );
        }

        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .bg(rgb(0x000000))
                        .opacity(0.35),
                )
                .child(
                    div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .child(div().h(px(48.)))
                        .child(
                            div()
                                .w(px(560.))
                                .bg(rgb(BG_PALETTE))
                                .border_1()
                                .border_color(rgb(BORDER))
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .h(px(28.))
                                        .px_3()
                                        .flex()
                                        .items_center()
                                        .text_xs()
                                        .text_color(rgb(FG))
                                        .child(format!("> {query}")),
                                )
                                .children(rows),
                        ),
                )
                .into_any_element(),
        )
    }
}

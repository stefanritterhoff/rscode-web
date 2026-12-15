//! The names an editor is known by and the group index a command opens into: `Schemas` and
//! `ACTIVE_GROUP`/`SIDE_GROUP` of editorService.ts, plus the serializer ids those editors save
//! under.
//!
//! They live here rather than beside the views that own them because they outlive those views in a
//! browser build: a webview or a terminal is a feature the page does not have, but a saved editor
//! state still names `webview-panel`, and the code that compares an editor's scheme against one runs
//! whether the view behind the scheme exists or not. The values are the whole of what survives, so
//! they are data, and a cut view keeps nothing.

/// `Schemas.vscodeTerminal`, the scheme of a terminal editor.
pub(crate) const TERMINAL_EDITOR_SCHEME: &str = "vscode-terminal";
/// webviewEditorInput.ts `WebviewInput.typeId`, the id of a webview editor in the editor state.
pub(crate) const WEBVIEW_INPUT: &str = "workbench.editors.webviewInput";
/// `Schemas.webviewPanel`, the scheme of a webview panel.
pub(crate) const WEBVIEW_PANEL_SCHEME: &str = "webview-panel";
/// terminalEditorInput.ts `TerminalEditorInput.ID`.
pub(crate) const TERMINAL_EDITOR_INPUT: &str = "workbench.editors.terminal";
/// editorService.ts `SIDE_GROUP`, as a `viewColumn` of the show options.
pub(super) const SIDE_GROUP: i64 = -2;

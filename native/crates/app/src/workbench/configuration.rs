//! The workbench side of configurationService.ts's file watchers: settings files edited outside the port reach
//! the extension host (mainThreadConfiguration.ts), the color theme (ThemeService) and the text models
//! (modelService.ts `_updateModelOptions`).

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

use config::indentation::{CreationOptions, creation_options};
use config::model::Change;
use files::watcher::Watcher;
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{Context, Window};
use serde_json::Value;

use crate::editor::{Indentation, guess_indentation};
use crate::workbench::Workbench;

/// The watches of the settings files' folders, by folder.
#[derive(Default)]
pub(super) struct SettingsWatcher {
    watcher: Option<Watcher>,
    watched: HashMap<PathBuf, u64>,
    next_watch: u64,
}

/// The user's own `settings.json` in a page: it has no profile folder - `/rscode` has nothing behind it - so the file
/// is the one at the root of the folder the page opened (`files::browser::root()`, the shape
/// `keybindings::user_keybindings_file` gives `keybindings.json`), and a page with no folder keeps the path it was
/// handed. Upstream names the file's folder after `environmentService.userRoamingDataHome`
/// (workbench/services/configuration/common/configuration.ts, `UserSettings`), which a page has no home for.
#[cfg(target_family = "wasm")]
pub(crate) fn user_settings_file(path: PathBuf) -> PathBuf {
    match files::browser::root() {
        Some(root) => root.join("settings.json"),
        None => path,
    }
}

/// A settings layer's read through this port's own `std::fs` (`files::fs`): the standard library on a host and the
/// folder the page published in a browser. It is the read the explorer walks a folder with and the text file service
/// opens a document with, so a page has one read path and not a second one (`crates/files/src/fs.rs`).
#[cfg(target_family = "wasm")]
pub(crate) fn read_settings_file(path: &std::path::Path) -> Option<String> {
    files::fs::read(path).ok().and_then(|bytes| String::from_utf8(bytes).ok())
}

/// A settings layer's save through this port's own `std::fs` (`files::fs`), the writer half of `read_settings_file`:
/// `write_file`'s folder and then the bytes, which a page answers from the folder it published. `write_user_data_file`
/// writes a temporary file and renames it over the target (`enforceAtomicWriteFile`), which a page has nothing to do
/// with: its write is one operation through the file service, and a rename there would be a write-then-remove of the
/// same bytes.
#[cfg(target_family = "wasm")]
pub(crate) fn save_settings_file(path: &std::path::Path, content: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        files::fs::create_dir_all(parent)?;
    }
    files::fs::write(path, content)
}

/// A page's settings layers, read before the first frame. `std::fs` answers `Unsupported` on
/// `wasm32-unknown-unknown`, so the `Settings::load` of `main.rs` reads no file at all and the folder's
/// `.vscode/settings.json` was never asked for: the minimap, sticky scroll and `editor.fontSize` were the registry's
/// defaults whatever the folder said. Both files - the folder's, each of `config::service::FOLDER_CONFIG_DIRS`, and the
/// user's own at the folder's root (`user_settings_file`) - are read through `files::fs`, and
/// `config::service::Settings::load_page` applies them in place, so the first frame draws the folder's editor.
///
/// A host needs none of it: its `Settings` was loaded from the same files with the same `std::fs` in `main.rs`, and
/// its folders of another scheme keep the layers their providers read (`read_provider_folder_settings`).
#[cfg(target_family = "wasm")]
pub(super) fn load_page_settings(settings: &std::sync::Arc<std::sync::Mutex<config::service::Settings>>, workspace: &config::workspace::Workspace) {
    let mut settings = settings.lock().unwrap();
    let user_files = config::service::UserFiles { settings: user_settings_file(settings.user_files().settings.clone()), ..settings.user_files().clone() };
    settings.set_writer(save_settings_file);
    drop(settings.load_page(workspace.clone(), user_files, read_settings_file));
}

impl Workbench {
    /// `FileUserDataProvider.watch` and the workspace watcher of configuration.ts: the folders of the settings, tasks,
    /// launch and mcp files are watched and a change reloads the files that changed. Started from main.rs only: the
    /// watcher's thread wakes the window from outside the test scheduler.
    pub fn watch_settings_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (sender, mut receiver) = mpsc::unbounded();
        let watcher = match Watcher::new(move |changes| drop(sender.unbounded_send(changes))) {
            Ok(watcher) => watcher,
            Err(error) => return eprintln!("[Configuration] {error}"),
        };
        watcher.on_error(self.watch_errors.clone());
        self.settings_watcher.watcher = Some(watcher);
        self.sync_settings_watches();
        cx.spawn_in(window, async move |workbench, cx| {
            while receiver.next().await.is_some() {
                let reloaded = workbench.update_in(cx, |workbench, window, cx| {
                    workbench.sync_settings_watches();
                    workbench.reload_settings_files(Some(window), cx);
                });
                if reloaded.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Watches the folder of each settings file, or the folder above it while it is missing (a folder's `.vscode`), so
    /// its creation is seen; runs again when a profile switch or a folder change moves the files.
    pub(super) fn sync_settings_watches(&mut self) {
        let files = self.settings.lock().unwrap().watched_files();
        let mut folders = BTreeSet::new();
        for file in &files {
            let folder = file.parent().expect("a settings file has a folder");
            folders.insert(if folder.exists() { folder } else { folder.parent().unwrap_or(folder) }.to_path_buf());
        }
        let state = &mut self.settings_watcher;
        let Some(watcher) = state.watcher.as_mut() else { return };
        state.watched.retain(|folder, id| {
            let keep = folders.remove(folder);
            if !keep {
                watcher.unwatch(*id);
            }
            keep
        });
        for folder in folders {
            state.next_watch += 1;
            match watcher.watch(state.next_watch, &folder, false, &[]) {
                Ok(()) => drop(state.watched.insert(folder, state.next_watch)),
                Err(error) => eprintln!("[Configuration] {}: {error}", folder.display()),
            }
        }
    }

    /// nativePolicyService.ts `_onDidPolicyChange`: a managed preferences change reads the policies again and applies
    /// the ones that changed. A page has no managed-preferences file to watch, so it never hears of one.
    #[cfg(not(target_family = "wasm"))]
    pub fn watch_policies(&self, cx: &mut Context<Self>) {
        let (sender, mut receiver) = futures::channel::mpsc::unbounded();
        crate::policy::watch_policy_changes(crate::policy::WATCHED_PATH, move || {
            let _ = sender.unbounded_send(());
        });
        cx.spawn(async move |workbench, cx| {
            while futures::StreamExt::next(&mut receiver).await.is_some() {
                if workbench.update(cx, |workbench, cx| workbench.reload_policies(cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// The managed preferences a native service hands the workbench, which only a desktop has.
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn reload_policies(&mut self, cx: &mut Context<Self>) {
        let before = self.model_creation_options();
        let mut settings = self.settings.lock().unwrap();
        let values = crate::policy::read_native_policies(&settings.registry, crate::policy::BUNDLE_IDENTIFIER);
        let change = settings.set_policy_values(values);
        drop(settings);
        if !change.is_empty() {
            self.configuration_changed(&change, before, cx);
        }
    }

    /// `FolderConfiguration` of each folder of another scheme: its settings, tasks, launch and mcp files read
    /// through its provider on the host thread, applied as one change. A file the provider cannot read is absent.
    pub fn read_provider_folder_settings(&mut self, cx: &mut Context<Self>) {
        if !self.host.started {
            return;
        }
        let folders: Vec<(PathBuf, crate::uri::Uri)> = self.workspace().into_iter().flat_map(|workspace| &workspace.folders).filter(|folder| folder.local_path().is_none()).map(|folder| (folder.fs_path().to_path_buf(), folder.uri().clone())).collect();
        for (folder, uri) in folders {
            let reads: Vec<_> = config::service::Settings::folder_config_files()
                .into_iter()
                .map(|name| {
                    let resource = files::Resource { scheme: uri.scheme.clone(), authority: uri.authority.clone(), path: format!("{}/{name}", uri.path.trim_end_matches('/')), query: String::new() };
                    (name, self.host.read_file(resource))
                })
                .collect();
            cx.spawn(async move |workbench, cx| {
                let mut files = HashMap::new();
                for (name, read) in reads {
                    if let Ok(Ok(bytes)) = read.await {
                        files.insert(name, String::from_utf8_lossy(&bytes).into_owned());
                    }
                }
                let _ = workbench.update(cx, |workbench, cx| {
                    let before = workbench.model_creation_options();
                    let change = workbench.settings.lock().unwrap().set_provider_folder(&folder, files);
                    if !change.keys.is_empty() {
                        workbench.configuration_changed(&change, before, cx);
                    }
                });
            })
            .detach();
        }
    }

    /// The host of `start` ran its eager activations: the folders of another scheme can be read through their providers once
    /// their `onFileSystem` extensions activated (fileService.ts `activateProvider`). They activate from here, since
    /// a file job on the host thread holds the workbench's answers an activation can wait on.
    pub(crate) fn extension_host_activated(&mut self, start: u32, cx: &mut Context<Self>) {
        let schemes: BTreeSet<String> = self.workspace().into_iter().flat_map(|workspace| &workspace.folders).filter(|folder| folder.local_path().is_none()).map(|folder| folder.uri().scheme.clone()).collect();
        let activations: Vec<_> = schemes.iter().map(|scheme| self.host.activate_by_event(&format!("onFileSystem:{scheme}"))).collect();
        cx.spawn(async move |workbench, cx| {
            futures::future::join_all(activations).await;
            let _ = workbench.update(cx, |workbench, cx| {
                // The activations of a host replaced or stopped by now leave `started` to the next host.
                if !workbench.is_current_host(start) {
                    return;
                }
                workbench.host.started = true;
                workbench.read_provider_folder_settings(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// A provider of `scheme` came or went, or changed `path` (`None` for anything): the Explorer reads the
    /// folders of that scheme again, and a change in a folder's configuration directory reads its settings again.
    pub(crate) fn provider_files_changed(&mut self, scheme: &str, path: Option<&str>, cx: &mut Context<Self>) {
        let Some(tree) = &self.folder else { return };
        if !tree.workspace.folders.iter().any(|folder| folder.local_path().is_none() && folder.uri().scheme == scheme) {
            return;
        }
        tree.forget_provider_children();
        let in_config = |path: &str| config::service::FOLDER_CONFIG_DIRS.iter().any(|dir| path.contains(&format!("/{dir}/")));
        if path.is_none_or(in_config) {
            self.read_provider_folder_settings(cx);
        }
        cx.notify();
    }

    /// Reloads the settings files that changed on disk and applies the change.
    pub fn reload_changed_settings_files(&mut self, cx: &mut Context<Self>) {
        self.reload_settings_files(None, cx);
    }

    /// `reload_changed_settings_files`; a workspace file whose folders changed changes the window's folders, the
    /// extension host restarting with `window`.
    fn reload_settings_files(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let before = self.model_creation_options();
        let change = self.settings.lock().unwrap().reload_changed_files();
        let folders_changed = self.settings.lock().unwrap().workspace.as_ref().map(|workspace| &workspace.folders) != self.workspace().map(|workspace| &workspace.folders);
        if folders_changed {
            return self.workspace_folders_changed(&change.unwrap_or_default(), before, window, cx);
        }
        if let Some(change) = change {
            self.configuration_changed(&change, before, cx);
        }
    }

    /// `restoreFileIconTheme`.
    pub(super) fn restore_file_icon_theme(&mut self) {
        // A page has no extension host, so no extension contributes a file icon theme: the built-in icons are drawn.
        #[cfg(target_family = "wasm")]
        let loaded: anyhow::Result<Option<crate::file_icons::FileIconTheme>> = Ok(None);
        #[cfg(not(target_family = "wasm"))]
        let loaded = crate::settings_file_icons(&self.extensions, &self.settings.lock().unwrap());
        match loaded {
            Ok(file_icons) => self.file_icons = file_icons,
            Err(error) => eprintln!("loading the file icon theme: {error:#}"),
        }
    }

    /// `restoreProductIconTheme`.
    pub(super) fn restore_product_icon_theme(&mut self) {
        self.product_icons = crate::product_icons::settings_product_icons(&self.extensions, &self.settings.lock().unwrap());
    }

    /// mainThreadConfiguration.ts: an extension's write (`main_thread_configuration::write_request`) goes through the
    /// configuration service, which fires the workbench's listeners and tells the extension host.
    pub(crate) fn update_configuration(&mut self, request: &Value, cx: &mut Context<Self>) -> Result<(), String> {
        let before = self.model_creation_options();
        let change = exthost::main_thread_configuration::write(&mut self.settings.lock().unwrap(), request)?;
        if !change.keys.is_empty() {
            self.configuration_changed(&change, before, cx);
        }
        Ok(())
    }

    /// `configurationService.updateValue` (configurationService.ts) as the workbench's own callers make it: the write into the settings model, then the event that write fires, with the `before` snapshot upstream takes around it (`triggerConfigurationChange` passes the configuration data from before the write). The two are one call so that a caller cannot write a value and forget that it changed.
    pub(super) fn update_configuration_value<F>(&mut self, write: F, cx: &mut Context<Self>) -> Result<Change, String>
    where
        F: FnOnce(&mut config::service::Settings) -> Result<Change, String>,
    {
        let before = self.model_creation_options();
        let written = {
            let mut settings = self.settings.lock().unwrap();
            write(&mut settings)
        };
        let change = written?;
        if !change.is_empty() {
            self.configuration_written(&change, before, cx);
        }
        Ok(change)
    }

    /// The event `triggerConfigurationChange` fires inside `updateValue`: mainThreadConfiguration.ts's `onDidChangeConfiguration` listener is one subscriber of it and its `$acceptConfigurationChanged` is what the extension host hears. A host also has the settings watcher, which sees the write land in `settings.json` and fires the same event from `reload_settings_files`; a page has neither the host nor a watcher, so the change is applied here - the same `Change` and the same `before` as that echo, in one place, so the two paths cannot drift.
    pub(super) fn configuration_written(&mut self, change: &Change, before: Vec<CreationOptions>, cx: &mut Context<Self>) {
        if cfg!(target_family = "wasm") {
            // No host to echo the change and no watcher to see it: the write's own event is the only one there is.
            self.configuration_changed(change, before, cx);
        } else {
            self.host.send_configuration_change(&self.settings.lock().unwrap(), change);
        }
    }

    /// `onDidChangeConfiguration` listeners of the workbench for a change already in the settings model.
    pub(super) fn configuration_changed(&mut self, change: &Change, before: Vec<CreationOptions>, cx: &mut Context<Self>) {
        self.host.send_configuration_change(&self.settings.lock().unwrap(), change);
        let theme_keys = ["workbench.colorTheme", "workbench.preferredDarkColorTheme", "workbench.preferredLightColorTheme", "workbench.preferredHighContrastColorTheme", "workbench.preferredHighContrastLightColorTheme", "window.autoDetectColorScheme", "window.autoDetectHighContrast"];
        if theme_keys.iter().any(|key| affects(change, key)) {
            self.restore_color_theme(cx);
        }
        if affects(change, super::named_layouts::ENABLED_SETTING) {
            self.named_layouts_enablement_changed();
        }
        if affects(change, "workbench.iconTheme") {
            self.restore_file_icon_theme();
        }
        if affects(change, "workbench.productIconTheme") {
            self.restore_product_icon_theme();
        }
        if ["workbench.colorCustomizations", "editor.tokenColorCustomizations", "editor.semanticTokenColorCustomizations"].iter().any(|key| affects(change, key)) {
            self.customize_theme();
            self.semantic_tokens_settings_changed(true, cx);
            // themeService.ts fires `onDidColorThemeChange` for customizations too.
            self.host.send_color_theme(self.theme.kind);
            self.host.send_syntax_highlighting_theme_changed();
        }
        #[cfg(not(target_family = "wasm"))]
        if affects(change, crate::languages::PREFER_TREE_SITTER) {
            self.refresh_tokenizations(cx);
        }
        // filesConfigurationService.ts `onDidChangeReadonly` on the `files.readonly*` settings.
        if ["files.readonlyInclude", "files.readonlyExclude", "files.readonlyFromPermissions"].iter().any(|key| affects(change, key)) {
            self.send_readonly_states();
        }
        // webviewElement.ts restyles on `onDidChangeReducedMotion`.
        if affects(change, "workbench.editor.enablePreview") {
            self.editors.set_previews_disabled(self.setting("workbench.editor.enablePreview") == false);
        }
        if affects(change, "scm.repositories.selectionMode") {
            self.scm_selection_mode_changed();
        }
        if affects(change, "scm.repositories.explorer") || affects(change, "scm.repositories.selectionMode") {
            self.scm_explorer_changed(cx);
        }
        if affects(change, "notebook.variablesView") {
            self.init_notebook_variables_view(None, cx);
        }
        if affects(change, "notebook.undoRedoPerCell") {
            self.update_cell_undo_redo_comparison_key();
        }
        if affects(change, "window.appIcon") {
            self.sync_app_icon();
        }
        if affects(change, exthost::stores::SETTING) || affects(change, exthost::stores::SERVICE_URL_SETTING) {
            self.stores_changed(cx);
        }
        if affects(change, "workbench.reduceMotion") {
            self.restyle_webviews();
        }
        if super::editor_view::cursor_blink::EDITOR_OPTION_NAMES.iter().any(|name| affects(change, &format!("editor.{name}"))) {
            *self.cursor_blink.borrow_mut() = super::editor_view::cursor_blink::CursorBlink::default();
        }
        let active_indentation = self.editors.active().map(|editor| editor.document().indentation);
        self.update_model_options(before);
        // mainThreadEditor.ts `_updatePropertiesNow` on the model's options or the code editor's configuration changing.
        if let Some(editor) = self.editors.active()
            && (active_indentation != Some(editor.document().indentation) || affects(change, "editor.cursorStyle") || affects(change, "editor.lineNumbers"))
        {
            let options = self.host_editor_options(editor);
            self.host.send_options(editor, options);
        }
        if ["editor.folding", "editor.foldingStrategy", "editor.foldingMaximumRegions", "editor.defaultFoldingRangeProvider"].iter().any(|key| affects(change, key)) {
            self.trigger_folding_model_changed(cx);
        }
        // commentsController.ts shows the threads again in the other style.
        if affects(change, "comments.thread.experimental.style") {
            self.sync_comment_widgets();
        }
        if affects(change, "editor.stickyScroll") {
            self.sticky_outline_providers_changed(cx);
        }
        if affects(change, "editor.semanticHighlighting.enabled") {
            self.semantic_tokens_settings_changed(false, cx);
        }
        if affects(change, "editor.linkedEditing") || affects(change, "editor.renameOnType") {
            self.linked_editing_reinitialize(false, cx);
        }
        if affects(change, "problems.visibility") || affects(change, "problems.decorations.enabled") {
            self.update_markers_file_decorations();
            self.refresh_language_status(cx);
        }
        if ["editor.colorDecorators", "editor.defaultColorDecorators", "editor.colorDecoratorsLimit"].iter().any(|key| affects(change, key)) {
            self.color_providers_changed(cx);
        }
        if affects(change, "editor.inlayHints") {
            self.inlay_hints_registrations_changed(cx);
        }
        if affects(change, "workbench.localHistory.enabled") {
            self.update_local_history_timeline_registration();
            let source = crate::timeline::LOCAL_HISTORY_SOURCE.to_string();
            self.load_timeline(true, Some(vec![source]), super::timeline_view::TRIGGER_AUTOMATIC, cx);
        }
        if affects(change, "editor.defaultFormatter") {
            self.refresh_language_status(cx);
        }
        if affects(change, "files.associations") {
            self.files_associations_changed(cx);
        }
        if ["http.proxy", "http.noProxy", "http.proxyAuthorization"].iter().any(|key| affects(change, key)) {
            self.apply_proxy_settings();
        }
        self.settings_editor_configuration_changed(cx);
        cx.notify();
    }

    /// windowImpl.ts `onConfigurationUpdated` for `http.proxy` and `http.noProxy`, and the user-local
    /// `http.proxyAuthorization` the electron-browser requestService adds to each request.
    pub fn apply_proxy_settings(&self) {
        let settings = self.settings.lock().unwrap();
        let inspect = |key: &str| settings.configuration.inspect(key, &Default::default());
        let user_local = |key: &str| inspect(key).user_local.value;
        let user_proxy = user_local("http.proxy").and_then(|value| value.as_str().map(str::to_owned)).unwrap_or_default();
        let no_proxy: Vec<String> = inspect("http.noProxy").value.and_then(|value| serde_json::from_value(value).ok()).unwrap_or_default();
        let env = |key: &str| std::env::var(key).ok();
        if let Some(proxy) = exthost::request::session_proxy(&user_proxy, &no_proxy, &env, exthost::request::current_session_proxy().as_ref()) {
            exthost::request::set_session_proxy(proxy);
        }
        exthost::request::set_proxy_authorization(user_local("http.proxyAuthorization").and_then(|value| value.as_str().map(str::to_owned)));
    }

    pub(super) fn model_creation_options(&self) -> Vec<CreationOptions> {
        let settings = self.settings.lock().unwrap();
        self.editors.all_editors().map(|model| creation_options(&settings.configuration, &model.document().path, &model.document().language_id)).collect()
    }

    /// modelService.ts `_updateModelOptions` for each model whose creation options changed.
    fn update_model_options(&mut self, before: Vec<CreationOptions>) {
        let after = self.model_creation_options();
        for ((model, old), new) in self.editors.all_editors_mut().zip(before).zip(after) {
            if old == new {
                continue;
            }
            let indentation = match new.detect_indentation {
                true => guess_indentation(&model.document().lines, Indentation { tab_size: new.tab_size, indent_size: None, insert_spaces: new.insert_spaces }),
                false => Indentation { tab_size: new.tab_size, indent_size: new.indent_size, insert_spaces: new.insert_spaces },
            };
            model.set_indentation(indentation);
        }
    }

    /// tokenizationTextModelPart.ts `_useTreeSitter` changed: each model whose `editor.experimental.preferTreeSitter`
    /// value turned gets the other backend.
    pub(crate) fn refresh_tokenizations(&mut self, cx: &mut Context<Self>) {
        let settings = self.settings.lock().unwrap();
        for editor in self.editors.all_editors() {
            let mut model = editor.model.borrow_mut();
            let document = &mut model.document;
            #[cfg(target_family = "wasm")]
            let tree_sitter = false;
            #[cfg(not(target_family = "wasm"))]
            let tree_sitter = !document.too_large_for_tokenization && crate::languages::tree_sitter_grammar(&document.language_id, &settings).is_some();
            if tree_sitter != document.tokens.is_tree_sitter() {
                document.tokens = self.languages.tokenization(&document.language_id, &settings, document.too_large_for_tokenization, &document.lines);
            }
        }
        drop(settings);
        cx.notify();
    }

    /// A language's grammar files arrived from the page (`crates/app/src/languages.rs` `grammars_arrived`): each open
    /// document of that language is tokenized again, so a file that was opened before its grammar landed takes the
    /// theme's colours without being reopened, and the rest of its lines are tokenized in the background
    /// (`editor_view` `schedule_background_tokenization`).
    ///
    /// This is the editor's syntax path rather than the language registry's, because it is the only place that has
    /// both halves: the registry is behind `&self.languages` and the models behind `&mut self.editors`
    /// (`web/plan.md`, N17).
    #[cfg(target_family = "wasm")]
    pub(super) fn grammar_arrived(&mut self, language: &str, cx: &mut Context<Self>) {
        crate::languages::grammars_arrived(language);
        let mut models = Vec::new();
        {
            let settings = self.settings.lock().unwrap();
            for editor in self.editors.all_editors() {
                let mut model = editor.model.borrow_mut();
                let document = &mut model.document;
                if document.language_id != language {
                    continue;
                }
                document.tokens = self.languages.tokenization(&document.language_id, &settings, document.too_large_for_tokenization, &document.lines);
                drop(model);
                models.push(editor.model.clone());
            }
        }
        for model in &models {
            super::editor_view::schedule_background_tokenization(model, cx);
        }
        cx.notify();
    }
}

/// `IConfigurationChangeEvent.affectsConfiguration(key)` for a key without overrides: the key, a parent or a child changed.
fn affects(change: &Change, key: &str) -> bool {
    let touches = |changed: &str| changed == key || key.starts_with(&format!("{changed}.")) || changed.starts_with(&format!("{key}."));
    change.keys.iter().any(|changed| touches(changed))
}

#[cfg(test)]
mod tests;

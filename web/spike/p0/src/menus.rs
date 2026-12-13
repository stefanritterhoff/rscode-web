//! The menu model: `platform/actions/common/actions.ts` (`MenuRegistry`, `MenuId`) and
//! `menuService.ts`, ported from `native/crates/app/src/menus.rs` - the same registrations, the same
//! `group@order` sorting, the same `when` and `precondition` gating, the same flattening with a
//! separator between groups.
//!
//! The registry is built once, when the workbench starts, exactly as the native one is: a
//! registration is a row of [`WORKBENCH_MENUS`] whose `when` and `precondition` are `when` clauses in
//! upstream's own syntax, and [`workbench_menus`] parses them into one [`MenuItem`] each. What a
//! surface then asks for is `menu_actions(&self.menus, MenuId, &context)`, which filters by `when`,
//! sorts, drops a submenu that came out empty, and answers with the rows to draw plus their enabled,
//! checked and disabled state. Nothing in this module knows what a pixel is, which is what lets the
//! menu bar, and the three context menus, share it.
//!
//! What is left out of `native/crates/app/src/menus.rs`, and why:
//!
//! - the rows of commands the port does not have. A menu bar item that runs nothing is a lie, so
//!   `MenubarFileMenu` has no Open Recent, Save As or Close Folder, `MenubarViewMenu` no panel and no
//!   Appearance submenu, `MenubarGoMenu` no history and no symbols, and there is no Run or Terminal
//!   menu at all - none of those is registered as a top-level menu in the port's own table either.
//! - `IMenuItem.alt` (the command shown while Alt is held) and `IMenuItem.toggled`'s `title`/`icon`
//!   overrides: no ported row uses them.
//! - `MenuId::for(actionId)`, the extension-contributed menus (`extension_menus`, `command_icons`,
//!   `submenu_icons`) and `nls::localize_in`, which needs the exthost's message bundles: the port
//!   shows English and has no extensions (see `web/decisions.md`).
//! - the `=~`, `<`, `>`, `in` operators of `when` clauses, which need a regex engine or an array value
//!   (`contextkey.rs`).

use std::cmp::Ordering;

use crate::contextkey::{Context, Expr};

/// `MenuId`: the menus the port registers rows in. The first eight are the menu bar's own ids, in
/// `native/crates/app/src/menus.rs`'s spelling; the last three are the surfaces the spike had a
/// hand-written popup for, kept because a right click on a tab, on an explorer row and in the editor
/// opens them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum MenuId {
    MenubarMainMenu,
    MenubarFileMenu,
    MenubarEditMenu,
    MenubarSelectionMenu,
    MenubarViewMenu,
    MenubarGoMenu,
    MenubarHelpMenu,
    /// `MenuId.MenubarPreferencesMenu`: the File menu's Preferences submenu, which macOS shows in the
    /// application menu instead (`when: !isMacNative`).
    MenubarPreferencesMenu,
    /// `MenuId.EditorTitleContext`, the menu a right click on a tab opens.
    TabContext,
    /// `MenuId.ExplorerContext`, the menu a right click on an explorer row opens.
    ExplorerContext,
    /// `MenuId.EditorContext`, the menu a right click in the editor body opens.
    EditorContext,
}

/// `MenuRegistry`'s two append forms: `appendMenuItem` and `appendMenuItem` with a `submenu`.
#[derive(Clone, Debug)]
pub(crate) enum Entry {
    Command { id: &'static str, precondition: Option<Expr>, toggled: Option<Expr> },
    Submenu { submenu: MenuId },
}

/// `IMenuItem` or `ISubmenuItem`; `title` keeps upstream's `&&` mnemonic marker.
#[derive(Clone, Debug)]
pub(crate) struct MenuItem {
    pub(crate) menu: MenuId,
    pub(crate) entry: Entry,
    pub(crate) title: &'static str,
    pub(crate) group: &'static str,
    pub(crate) order: f64,
    pub(crate) when: Option<Expr>,
}

/// `MenuItemAction`, `SubmenuItemAction` or `Separator`, as a menu shows them: what
/// `getFlatContextMenuActions(menu.getActions())` hands a surface.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MenuAction {
    /// `enabled` is the command's `precondition`, `checked` its `toggled` clause.
    Command { id: &'static str, title: String, enabled: bool, checked: bool },
    /// `SubmenuItemAction` carries the submenu's own actions; `id` is here because the menu bar
    /// rebuilds a menu when the pointer walks along its titles, and needs the `MenuId` to ask for it.
    Submenu { id: MenuId, title: String, actions: Vec<MenuAction> },
    Separator,
}

impl MenuAction {
    /// The titles a menu shows, with a separator as `-`: the shortest way to say what a menu lists,
    /// and what the checks below compare.
    #[cfg(test)]
    pub(crate) fn titles(actions: &[MenuAction]) -> Vec<String> {
        actions
            .iter()
            .map(|action| match action {
                MenuAction::Command { title, .. } | MenuAction::Submenu { title, .. } => title.clone(),
                MenuAction::Separator => "-".to_string(),
            })
            .collect()
    }
}

/// One registration: menu, submenu or command id, title, group, order, `when`, and the command's own
/// `precondition`. Same shape as the native table's `Row`.
type Row = (MenuId, Option<MenuId>, &'static str, &'static str, &'static str, f64, Option<&'static str>, Option<&'static str>);

/// The registrations, one row per item, in the order the contributing files list them. Group names,
/// orders, titles and `when` clauses are `native/crates/app/src/menus.rs`'s, which copies them from
/// the upstream file the comment names.
const WORKBENCH_MENUS: &[Row] = &[
    // menubar.contribution.ts `MenubarMainMenu`: the top-level titles, in this order, with Run and
    // Terminal absent because no ported row fills them.
    (MenuId::MenubarMainMenu, Some(MenuId::MenubarFileMenu), "", "&&File", "", 1., None, None),
    (MenuId::MenubarMainMenu, Some(MenuId::MenubarEditMenu), "", "&&Edit", "", 2., None, None),
    (MenuId::MenubarMainMenu, Some(MenuId::MenubarSelectionMenu), "", "&&Selection", "", 3., None, None),
    (MenuId::MenubarMainMenu, Some(MenuId::MenubarViewMenu), "", "&&View", "", 4., None, None),
    (MenuId::MenubarMainMenu, Some(MenuId::MenubarGoMenu), "", "&&Go", "", 5., None, None),
    (MenuId::MenubarMainMenu, Some(MenuId::MenubarHelpMenu), "", "&&Help", "", 8., None, None),
    // fileActions.contribution.ts, order 1 and 3 of the `4_save` group. Save As (order 2) needs a
    // file dialog, and Save All is the same entry point this port already has: `Workbench::save`
    // writes every buffer back, which is what `saveAll` does.
    (MenuId::MenubarFileMenu, None, "workbench.action.files.save", "&&Save", "4_save", 1., None, Some("activeEditor || foldersViewVisible && sideBarFocus")),
    (MenuId::MenubarFileMenu, None, "saveAll", "Save A&&ll", "4_save", 3., None, Some("dirtyWorkingCopies")),
    // preferences.contribution.ts: the Preferences submenu, off macOS only.
    (MenuId::MenubarFileMenu, Some(MenuId::MenubarPreferencesMenu), "", "&&Preferences", "5_autosave", 2., Some("!isMacNative"), None),
    // fileActions.contribution.ts.
    (MenuId::MenubarFileMenu, None, "workbench.action.closeActiveEditor", "&&Close Editor", "6_close", 2., None, Some("activeEditor || foldersViewVisible && sideBarFocus")),
    // preferences.contribution.ts: Settings and Keyboard Shortcuts, orders 2 and 4 of the one group.
    (MenuId::MenubarPreferencesMenu, None, "workbench.action.openSettings", "&&Settings", "2_configuration", 2., None, None),
    (MenuId::MenubarPreferencesMenu, None, "workbench.action.openGlobalKeybindings", "Keyboard Shortcuts", "2_configuration", 4., None, None),
    // editor.contribution.ts (undo, redo) and editActions.ts (Cut, Copy, Paste).
    (MenuId::MenubarEditMenu, None, "undo", "&&Undo", "1_do", 1., None, None),
    (MenuId::MenubarEditMenu, None, "redo", "&&Redo", "1_do", 2., None, None),
    (MenuId::MenubarEditMenu, None, "editor.action.clipboardCutAction", "Cu&&t", "2_ccp", 1., None, None),
    (MenuId::MenubarEditMenu, None, "editor.action.clipboardCopyAction", "&&Copy", "2_ccp", 2., None, None),
    (MenuId::MenubarEditMenu, None, "editor.action.clipboardPasteAction", "&&Paste", "2_ccp", 4., None, None),
    // findController.ts, and searchActionsFind.ts for Find in Files.
    (MenuId::MenubarEditMenu, None, "actions.find", "&&Find", "3_find", 1., None, Some("editorFocus || editorIsOpen")),
    (MenuId::MenubarEditMenu, None, "editor.action.startFindReplaceAction", "&&Replace", "3_find", 2., None, Some("editorFocus || editorIsOpen")),
    (MenuId::MenubarEditMenu, None, "workbench.action.findInFiles", "Find &&in Files", "4_find_global", 1., Some("!isSessionsWindow"), Some("!isSessionsWindow")),
    // editorActions.ts.
    (MenuId::MenubarSelectionMenu, None, "editor.action.selectAll", "&&Select All", "1_basic", 1., None, None),
    // quickAccess.contribution.ts, gotoLine.ts, and layoutActions.ts for the two view containers the
    // port has. Word Wrap is appended in `workbench_menus`, as `toggleWordWrap.ts` registers it.
    (MenuId::MenubarViewMenu, None, "workbench.action.showCommands", "&&Command Palette...", "1_open", 1., None, None),
    (MenuId::MenubarViewMenu, None, "workbench.view.explorer", "&&Explorer", "3_sidebar", 0., Some("viewContainer.workbench.view.explorer.enabled"), Some("viewContainer.workbench.view.explorer.enabled")),
    (MenuId::MenubarViewMenu, None, "workbench.view.search", "&&Search", "3_sidebar", 1., Some("workbench.view.search.active"), Some("workbench.view.search.active")),
    // quickAccess.contribution.ts and gotoLine.ts.
    (MenuId::MenubarGoMenu, None, "workbench.action.quickOpen", "Go to &&File...", "3_global_nav", 1., None, None),
    (MenuId::MenubarGoMenu, None, "workbench.action.gotoLine", "Go to &&Line/Column...", "5_infile_nav", 1., None, None),
    // quickAccess.contribution.ts in the Help menu.
    (MenuId::MenubarHelpMenu, None, "workbench.action.showCommands", "Show All Commands", "1_welcome", 2., None, None),
    // ---- The three context menus ------------------------------------------------------------
    // The spike's own surfaces, in the titles and grouping the popup has always drawn. Upstream's
    // `EditorTitleContext` holds Close, Close Others and Close All in one group (`1_close`), and its
    // `EditorContext` has no Select All or Undo and Redo, so these are not upstream's row lists: the
    // ids, the titles and the `when` clauses are, and the enablement is now the model's.
    (MenuId::TabContext, None, "workbench.action.closeActiveEditor", "Close", "1_close", 10., None, None),
    (MenuId::TabContext, None, "workbench.action.closeOtherEditors", "Close Others", "2_close", 20., None, Some("multipleEditors")),
    (MenuId::TabContext, None, "workbench.action.closeEditorsInGroup", "Close All", "2_close", 50., None, None),
    (MenuId::ExplorerContext, None, "explorer.openFile", "Open", "1_open", 10., None, None),
    (MenuId::ExplorerContext, None, "workbench.action.closeActiveEditor", "Close", "2_close", 20., None, Some("editorIsOpen")),
    (MenuId::EditorContext, None, "editor.action.clipboardCutAction", "Cut", "1_cutcopypaste", 10., None, Some("editorHasSelection")),
    (MenuId::EditorContext, None, "editor.action.clipboardCopyAction", "Copy", "1_cutcopypaste", 20., None, Some("editorHasSelection")),
    (MenuId::EditorContext, None, "editor.action.clipboardPasteAction", "Paste", "1_cutcopypaste", 40., None, None),
    (MenuId::EditorContext, None, "editor.action.selectAll", "Select All", "2_select", 10., None, None),
    (MenuId::EditorContext, None, "undo", "Undo", "3_undo", 10., None, Some("canUndo")),
    (MenuId::EditorContext, None, "redo", "Redo", "3_undo", 20., None, Some("canRedo")),
];

/// The registry with the clauses parsed: the workbench's `self.menus`, built once.
pub(crate) fn workbench_menus() -> Vec<MenuItem> {
    let mut items: Vec<MenuItem> = WORKBENCH_MENUS
        .iter()
        .map(|&(menu, submenu, id, title, group, order, when, precondition)| MenuItem {
            menu,
            entry: match submenu {
                Some(submenu) => Entry::Submenu { submenu },
                None => Entry::Command { id, precondition: precondition.and_then(Expr::deserialize), toggled: None },
            },
            title,
            group,
            order,
            when: when.and_then(Expr::deserialize),
        })
        .collect();
    // toggleWordWrap.ts `ToggleWordWrapAction`, the one View item whose registration carries a
    // `toggled`: enabled while the editor can toggle, checked while it wraps.
    items.push(MenuItem {
        menu: MenuId::MenubarViewMenu,
        entry: Entry::Command {
            id: "editor.action.toggleWordWrap",
            precondition: Some(Expr::has("canToggleWordWrap")),
            toggled: Some(Expr::has("editorWordWrap")),
        },
        title: "&&Word Wrap",
        group: "6_editor",
        order: 1.,
        when: None,
    });
    items
}

/// `getFlatContextMenuActions(menu.getActions())`: the items of `menu` whose `when` holds, sorted and
/// joined by a separator wherever the group changes. A submenu with nothing in it is left out, which
/// is how the Preferences submenu disappears on a build that has no preferences to show.
pub(crate) fn menu_actions(registry: &[MenuItem], menu: MenuId, context: &dyn Context) -> Vec<MenuAction> {
    let holds = |expr: &Option<Expr>| expr.as_ref().is_none_or(|expr| expr.evaluate(context));
    let mut items: Vec<&MenuItem> = registry.iter().filter(|item| item.menu == menu && holds(&item.when)).collect();
    items.sort_by(|a, b| compare_menu_items(a, b));
    let mut actions = Vec::new();
    let mut group: Option<&str> = None;
    for item in items {
        let action = match &item.entry {
            Entry::Command { id, precondition, toggled } => MenuAction::Command {
                id,
                title: mnemonic_menu_label(item.title),
                enabled: holds(precondition),
                checked: toggled.as_ref().is_some_and(|toggled| toggled.evaluate(context)),
            },
            Entry::Submenu { submenu } => {
                let actions = menu_actions(registry, *submenu, context);
                if actions.is_empty() {
                    continue;
                }
                MenuAction::Submenu { id: *submenu, title: mnemonic_menu_label(item.title), actions }
            }
        };
        if group.is_some_and(|group| group != item.group) {
            actions.push(MenuAction::Separator);
        }
        group = Some(item.group);
        actions.push(action);
    }
    actions
}

/// One title of the menu bar: the menu it opens, its drawn label, the letter Alt takes for it, and the
/// rows it holds.
pub(crate) struct MenubarMenu {
    pub(crate) title: String,
    pub(crate) mnemonic: Option<char>,
    pub(crate) actions: Vec<MenuAction>,
}

/// `MenubarControl.getMenubarMenus`'s list of menus: the main menu's submenus, in their `order`, each
/// with the rows it would open. Walked here rather than read off `menu_actions`, because the bar needs
/// each title's `MenuId` and mnemonic, which a flat action list does not carry.
pub(crate) fn menubar_menus(registry: &[MenuItem], context: &dyn Context) -> Vec<MenubarMenu> {
    let holds = |expr: &Option<Expr>| expr.as_ref().is_none_or(|expr| expr.evaluate(context));
    let mut items: Vec<&MenuItem> = registry
        .iter()
        .filter(|item| item.menu == MenuId::MenubarMainMenu && holds(&item.when))
        .collect();
    items.sort_by(|a, b| compare_menu_items(a, b));
    let mut menus = Vec::new();
    for item in items {
        // A title is only ever a submenu: `menubar.contribution.ts` registers no bare command there.
        let Entry::Submenu { submenu } = &item.entry else { continue };
        let actions = menu_actions(registry, *submenu, context);
        if actions.is_empty() {
            continue;
        }
        menus.push(MenubarMenu {
            title: mnemonic_menu_label(item.title),
            mnemonic: mnemonic(item.title),
            actions,
        });
    }
    menus
}

/// The mnemonic of a title: the character after its `&&`, lower case, which is how `MenuBar`
/// registers it (`registerMnemonic` keys `Alt+<letter>` by it).
pub(crate) fn mnemonic(title: &str) -> Option<char> {
    let mut characters = title.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '&' && characters.peek() == Some(&'&') {
            // The marker is two ampersands and the mnemonic is the character after them.
            characters.next();
            return characters.next().map(|character| character.to_ascii_lowercase());
        }
    }
    None
}

/// `MenuInfo.compareMenuItems`: groups by name with `navigation` first and no group last, then order,
/// then title.
pub(crate) fn compare_menu_items(a: &MenuItem, b: &MenuItem) -> Ordering {
    if a.group != b.group {
        match (a.group, b.group) {
            ("", _) => return Ordering::Greater,
            (_, "") => return Ordering::Less,
            ("navigation", _) => return Ordering::Less,
            (_, "navigation") => return Ordering::Greater,
            (a, b) => match locale_compare(a, b) {
                Ordering::Equal => {}
                order => return order,
            },
        }
    }
    a.order.total_cmp(&b.order).then_with(|| locale_compare(a.title, b.title))
}

/// `String.prototype.localeCompare` under the ICU root collation, which orders punctuation, then
/// digits, then letters, as `command_palette::locale_compare` in the native port does. Left out: that
/// function's accent stripping (`try_normalize_to_base`), because every label and group here is
/// ASCII.
fn locale_compare(a: &str, b: &str) -> Ordering {
    // The root collation order of ASCII punctuation and symbols, from the same table as the native port.
    const ASCII_SYMBOLS: &str = "_-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$";
    let primary = |text: &str| -> Vec<(u8, u32)> {
        text.to_lowercase()
            .chars()
            .map(|character| {
                if let Some(rank) = ASCII_SYMBOLS.find(character) {
                    return (1, rank as u32);
                }
                let class = if character.is_whitespace() {
                    0
                } else if character.is_numeric() {
                    3
                } else if character.is_alphabetic() {
                    4
                } else {
                    2
                };
                (class, character as u32)
            })
            .collect()
    };
    let case = |text: &str| -> Vec<bool> { text.chars().map(char::is_uppercase).collect() };
    primary(a).cmp(&primary(b)).then_with(|| case(a).cmp(&case(b))).then_with(|| a.cmp(b))
}

/// `labels.ts` `mnemonicMenuLabel`'s marker removed: `&&File` is drawn `File`, and the character
/// after the marker is the mnemonic Alt takes. Native's `mnemonic_menu_label` is the macOS form,
/// which drops the parenthesised letter as well; the drawn bar keeps it, the way the reference's
/// `MenuBar` does when it wraps it in `<mnemonic>`.
pub(crate) fn mnemonic_menu_label(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut characters = label.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '&' && characters.peek() == Some(&'&') {
            characters.next();
            continue;
        }
        out.push(character);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every `when` and `precondition` a row names has to parse. One that did not would leave its
    /// item always shown and always enabled - `Expr::deserialize` answers `None`, which reads as "no
    /// condition" - so the table is checked rather than trusted.
    #[test]
    fn every_clause_parses() {
        for &(menu, _, id, title, group, _, when, precondition) in WORKBENCH_MENUS {
            for (clause, named) in [(when, "when"), (precondition, "precondition")] {
                if let Some(clause) = clause {
                    assert!(
                        Expr::deserialize(clause).is_some(),
                        "{menu:?} {id} {title:?} {group}: the {named} clause {clause:?} does not parse"
                    );
                }
            }
        }
    }

    /// `mnemonic_menu_label` drops the marker and keeps the letter the marker marks.
    #[test]
    fn mnemonics_are_dropped() {
        assert_eq!(mnemonic_menu_label("&&File"), "File");
        assert_eq!(mnemonic_menu_label("Cu&&t"), "Cut");
        assert_eq!(mnemonic_menu_label("Find &&in Files"), "Find in Files");
        assert_eq!(mnemonic_menu_label("Com&&bo"), "Combo");
        assert_eq!(mnemonic_menu_label("Save A&&ll"), "Save All");
    }

    /// The main menu's order comes from the rows, not from the table's order: `locale_compare` reads
    /// group names numerically, so `4_save` sits before `5_autosave` and `6_close` after it.
    #[test]
    fn groups_sort_by_their_names() {
        let menus = workbench_menus();
        let context = crate::contextkey::Values::new();
        let titles = MenuAction::titles(&menu_actions(&menus, MenuId::MenubarFileMenu, &context));
        assert_eq!(titles, vec!["Save", "Save All", "-", "Preferences", "-", "Close Editor"]);
    }

    /// A submenu with no rows left is left out of its parent, which is what hides Preferences on a build
    /// that registers none of its items.
    #[test]
    fn an_empty_submenu_disappears() {
        let menus = vec![MenuItem {
            menu: MenuId::MenubarMainMenu,
            entry: Entry::Submenu { submenu: MenuId::MenubarPreferencesMenu },
            title: "&&Preferences",
            group: "",
            order: 1.,
            when: None,
        }];
        let context = crate::contextkey::Values::new();
        assert!(menu_actions(&menus, MenuId::MenubarMainMenu, &context).is_empty());
    }
}

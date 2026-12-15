//! The page's geometry, in one place and in VS Code's own terms.
//!
//! The spike used to scatter these as literals across `theme.rs`, `workbench.rs` and `editor.rs`, which
//! made "the line numbers touch the sidebar" a hunt rather than a value. Every number here is copied
//! from the file upstream uses to declare it, and the comment beside each names that file - so a
//! difference from VS Code is a visible decision rather than an accident.
//!
//! Two upstream systems are worth copying before the numbers: the **spacing scale**, which VS Code's
//! modern UI writes its paddings in (`--vscode-spacing-sizeNN`, where `NN` is the pixels times ten),
//! and the **editor layout model** of `editorOptions.ts`' `EditorLayoutInfo`, where the gutter to the
//! left of the text is `glyphMarginWidth + lineNumbersWidth + lineDecorationsWidth` rather than one
//! number somebody picked.
//!
//! This is a `const` struct, so it cannot be changed at run time yet: `workbench.zoomLevel` and a
//! sidebar sash both need to move these, and the plan is a `Metrics` value threaded from the
//! workbench rather than a constant. Until then, changing a value here changes the page and nothing
//! else, which is the point of the module.

/// VS Code's spacing scale: `--vscode-spacing-size20` is 2px, `size240` is 24px, and the number is
/// the pixels times ten. Taken from the workbench's own tokens (`base/browser/ui/menu/menu.ts` uses
/// `var(--vscode-spacing-size240, 24px)` for a menu row's height).
#[allow(dead_code)]
pub(crate) mod spacing {
    /// `--vscode-spacing-size20`, 2px.
    pub(crate) const SIZE20: f32 = 2.;
    /// `--vscode-spacing-size40`, 4px.
    pub(crate) const SIZE40: f32 = 4.;
    /// `--vscode-spacing-size60`, 6px.
    pub(crate) const SIZE60: f32 = 6.;
    /// `--vscode-spacing-size80`, 8px.
    pub(crate) const SIZE80: f32 = 8.;
    /// `--vscode-spacing-size120`, 12px.
    pub(crate) const SIZE120: f32 = 12.;
    /// `--vscode-spacing-size160`, 16px.
    pub(crate) const SIZE160: f32 = 16.;
    /// `--vscode-spacing-size200`, 20px.
    pub(crate) const SIZE200: f32 = 20.;
    /// `--vscode-spacing-size240`, 24px.
    pub(crate) const SIZE240: f32 = 24.;
}

/// The workbench's geometry.
pub(crate) struct Metrics {
    /// `--activity-bar-width`, whose fallback in `activitybarpart.css` is 48px.
    pub(crate) activity_bar_width: f32,
    /// The sidebar's width. Upstream's floor is 300 (`sidebarPart.ts`, `Math.max(width, 300)`); the
    /// spike draws 190, which is a deviation on purpose - moving it moves every probe's coordinates,
    /// so it belongs in one commit that derives those coordinates from this table.
    pub(crate) sidebar_width: f32,
    /// The row the menu bar fills. Upstream's title bar is 30 (35 with the command centre), and this
    /// is the spike's own row for the ported menu bar.
    pub(crate) title_height: f32,
    /// `EDITOR_TAB_HEIGHT.normal` in `editorTabsControl.ts` is 35, its `modernUI` 32 (a 24px tab and
    /// 8px of padding), and `compact` 22. The spike draws 30, between the two.
    pub(crate) tab_strip_height: f32,
    /// `breadcrumbsControl.ts`'s band, 22px.
    pub(crate) breadcrumbs_height: f32,
    /// `statusbarpart.css`, `height: 22px`.
    pub(crate) status_height: f32,
    /// The chrome's font size: tab labels, the explorer's rows and the status bar.
    pub(crate) ui_font_size: f32,
    /// A row's height in the editor, which `editor.lineHeight: 0` derives from the font size
    /// (`settings.rs` scales this ratio by `editor.fontSize`).
    pub(crate) line_height: f32,
    /// The gutter's total width, left of the text.
    pub(crate) gutter_width: f32,
    /// The folding control's box at the gutter's right edge (`foldingDecorations.ts`).
    pub(crate) fold_control_width: f32,
    /// `glyphMarginWidth` in `editorOptions.ts`' `EditorLayoutInfo`: `lineHeight` times the lane
    /// count, which `editorConfiguration.ts` defaults to 1. It is the inset left of the line numbers,
    /// and its absence was why the numbers sat against the sidebar.
    pub(crate) glyph_margin_width: f32,
}

impl Metrics {
    /// The x the editor's column starts at with the sidebar shown.
    pub(crate) const fn editor_x(&self) -> f32 {
        self.editor_x_with(true)
    }

    /// The x the editor's column starts at, given whether the sidebar is drawn. It has to be asked
    /// rather than assumed: hiding the part moves every window-absolute x by `sidebar_width`, and a
    /// hit test that keeps subtracting the old one names a column the pointer is not in - which is
    /// exactly what tapping the text did after `Ctrl+B` until this existed.
    pub(crate) const fn editor_x_with(&self, sidebar: bool) -> f32 {
        self.activity_bar_width + if sidebar { self.sidebar_width } else { 0. }
    }

    /// The y the first editor row starts at: the menu bar, the tab strip and the breadcrumbs.
    pub(crate) const fn editor_y(&self) -> f32 {
        self.title_height + self.tab_strip_height + self.breadcrumbs_height
    }

    /// Everything above and below the editor: the chrome's own height.
    pub(crate) const fn chrome_height(&self) -> f32 {
        self.editor_y() + self.status_height
    }
}

/// The values the spike draws with.
pub(crate) const METRICS: Metrics = Metrics {
    activity_bar_width: 48.,
    sidebar_width: 190.,
    title_height: 26.,
    tab_strip_height: 30.,
    breadcrumbs_height: 22.,
    status_height: 22.,
    ui_font_size: 12.,
    line_height: 20.,
    gutter_width: 52.,
    fold_control_width: 12.,
    glyph_margin_width: 20.,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_is_the_sum_of_its_parts() {
        assert_eq!(METRICS.editor_x(), 238.);
        assert_eq!(METRICS.editor_y(), 78.);
        assert_eq!(METRICS.chrome_height(), 100.);
    }

    #[test]
    fn hiding_the_sidebar_moves_the_editor_left_by_its_width() {
        assert_eq!(METRICS.editor_x_with(false), METRICS.activity_bar_width);
        assert_eq!(METRICS.editor_x() - METRICS.editor_x_with(false), METRICS.sidebar_width);
    }

    #[test]
    fn the_gutter_leaves_a_gap_before_the_numbers() {
        // The gutter is 52 wide; the glyph margin takes the first 20, which is the space that used to
        // be zero and made the digits touch the sidebar. The digits and the folding control share
        // what is left, and the text grid still starts at the gutter's full width.
        assert!(METRICS.glyph_margin_width >= spacing::SIZE200);
        assert!(METRICS.glyph_margin_width + METRICS.fold_control_width < METRICS.gutter_width);
    }
}

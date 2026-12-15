//! The breadcrumb band: the open file's path, in the 22px strip between the tab strip and the
//! editor's first row.
//!
//! `BreadcrumbsControl` puts the band in the editor group's title, under the tabs
//! (`breadcrumbs-below-tabs`), and `BreadcrumbsWidget` draws one item per path element with a
//! separator before each. This is that band for the one model this workbench has: a folder the
//! explorer lists and the files in it, so the folder is the first segment and the open file the last.
//!
//! Two things are chosen rather than quoted, and named where they are drawn:
//!
//! - Upstream's `BreadcrumbsModel._initFilePathInfo` adds a `ROOT_FOLDER` element only for a
//!   workspace with more than one folder, so a single-folder workspace showing a file at its root
//!   draws that file alone. The brief for this surface asks for the path split into segments, so the
//!   folder is drawn as the first *path* segment instead, with the chevron before it that the
//!   `root_folder` rule would hide - which is also what gives the band the 16px indent
//!   `breadcrumbsWidget.css` gives a first item's `::before`.
//! - Upstream's hover changes only the colour (`breadcrumbsWidget.ts` `_style` writes no `:hover`
//!   background). The brief asks for a hover background, so a hovered segment takes
//!   `list.hoverBackground`, the theme's own hover ink.
//!
//! A click is only offered where it can do something: the folder segment switches the sidebar to the
//! Explorer, which is where that folder's row is, and the file segment and any deeper one are plain
//! text - there is no picker behind them and no row for them to reveal. The one path this workbench
//! has is flat, so the deeper case is written but never drawn.

use std::cell::RefCell;

use gpui::prelude::*;
use gpui::{AnyElement, Context, Window, div, px, rgb};
use wasm_bindgen::prelude::*;

use crate::editor::advance;
use crate::fs;
use crate::icons;
use crate::theme::*;
use crate::workbench::Workbench;

/// One segment of the path: its label, the box its label occupies in page pixels, and whether it is
/// the file the editor has open.
struct Segment {
    label: String,
    x: f32,
    width: f32,
    /// The folder the explorer lists, which is the one segment a click can reveal.
    reveals: bool,
}

impl Workbench {
    /// The path this band shows: the working folder, then the open file split on its separator. A name
    /// without one - every file this spike's folder holds - is a single last segment.
    ///
    /// Nothing is drawn while no tab is open: `BreadcrumbsControl.layout` hides the whole control when
    /// the editor is not a text editor, and an empty workbench is that case. The band's 22px stays
    /// reserved, because [`EDITOR_Y`] and [`CHROME_HEIGHT`] are the layout the rest of the workbench
    /// measures itself against; what goes is the ink, not the row.
    fn breadcrumb_path(&self) -> Vec<String> {
        if !self.has_tab() {
            return Vec::new();
        }
        let mut segments = vec![fs::folder()];
        segments.extend(self.buffer().name.split('/').map(str::to_string));
        segments
    }

    fn breadcrumb_segments(&self, window: &Window) -> Vec<Segment> {
        let advance = advance(window, FONT_SIZE);
        let mut x = self.editor_x() + BREADCRUMB_SEPARATOR_WIDTH;
        let mut segments = Vec::new();
        let path = self.breadcrumb_path();
        for (index, label) in path.iter().enumerate() {
            if index > 0 {
                x += BREADCRUMB_SEPARATOR_WIDTH;
            }
            let width = label.chars().count() as f32 * advance;
            segments.push(Segment {
                label: label.clone(),
                x,
                width,
                reveals: index == 0 && path.len() > 1,
            });
            x += width;
        }
        segments
    }

    /// The band: `breadcrumb.background` is `editor.background`, so it is `BG` and only the segments
    /// are ink.
    pub(crate) fn breadcrumbs(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let segments = self.breadcrumb_segments(window);
        publish(self, &segments);
        let last = segments.len().saturating_sub(1);
        let mut children: Vec<AnyElement> = vec![
            // The first item's `::before`: a 16px box holding a space, which is the band's indent.
            div().w(px(BREADCRUMB_SEPARATOR_WIDTH)).h_full().flex_shrink_0().into_any_element(),
        ];
        for (index, segment) in segments.into_iter().enumerate() {
            if index > 0 {
                children.push(separator());
            }
            let current = index == last;
            let label = div()
                .id(("breadcrumb", index))
                .h_full()
                .flex()
                .items_center()
                .flex_shrink_0()
                .text_size(px(FONT_SIZE))
                .whitespace_nowrap()
                .text_color(rgb(if current { BREADCRUMB_FG_CURRENT } else { BREADCRUMB_FG }))
                .hover(|element| {
                    element
                        .bg(rgb(BREADCRUMB_HOVER))
                        .text_color(rgb(BREADCRUMB_FG_CURRENT))
                })
                .when(index == last, |element| element.pr(px(8.)))
                .child(segment.label);
            let label = if segment.reveals {
                label.cursor_pointer().on_click(cx.listener(|workbench, _event, _window, cx| {
                    // The folder's row is the explorer's, so revealing it is opening the drawer that
                    // holds it - the one honest place a click on this band can land.
                    workbench.open_explorer(cx);
                }))
            } else {
                label
            };
            children.push(label.into_any_element());
        }
        div()
            .id("breadcrumbs")
            .h(px(BREADCRUMBS_HEIGHT))
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .overflow_hidden()
            .bg(rgb(BG))
            .children(children)
            .into_any_element()
    }
}

/// A separator: `editortitlecontrol.css` gives it a 16px wide, 22px high box with the chevron centred,
/// and `breadcrumbsControl.ts` registers that icon as `Codicon.chevronRight`.
fn separator() -> AnyElement {
    div()
        .h_full()
        .w(px(BREADCRUMB_SEPARATOR_WIDTH))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .child(icons::codicon(
            icons::CHEVRON_RIGHT,
            BREADCRUMB_SEPARATOR_SIZE,
            BREADCRUMB_SEPARATOR,
        ))
        .into_any_element()
}

// The probe's seam, the same `inline_js` bridge the rest of the spike uses: the band is pixels, so the
// boxes its labels occupy have to be readable from the page for a probe to hover one.
#[wasm_bindgen(inline_js = r#"
const sink = () => (typeof globalThis.__rscodeBreadcrumbsSink === "function" ? globalThis.__rscodeBreadcrumbsSink : null);
export function rscodeBreadcrumbs(state) {
  const target = sink();
  if (target) target(JSON.parse(state));
}
"#)]
unsafe extern "C" {
    #[wasm_bindgen(js_name = rscodeBreadcrumbs)]
    fn rscode_breadcrumbs(state: &str);
}

thread_local! {
    /// The last payload handed to the page, so a frame that changed nothing does not cross into
    /// JavaScript.
    static PUBLISHED: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// What the page reads as `globalThis.__rscodeBreadcrumbs`: the band's box and each segment's.
fn publish(workbench: &Workbench, segments: &[Segment]) {
    let segments: Vec<String> = segments
        .iter()
        .enumerate()
        .map(|(index, segment)| {
            format!(
                "{{\"label\":{},\"x\":{},\"width\":{},\"current\":{},\"reveals\":{},\"separator\":{}}}",
                quoted(&segment.label),
                segment.x,
                segment.width,
                index + 1 == segments.len(),
                segment.reveals,
                index > 0,
            )
        })
        .collect();
    let payload = format!(
        "{{\"y\":{},\"height\":{},\"x\":{},\"separatorWidth\":{},\"segments\":[{}],\"editor\":{}}}",
        EDITOR_Y - BREADCRUMBS_HEIGHT,
        BREADCRUMBS_HEIGHT,
        EDITOR_X,
        BREADCRUMB_SEPARATOR_WIDTH,
        segments.join(","),
        workbench.has_tab(),
    );
    let changed = PUBLISHED.with(|last| {
        let mut last = last.borrow_mut();
        if last.as_deref() == Some(payload.as_str()) {
            return false;
        }
        *last = Some(payload.clone());
        true
    });
    if changed {
        rscode_breadcrumbs(&payload);
    }
}

/// A JSON string, for a label a file name could otherwise break.
fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            _ => out.push(character),
        }
    }
    out.push('"');
    out
}

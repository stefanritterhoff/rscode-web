//! The minimap: the second, coarse render of the lines the editor already tokenises, and its slider.
//!
//! It is `minimap.ts`'s two halves, reduced to what a canvas spike can draw. The layout is
//! `EditorLayoutInfoComputer._computeMinimapLayout` with the defaults this editor has, the slider is
//! `MinimapLayout.create`, and the lines are `InnerMinimap._renderLine`'s x positions with a flat
//! run for a line's tokens instead of `minimapCharRenderer`'s 1px glyphs: at one column per pixel and
//! two rows per line a glyph is a single pixel wide, so what it costs to draw is a run and what it
//! shows is its colour.
//!
//! What is not here, and why: view zones and the `fill`/`fit` sampling, `minimap.background` (null in
//! both default themes, so the canvas is `editor.background`), decorations and selections, section
//! headers, and the fade `editor.minimap.autohide` animates. The slider is drawn only while the
//! pointer is over the minimap or it is being dragged, which is `showSlider`'s default "mouseover"
//! (`minimap.css`'s `slider-mouseover`).
//!
//! The colours are the theme's, not this module's: `MINIMAP_SLIDER*` for the slider and, for the
//! lines, `syntax::Kind::color(FG)` - the same call `editor.rs`'s `push_run` makes for a row, so the
//! minimap cannot drift from the editor's own palette.

use std::cell::RefCell;

use gpui::prelude::*;
use gpui::{AnyElement, Context, MouseButton, Window, div, px, rgb};
use wasm_bindgen::prelude::*;

use crate::editor::advance;
use crate::syntax;
use crate::theme::*;
use crate::workbench::Workbench;

// The minimap's own metrics, in one place, each with the setting that gives it:
//
//   editor.minimap.size          "proportional"  the column is the viewport's share of the file and
//                                                is as tall as the editor (`_computeMinimapLayout`)
//   editor.minimap.maxColumn     120             the ceiling on its width, in columns
//   scrollbar.verticalScale      1               one column is `scale / pixelRatio` = 1px, so 120
//                                                columns is the 120px the width is capped at
//   editor.minimap.scale         1               with renderCharacters, `baseCharHeight` 2px a line
//   editor.minimap.renderCharacters true         ...which is what makes a line 2px tall
//   MINIMAP_GUTTER_WIDTH         8               the empty strip left of the first column
//
// A source of 1 is `Scrollbar.verticalScale`'s upstream stand-in: `editor.scrollbar.vertical`
// "auto" and `verticalScrollbarSize` 14 are `theme::SCROLLBAR_WIDTH`, which this module borrows
// rather than renames, because the minimap is laid against the scrollbar's own left edge.
const CHAR_WIDTH: f32 = 1.0;
const LINE_HEIGHT: f32 = 2.0;
const GUTTER: f32 = 8.0;
const MAX_COLUMN: f32 = 120.0;

/// `_computeMinimapLayout`'s result for this editor, in page pixels: where the column is, and how
/// big - its height being the editor's own, because `minimap.size` is proportional.
#[derive(Clone, Copy)]
pub(crate) struct Layout {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
    /// The text column's width, right of the line-number gutter and left of the scrollbar.
    remaining: f32,
    /// `typicalHalfwidthCharacterWidth`, the editor font's advance at `editor.fontSize`.
    advance: f32,
}

/// `MinimapLayout` for one frame: the slider, and the window of lines drawn behind it. In
/// proportional mode the drawn lines start at the first line and run until the canvas is full; a file
/// with more lines than the canvas holds scrolls the drawn window with the viewport, which is what
/// `startLineNumber` and `topPaddingLineCount` are for.
#[derive(Clone, Copy)]
pub(crate) struct Slider {
    pub(crate) needed: bool,
    /// The slider's top edge, from the minimap's top.
    pub(crate) top: f32,
    /// The slider's height: the viewport's own line count at the minimap's line height, which is the
    /// share of the minimap the visible rows take.
    pub(crate) height: f32,
    /// Editor pixels per slider pixel - `computedSliderRatio` - which is what a drag divides by.
    ratio: f32,
    /// The view's scroll position in editor pixels when this layout was made, which a drag adds to
    /// and which the next frame compares its own with.
    scroll_top: f32,
    /// The content's height in editor pixels, `scrollHeight`, for the same comparison.
    scroll_height: f32,
    /// The first line drawn, 1-based.
    pub(crate) first_line: usize,
    /// The last line drawn, 1-based.
    pub(crate) last_line: usize,
}

/// The minimap's own state: whether the pointer is over it, whether it is over the slider, a drag of
/// the slider, and the previous frame's slider - which `MinimapLayout.create` needs so that a scroll
/// in one direction never moves the drawn lines back.
#[derive(Default)]
pub(crate) struct State {
    pub(crate) hovered: bool,
    pub(crate) slider_hovered: bool,
    pub(crate) drag: Option<(f32, Slider)>,
    pub(crate) previous: Option<Slider>,
}

impl Workbench {
    /// `_computeMinimapLayout`: the minimap is as wide as `maxColumn` columns, or as much of the text
    /// column as is left once the scrollbar has its own, whichever is narrower - and it is laid
    /// against the scrollbar's left edge.
    pub(crate) fn minimap_layout(&self, window: &Window) -> Layout {
        let outer_width = window.bounds().size.width.as_f32() - self.editor_x();
        let outer_height = window.bounds().size.height.as_f32() - CHROME_HEIGHT;
        let remaining = (outer_width - GUTTER_NUMBER_WIDTH).max(0.);
        let advance = advance(window, self.config.font_size());
        let max_width = (MAX_COLUMN * CHAR_WIDTH).floor();
        let fitting = (((remaining - SCROLLBAR_WIDTH - 2.) * CHAR_WIDTH) / (advance + CHAR_WIDTH)).floor();
        let width = max_width.min(fitting.max(0.) + GUTTER);
        Layout {
            x: self.editor_x() + outer_width - width - SCROLLBAR_WIDTH,
            y: EDITOR_Y,
            width,
            height: outer_height,
            // The two inputs of `width` a probe needs to check it against upstream's formula without
            // measuring the font itself: the text column the width is fitted into, and one cell of it.
            remaining,
            advance,
        }
    }

    /// `MinimapLayout.create` for a viewport of `visible` rows. The padding and the view zones are
    /// zero and `editor.scrollBeyondLastLine` is off: this view stops at the last line, so there is no
    /// empty space under it to scroll into and the slider's range is the view's own.
    fn minimap_slider(&self, layout: &Layout, visible: usize) -> Slider {
        let line_height = self.config.line_height();
        let count = self.line_count();
        let lines = count as f32;
        let viewport_height = visible as f32 * line_height;
        let scroll_height = lines * line_height;
        let scroll_top = self.scroll_top as f32 * line_height;
        let fitting = (layout.height / LINE_HEIGHT).floor();
        let height = (visible as f32 * LINE_HEIGHT).floor();
        let mut max_top = (lines * LINE_HEIGHT - height).max(0.);
        max_top = max_top.min(layout.height - height);
        let ratio = if scroll_height > viewport_height {
            max_top / (scroll_height - viewport_height)
        } else {
            0.
        };
        let top = scroll_top * ratio;
        let mut slider = Slider {
            needed: max_top > 0.,
            top,
            height,
            ratio,
            scroll_top,
            scroll_height,
            first_line: 1,
            last_line: count,
        };
        if fitting >= lines {
            // Every line fits the canvas: the minimap does not scroll, so the slider is the scroll
            // position's share of it and the lines start at the top.
            return slider;
        }
        // More lines than the canvas holds: the drawn window starts where the viewport does, and the
        // slider is aligned to the line the viewport's first row is on.
        // `sliderTop * pixelRatio / minimapLineHeight`: how many minimap lines the slider is down,
        // which is how many lines the drawn window starts past the viewport's first one.
        let start = self.scroll_top.max(1) as f32;
        let mut first = (start - top / LINE_HEIGHT).floor().max(1.);
        if let Some(previous) = self.minimap.previous.filter(|previous| previous.scroll_height == scroll_height) {
            // Keep the drawn lines from jumping back while the scroll position only moves one way.
            if previous.scroll_top > scroll_top {
                first = first.min(previous.first_line as f32);
            }
            if previous.scroll_top < scroll_top {
                first = first.max(previous.first_line as f32);
            }
        }
        let partial = (scroll_top - (start - 1.) * line_height).clamp(0., line_height) / line_height;
        slider.top = (start - first + partial) * LINE_HEIGHT;
        slider.needed = true;
        slider.first_line = first as usize;
        slider.last_line = lines.min(first + fitting - 1.) as usize;
        slider
    }

    /// The minimap as this frame draws it: each line of it a 2px-high run per token of that line, one
    /// pixel per column, from `GUTTER` in - `InnerMinimap._renderLine` with a run where it draws a
    /// glyph - over the editor's background, with the slider over them.
    pub(crate) fn minimap(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let layout = self.minimap_layout(window);
        if layout.width <= GUTTER || layout.height <= LINE_HEIGHT {
            return None;
        }
        let visible = self.visible_rows(window, self.config.line_height());
        let slider = self.minimap_slider(&layout, visible);
        self.minimap.previous = Some(slider);
        let dragging = self.minimap.drag.is_some();
        let shown = self.minimap.hovered || dragging;
        // `_renderSlider`: `setDisplay(layout.sliderNeeded ? 'block' : 'none')`, so a file that fits
        // the viewport has no slider at all - not even a transparent one to tint its lines with.
        let banded = shown && slider.needed;
        publish(&layout, &slider, visible, banded);

        // A run under the slider is the slider's tint over it rather than over `BG`, so which tint is
        // in force has to be known before the lines are drawn: `tint` puts the same alpha over the run
        // that the slider's own opaque colour puts over the background.
        let (band, alpha) = if dragging {
            (MINIMAP_SLIDER_ACTIVE, MINIMAP_SLIDER_ALPHA)
        } else if self.minimap.slider_hovered {
            (MINIMAP_SLIDER_HOVER, MINIMAP_SLIDER_HOVER_ALPHA)
        } else {
            (MINIMAP_SLIDER, MINIMAP_SLIDER_ALPHA)
        };
        let tab_size = self.config.tab_size().max(1);
        let language = self.buffer().syntax();
        let mut ink: Vec<AnyElement> = Vec::new();
        for (index, line) in self.buffer().text.split('\n').enumerate() {
            let number = index + 1;
            if number > slider.last_line {
                break;
            }
            if number < slider.first_line {
                continue;
            }
            let y = (number - slider.first_line) as f32 * LINE_HEIGHT;
            if y + LINE_HEIGHT > layout.height {
                break;
            }
            let inside = banded && y + LINE_HEIGHT > slider.top && y < slider.top + slider.height;
            for (column, columns, colour) in runs(line, language, tab_size) {
                let colour = if inside { tint(colour, band, alpha) } else { colour };
                ink.push(
                    div()
                        .absolute()
                        .left(px(GUTTER + column * CHAR_WIDTH))
                        .top(px(y))
                        .w(px(columns * CHAR_WIDTH))
                        .h(px(LINE_HEIGHT))
                        .bg(rgb(colour))
                        .into_any_element(),
                );
            }
        }

        Some(
            div()
                .id("minimap")
                .absolute()
                .top_0()
                .right(px(SCROLLBAR_WIDTH))
                .w(px(layout.width))
                .h(px(layout.height))
                .overflow_hidden()
                .bg(rgb(BG))
                // `minimap.css`: the slider is invisible until the minimap is hovered or scrolled,
                // and it is opaque here because it is drawn over the runs rather than tinting them.
                .when(banded, |element| {
                    element.child(
                        div()
                            .id("minimap-slider")
                            .absolute()
                            .top(px(slider.top))
                            .left_0()
                            .w_full()
                            .h(px(slider.height))
                            .bg(rgb(band)),
                    )
                })
                .children(ink)
                .on_hover(cx.listener(|workbench, hovered: &bool, _window, cx| {
                    if workbench.minimap.hovered != *hovered {
                        workbench.minimap.hovered = *hovered;
                        if !*hovered {
                            workbench.minimap.slider_hovered = false;
                        }
                        cx.notify();
                    }
                }))
                // The slider's own hover colour, `minimapSlider.hoverBackground`: it follows the
                // pointer's y rather than a nested element's, so the run over it keeps its tint.
                .on_mouse_move(cx.listener(|workbench, event: &gpui::MouseMoveEvent, window, cx| {
                    if workbench.minimap.drag.is_some() {
                        return;
                    }
                    let layout = workbench.minimap_layout(window);
                    let visible = workbench.visible_rows(window, workbench.config.line_height());
                    let slider = workbench.minimap_slider(&layout, visible);
                    let y = event.position.y.as_f32() - layout.y;
                    let over = slider.needed && y >= slider.top && y < slider.top + slider.height;
                    if over != workbench.minimap.slider_hovered {
                        workbench.minimap.slider_hovered = over;
                        cx.notify();
                    }
                }))
                // A press on the slider drags it, a press on the body reveals the line under the
                // pointer: `minimap.ts` `_pointerDown` and `_sliderPointerDown`.
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|workbench, event: &gpui::MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        let layout = workbench.minimap_layout(window);
                        let visible = workbench.visible_rows(window, workbench.config.line_height());
                        let slider = workbench.minimap_slider(&layout, visible);
                        let y = event.position.y.as_f32() - layout.y;
                        if slider.needed && y >= slider.top && y < slider.top + slider.height {
                            // The drag's origin is a page y, because the moves it is measured against
                            // arrive from the editor's own handler and are page coordinates too.
                            workbench.minimap.drag = Some((event.position.y.as_f32(), slider));
                            cx.notify();
                        } else {
                            workbench.press_minimap(y, &slider, visible, cx);
                        }
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|workbench, _event, _window, cx| workbench.end_minimap_drag(cx)),
                )
                .into_any_element(),
        )
    }

    /// A press on the minimap's body: the line under the pointer is revealed in the middle of the
    /// viewport, which is `minimap.ts` `revealLineNumber` -> `revealRange(..., VerticalRevealType.
    /// Center)`.
    pub(crate) fn press_minimap(&mut self, y: f32, slider: &Slider, visible: usize, cx: &mut Context<Self>) {
        let index = (y / LINE_HEIGHT).floor().max(0.) as usize;
        let line = (index + slider.first_line).saturating_sub(1);
        let line = line.min(self.line_count().saturating_sub(1));
        self.scroll_to(line as i64 - (visible as i64 / 2), visible, cx);
    }

    /// `_startSliderDragging`'s move: `getDesiredScrollTopFromDelta` - the scroll position the drag
    /// began at, plus the distance travelled over the slider's ratio.
    pub(crate) fn drag_minimap(&mut self, y: f32, visible: usize, cx: &mut Context<Self>) {
        let Some((start, slider)) = self.minimap.drag else {
            return;
        };
        if slider.ratio <= 0. {
            return;
        }
        let position = slider.scroll_top + (y - start) / slider.ratio;
        self.scroll_to_px(position, visible, cx);
    }

    pub(crate) fn end_minimap_drag(&mut self, cx: &mut Context<Self>) {
        if self.minimap.drag.take().is_some() {
            cx.notify();
        }
    }
}

/// `colour` under the slider's tint: the slider paints `band` - already `BG` at `alpha` - and the run
/// keeps `1 - alpha` of its own distance from `BG`, which is what upstream's translucent slider does
/// to the canvas under it, so both what it covers and what it leaves showing come out the same.
fn tint(colour: u32, band: u32, alpha: f32) -> u32 {
    let channel = |hex: u32, shift: u32| ((hex >> shift) & 0xff) as f32;
    let mix = |shift: u32| {
        let value = channel(band, shift) + (1. - alpha) * (channel(colour, shift) - channel(BG, shift));
        (value.round().clamp(0., 255.) as u32) << shift
    };
    mix(16) | mix(8) | mix(0)
}

/// One line of the minimap: `(column, columns wide, colour)` for each run of characters that has ink.
/// `_renderLine` walks a line's characters from `GUTTER` on, one column each, drawing a glyph for
/// each and only advancing at a space or a tab, so a run is cut at both and the runs of an indented
/// line start further right. The colour is the token's, from the same `Kind::color` the editor's rows
/// read, with `FG` for everything that is not a token.
fn runs(line: &str, language: syntax::Language, tab_size: usize) -> Vec<(f32, f32, u32)> {
    let mut runs: Vec<(f32, f32, u32)> = Vec::new();
    let mut column = 0usize;
    for span in syntax::line_spans(line, language) {
        let colour = span.kind.color(FG);
        for character in span.text.chars() {
            match character {
                '\t' => {
                    column += tab_size - column % tab_size;
                    continue;
                }
                ' ' => {
                    column += 1;
                    continue;
                }
                _ => {}
            }
            match runs.last_mut() {
                Some((start, width, last)) if *last == colour && (*start + *width) as usize == column => {
                    *width += 1.;
                }
                _ => runs.push((column as f32, 1., colour)),
            }
            column += 1;
        }
    }
    runs
}

// The probe's seam, the same `inline_js` bridge `fs.rs`, `workbench.rs` and `editor.rs` use: a canvas
// is not a DOM, so the numbers the minimap's pixels are drawn from have to be readable from the page.
#[wasm_bindgen(inline_js = r#"
const sink = () => (typeof globalThis.__rscodeMinimapSink === "function" ? globalThis.__rscodeMinimapSink : null);
export function rscodeMinimap(state) {
  const target = sink();
  if (target) target(JSON.parse(state));
}
"#)]
unsafe extern "C" {
    #[wasm_bindgen(js_name = rscodeMinimap)]
    fn rscode_minimap(state: &str);
}

thread_local! {
    /// The last payload handed to the page, so a frame that changed nothing does not cross into
    /// JavaScript.
    static PUBLISHED: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// What the page reads as `globalThis.__rscodeMinimap`: the column and where it is, and the slider
/// inside it, so a probe can tell the pixels it asserts on from the numbers they were drawn from.
fn publish(layout: &Layout, slider: &Slider, visible: usize, shown: bool) {
    let payload = format!(
        "{{\"x\":{},\"y\":{},\"width\":{},\"height\":{},\"remaining\":{},\"advance\":{},\"lineHeight\":{},\"charWidth\":{},\"gutter\":{},\"maxColumn\":{},\"firstLine\":{},\"lastLine\":{},\"visibleLines\":{},\"slider\":{{\"needed\":{},\"top\":{},\"height\":{},\"ratio\":{},\"shown\":{}}}}}",
        layout.x,
        layout.y,
        layout.width,
        layout.height,
        layout.remaining,
        layout.advance,
        LINE_HEIGHT,
        CHAR_WIDTH,
        GUTTER,
        MAX_COLUMN,
        slider.first_line,
        slider.last_line,
        visible,
        slider.needed,
        slider.top,
        slider.height,
        slider.ratio,
        shown,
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
        rscode_minimap(&payload);
    }
}

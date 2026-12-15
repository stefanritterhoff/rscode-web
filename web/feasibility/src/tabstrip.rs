//! The editor tab strip: how wide each tab is, and which of them the bar has room for.
//!
//! Upstream has two rules here. `editorTabsControl.ts`'s `tabOptions` reads
//! `workbench.editor.tabSizing` and decides the width model - `fit` shrinks the tabs so the open
//! ones stay on the bar, `shrink` leaves every tab at the width its label asks for, `fixed` gives
//! them all `workbench.editor.tabSizingFixedWidth` - and `multiEditorTabsControl.ts` lays them out
//! against the bar's width and gathers what does not fit behind the overflow button. This module is
//! those two rules and nothing that draws.
//!
//! The arithmetic is the spike's own, not a port of `doLayoutTabsNonWrapping`: that function is not
//! in a source-only VS Code checkout - which is the tree every build here reads - and inventing a
//! line-by-line port of code nobody has read would be worse than owning four constants. What is
//! upstream's is the model: the three modes, the two defaults, and that overflow is gathered behind
//! one button rather than clipping the last tab.

/// The tab's own padding: `.tabs-container .tab` has `padding: 0 12px`, which `px_3` draws.
const PADDING: f32 = 12.0;
/// `.tab .monaco-icon-label-container` and the close button are 8px apart: the tab's `gap_2`.
const GAP: f32 = 8.0;
/// The close button's box (`tab_close`), 16px and `flex_shrink_0`.
const CLOSE: f32 = 16.0;
/// `workbench.editor.tabSizingFitMaxWidth`, whose default upstream is 240: the widest a `fit` tab
/// grows, so one long file name does not take the bar.
const FIT_MAX: f32 = 240.0;
/// `workbench.editor.tabSizingFixedWidth`, default 160: every `fixed` tab, whatever its label.
const FIXED: f32 = 160.0;
/// The overflow button's box: `.tabs-container .actions-container` holds the ellipsis at 28px.
pub(crate) const MORE: f32 = 28.0;
/// The narrowest a `fit` tab shrinks to before the bar overflows instead: the close button and the
/// padding either side of it, which is a tab with no label left to read.
const FIT_MIN: f32 = CLOSE + 2.0 * PADDING;

/// `workbench.editor.tabSizing`'s three modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sizing {
    /// Shrink the tabs so the open ones fit, down to [`FIT_MIN`], then overflow.
    Fit,
    /// Every tab at the width its label asks for; overflow as soon as the bar is full.
    Shrink,
    /// Every tab at [`FIXED`].
    Fixed,
}

impl Sizing {
    /// The mode a settings value names, `fit` for anything else: upstream's default, and what a
    /// value the registry did not accept would have read as.
    pub(crate) fn parse(value: &str) -> Self {
        match value {
            "shrink" => Sizing::Shrink,
            "fixed" => Sizing::Fixed,
            _ => Sizing::Fit,
        }
    }
}

/// A bar's layout for one frame: the width each drawn tab takes, and what is left over. The tabs
/// past [`Strip::hidden`] are not drawn; [`Strip::more`] says whether the overflow button is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Strip {
    pub(crate) widths: Vec<f32>,
    /// The first tab index that does not fit, which is `widths.len()` when they all do.
    pub(crate) hidden: usize,
    /// Whether the bar draws the overflow button.
    pub(crate) more: bool,
}

/// The width a tab at its label's natural size: the label, the padding either side of it, the gap
/// and the close button. `advance` is one character's width in the tab's font.
fn natural(label: &str, advance: f32) -> f32 {
    label.chars().count() as f32 * advance + 2.0 * PADDING + GAP + CLOSE
}

/// How many of `widths` fit in `budget`, in order.
fn take(widths: &[f32], budget: f32) -> usize {
    let mut used = 0.0;
    let mut count = 0;
    for width in widths {
        if used + width > budget {
            break;
        }
        used += width;
        count += 1;
    }
    count
}

/// Lays `labels` out on a bar `available` pixels wide.
pub(crate) fn layout(sizing: Sizing, labels: &[&str], advance: f32, available: f32) -> Strip {
    let available = available.max(0.0);
    let wanted: Vec<f32> = labels
        .iter()
        .map(|label| match sizing {
            Sizing::Fixed => FIXED,
            Sizing::Shrink => natural(label, advance),
            Sizing::Fit => natural(label, advance).min(FIT_MAX),
        })
        .collect();

    // `fit` spends the button's width before it shrinks anything, because a bar whose tabs ask for
    // more than it has is a bar that is about to overflow.
    let room = if wanted.iter().sum::<f32>() > available {
        (available - MORE).max(0.0)
    } else {
        available
    };
    let widths: Vec<f32> = if sizing == Sizing::Fit && wanted.iter().sum::<f32>() > available {
        let total: f32 = wanted.iter().sum::<f32>().max(1.0);
        let factor = room / total;
        wanted
            .iter()
            .map(|width| (width * factor).max(FIT_MIN))
            .collect()
    } else {
        wanted
    };

    // The button is only on the bar if something is behind it, so the first pass reserves nothing.
    if take(&widths, available) == widths.len() {
        return Strip {
            widths,
            hidden: labels.len(),
            more: false,
        };
    }
    let shown = take(&widths, (available - MORE).max(0.0));
    Strip {
        widths,
        hidden: shown,
        more: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 10px a character, which makes every width in these tests readable: a natural tab is
    /// `chars * 10 + 24 + 8 + 16`, so `Cargo.toml` is 148px, `main.rs` 118 and `README.md` 138.
    const ADVANCE: f32 = 10.0;
    const LABELS: [&str; 3] = ["Cargo.toml", "main.rs", "README.md"];

    #[test]
    fn a_short_strip_draws_every_tab_and_no_button() {
        let strip = layout(Sizing::Fit, &LABELS, ADVANCE, 900.0);
        assert_eq!(strip.widths, vec![148.0, 118.0, 138.0]);
        assert_eq!(strip.hidden, 3);
        assert!(!strip.more);
    }

    #[test]
    fn fit_shrinks_before_it_overflows() {
        // 404px of tabs on a 300px bar: the factor is (300 - 28) / 404, and every tab stays above
        // the floor, so all three are still drawn.
        let strip = layout(Sizing::Fit, &LABELS, ADVANCE, 300.0);
        assert_eq!(strip.hidden, 3);
        assert!(!strip.more);
        assert!(strip.widths[0] < 148.0 && strip.widths[0] > FIT_MIN);
    }

    #[test]
    fn fit_stops_at_the_floor_and_overflows() {
        // 100px cannot hold three 40px floors and the button, so one tab is drawn.
        let strip = layout(Sizing::Fit, &LABELS, ADVANCE, 100.0);
        assert!(strip.more);
        assert!(strip.widths.iter().all(|width| *width == FIT_MIN));
        assert_eq!(strip.hidden, 1);
    }

    #[test]
    fn shrink_overflows_without_shrinking() {
        let strip = layout(Sizing::Shrink, &LABELS, ADVANCE, 400.0);
        assert_eq!(strip.widths, vec![148.0, 118.0, 138.0]);
        assert!(strip.more);
        assert_eq!(strip.hidden, 2);
    }

    #[test]
    fn fixed_is_one_width_for_every_label() {
        let strip = layout(Sizing::Fixed, &LABELS, ADVANCE, 900.0);
        assert_eq!(strip.widths, vec![FIXED, FIXED, FIXED]);
        assert!(!strip.more);
        assert_eq!(strip.widths[0], 160.0);
    }

    #[test]
    fn a_bar_with_no_room_draws_the_button_and_nothing_else() {
        let strip = layout(Sizing::Fit, &LABELS, ADVANCE, 0.0);
        assert!(strip.more);
        assert_eq!(strip.hidden, 0);
    }
}

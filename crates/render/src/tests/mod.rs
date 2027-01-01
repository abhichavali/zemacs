//! Unit tests for the renderer, by topic. The helpers more than one topic
//! uses live here.
//!
//! - `lines.rs` — spans across lines, wide characters, wrapping and
//!   truncation, viewport lines, the gutter, panes and terminals.
//! - `ligature.rs` — runs of operators: where they break, the cache's bound, and
//!   which fonts join them.
//! - `overlays.rs` — display strings, overlay faces, images and the rows they
//!   claim, folds, type scale and line attributes.
//! - `git_marks.rs` — which marks a line gets.
//! - `layout.rs` — what lines are laid out as: hidden ones, centred ones, boxes,
//!   and pictures in, over and under the text.
//! - `hit.rs` — clicks, the wheel, mouse coordinates and the modeline click.
//! - `dashboard.rs` — the dashboard: what a short pane loses, and its menu as text.
//! - `chrome.rs` — the modeline and its bevel, truncation of
//!   chrome text.
//! - `floating.rs` — the palette, which-key, transients, and the boxes at the caret
//!   and the pointer: how a candidate is read, and where things go.
//! - `window.rs` — what needs a font or a window: the headless screenshot,
//!   finding and opening faces, DPI, corner masks, colour conversion.
//! - `slide.rs` — a view a key moved, on its way there: how far off it is
//!   drawn from one frame to the next, and what makes it jump instead.
//! - `video.rs` — the rectangle a film's picture is fitted into.
//! - `truncate_invariant.rs`, `scenes.rs` and `window_zoom.rs` — modules of
//!   their own before the split, kept whole.

mod boxes;
mod chrome;
mod dashboard;
mod floating;
mod git_marks;
mod hit;
mod layout;
mod ligature;
mod lines;
mod overlays;
/// What can be tested about scenes with no window open.
///
/// Painting cannot: every primitive under `draw_scene` ends at a `WindowCanvas`,
/// and there is no canvas without a window. Measuring almost entirely can, which
/// is the half that matters — it is the arithmetic a document's whole layout
/// hangs off, and its failures are silent rather than loud.
mod scenes;
mod slide;
mod strip;
mod truncate_invariant;
mod video;
mod window;
mod window_zoom;

use super::*;
use super::{dashboard::*, frame::*, hit::*};
use zemacs_core::display::{expand_line, substitute, wrap_breaks};
use zemacs_core::fold_hiding;
use zemacs_core::rows::{line_box, line_style, picture_cells, LineBox, LineStyle};

fn span(start: usize, end: usize, kind: HlKind) -> Span {
    Span { start, end, kind }
}

/// An overlay with nothing on it, made the way every one is.
fn overlay(id: u64, start: usize, end: usize) -> Overlay {
    let mut all = zemacs_core::overlay::Overlays::default();
    all.add(id, start, end);
    all.all()[0].clone()
}

/// Rows the pictures in line `l`'s text make it own, in a pane wide enough to
/// leave each its size.
fn image_tall(m: Metrics, buf: &Buffer, l: usize) -> usize {
    lay_out(m, buf, l, 100_000, false, 4).map_or(1, |laid| laid.body)
}

/// A pane's [`Metrics`] for the three counting functions, in the 20/15 em
/// box every image test below measures in: a row 20 pixels tall offering 15
/// of them above the baseline, roughly a 14pt monospace face.
///
/// `line_h` and `ascent` reach nothing but [`image_rows`], so a buffer with
/// nothing rasterised counts exactly the same rows whatever they are — which
/// is why the tests that predate images pass an `Editor::new()` and ignore
/// them.
fn pane_metrics(ed: &Editor, cell_w: i32) -> Metrics<'_> {
    Metrics { editor: ed, cell_w, line_h: 20, ascent: 15 }
}

/// The same, in the `LH`/`CW` cell the click tests point into.
fn click_metrics(ed: &Editor) -> Metrics<'_> {
    Metrics { editor: ed, cell_w: CW, line_h: LH, ascent: LH * 3 / 4 }
}

/// An org buffer with a display equation typeset on line 1: 55 pixels tall
/// with no depth, which in the 20/15 em box [`pane_metrics`] measures in is
/// three rows.
fn typeset(source: &str, height: u32, over: (usize, usize)) -> Editor {
    let mut ed = Editor::new();
    ed.buffer = Buffer::from_str(source);
    ed.buffer.line_numbers = Some(false); // no gutter: a column is a column
    ed.add_image(1, zemacs_core::Image { width: 40, height, depth: 0, rgba: Vec::new() });
    let ov = ed.make_overlay(over.0, over.1);
    ed.apply(zemacs_core::EditorCommand::Overlay(
        zemacs_core::OverlayEdit::Image(ov, Some(1)),
    ));
    ed
}

/// The rows of a real cell list, which is what the draw loop walks.
fn rows_of(cells: &[(char, usize)], cols: usize) -> Vec<(usize, usize)> {
    wrap_rows(&wrap_breaks(cells, cols), cells.len()).collect()
}

// A plausible 1100x760 window at 2x DPI, in the units the popup math uses.
const LH: i32 = 22;

const CW: i32 = 11;

const STATUS: i32 = LH + PAD;

/// The margins the panes here keep: [`PAD`] beside the text and above it.
const RIM: Rim = Rim { foot: STATUS, side: PAD, top: PAD };

/// The strip a pane reserves with the stock settings, its words a row of `LH`.
fn mh() -> i32 {
    modeline_h(LH, 1.0, &Settings::default())
}

/// What a pane keeps with the settings of a config that says nothing.
fn stock() -> Rim {
    Rim::new(&Settings::default(), 1.0, mh())
}

//! What git says about a pane's lines, drawn: the bar beside a changed one, the
//! notch where lines are gone, and who wrote the line the cursor is on.
//!
//! None of it is part of the layout. The bar goes in the [`PAD`] of air left of
//! the text rectangle, which every pane has whether or not it has line numbers,
//! so no column moves and a click still lands where it did. The blame is drawn
//! past the end of a row that has already been laid out, in whatever is left of
//! the pane.

use super::*;
use zemacs_core::{GitHunk, HunkKind};

/// Cells between the end of the line and the blame after it.
const BLAME_GAP: usize = 3;

/// Fewer cells than this and the blame is not drawn: `Ab…` names nobody.
const BLAME_LEAST: usize = 8;

/// What to draw beside the line `[start, end]`, its newline at `end`: the bar's
/// kind, and whether lines are gone from above it (only ever the first line)
/// or from below.
///
/// By offset rather than through [`GitHunk::lines`], which looks lines up in
/// the rope: this is asked once per line drawn, whatever the file holds.
pub(crate) fn marks_on(hunks: &[GitHunk], start: usize, end: usize) -> (Option<HunkKind>, bool, bool) {
    let next = end + 1;
    let (mut bar, mut above, mut below) = (None, false, false);
    let from = hunks.partition_point(|h| h.end < start);
    for h in hunks[from..].iter().take_while(|h| h.start <= next) {
        match h.kind {
            HunkKind::Deleted if h.start == 0 => above |= start == 0,
            HunkKind::Deleted => below |= h.start > start,
            kind if h.start < next && h.end > start => bar = Some(kind),
            _ => {}
        }
    }
    (bar, above, below)
}

/// A face's colour, or `fallback` where the theme has none — except for the three
/// git faces, which have hues of their own to fall back on.
///
/// Fixed because no syntax face is green in every theme, and in several `string`
/// is the blue the other one would be. Mid-tones, so both read on a light ground
/// and on a dark one. `error` is red everywhere. A page (`scene.rs`) asks here
/// too, which is how "Accepted" is green in `leetcode-mode`.
pub(crate) fn face_color(theme: &zemacs_core::Theme, kind: HlKind, fallback: [f32; 3]) -> [f32; 3] {
    match kind {
        HlKind::GitAdded => theme.color(kind, [0.18, 0.63, 0.26]),
        HlKind::GitChanged => theme.color(kind, [0.0, 0.47, 0.83]),
        HlKind::GitRemoved => theme.color(kind, theme.color(HlKind::Error, [0.97, 0.32, 0.29])),
        _ => theme.color(kind, fallback),
    }
}

impl Renderer {
    /// The marks beside one buffer line. `x` is the left edge of the pane's text
    /// rectangle; `y`, `bottom` and `floor` are where the line starts, where it
    /// ends, and where the pane's last row does, which can be sooner.
    pub(crate) fn draw_git_marks(&mut self, editor: &Editor, buf: &Buffer, span: (usize, usize), x: i32, (y, bottom, floor): (i32, i32, i32)) {
        let (bar, above, below) = marks_on(&buf.git.hunks, span.0, span.1);
        let theme = &editor.theme;
        let color = |kind| match kind {
            HunkKind::Added => face_color(theme, HlKind::GitAdded, [0.0; 3]),
            HunkKind::Changed => face_color(theme, HlKind::GitChanged, [0.0; 3]),
            HunkKind::Deleted => face_color(theme, HlKind::GitRemoved, [0.0; 3]),
        };
        let left = x - PAD + 1;
        if let Some(kind) = bar {
            let w = (self.cell_w / 3).clamp(2, PAD / 2);
            self.fill(left, y, w, bottom.min(floor) - y, rgb(color(kind)));
        }
        // A wedge pointing at the gap, wholly inside this line: the next one's
        // stripe would be painted over the half that spilled.
        let gone = rgb(color(HunkKind::Deleted));
        let size = PAD - 2;
        for i in 0..size {
            if above {
                self.fill(left + i, y, 1, size - i, gone);
            }
            if below && bottom <= floor {
                self.fill(left + i, bottom - (size - i), 1, size - i, gone);
            }
        }
    }

    /// A note after a line, the blame or an error's message, `x` being where the
    /// row's text ended and `right` the pane's edge. Cut to fit, and in the pane's
    /// own size whatever the line's is: it is about the line and not part of it.
    pub(crate) fn draw_note(&mut self, editor: &Editor, text: &str, face: HlKind, x: i32, y: i32, right: i32, zoom: u16) {
        let cell = scaled(self.cell_w, zoom).max(1);
        let x = x + BLAME_GAP as i32 * cell;
        let room = ((right - PAD - x) / cell).max(0) as usize;
        if room < BLAME_LEAST {
            return;
        }
        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        let c = rgb(match face {
            HlKind::Comment => editor.theme.color(face, mix(bg, fg, 0.45)),
            // Softer than the mark in the gutter: a sentence of it is a lot of
            // red, and it must not be read before the code it is about.
            _ => mix(bg, face_color(&editor.theme, face, fg), 0.8),
        });
        self.draw_run(&truncate(text, room), x, y, c, Cut::plain(scale_step(zoom)));
    }

    /// A wavy line `w` wide along the bottom of a row that ends at `bottom`.
    ///
    /// Two steps to a wave, in whole pixels: at this size that is what a curve
    /// comes out as, only crisp, and a page of errors is hundreds of them a frame.
    pub(crate) fn draw_wave(&mut self, x: i32, bottom: i32, w: i32, color: Color) {
        let thick = (self.line_h + 12) / 24;
        let thick = thick.max(1);
        let step = thick * 2;
        // From the pane's own pixels, so that two waves side by side join up.
        let mut at = x - x.rem_euclid(step);
        while at < x + w {
            let up = if (at / step) % 2 == 0 { thick } else { 0 };
            let (from, to) = (at.max(x), (at + step).min(x + w));
            self.fill(from, bottom - thick - up, to - from, thick, color);
            at += step;
        }
    }
}

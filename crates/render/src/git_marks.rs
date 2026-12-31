//! What git says about a pane's lines, drawn: the bar beside a changed one, the
//! notch where lines are gone, and who wrote the line the cursor is on.
//!
//! None of it is part of the layout. The bar goes in the air just left of the
//! text, which every pane has whether or not it has line numbers, so no column
//! moves and a click still lands where it did. The blame is drawn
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
    /// The marks beside one buffer line. `x` is where the pane's text starts, past
    /// any line numbers, and `edge` the pane's own; `y`, `bottom` and `floor` are
    /// where the line starts, where it ends, and where the pane's last row does,
    /// which can be sooner.
    pub(crate) fn draw_git_marks(&mut self, editor: &Editor, buf: &Buffer, span: (usize, usize), (edge, x): (i32, i32), (y, bottom, floor): (i32, i32, i32)) {
        let (bar, above, below) = marks_on(&buf.git.hunks, span.0, span.1);
        let theme = &editor.theme;
        let color = |kind| match kind {
            HunkKind::Added => face_color(theme, HlKind::GitAdded, [0.0; 3]),
            HunkKind::Changed => face_color(theme, HlKind::GitChanged, [0.0; 3]),
            HunkKind::Deleted => face_color(theme, HlKind::GitRemoved, [0.0; 3]),
        };
        let w = self.pt(3);
        // Clear of the text by less than itself: it belongs to these lines and
        // not to the numbers. At the window's edge where there is no margin.
        let left = (x - w - self.pt(4)).max(edge);
        if let Some(kind) = bar {
            // One bar down a run of changed lines, with its ends off where the
            // look has any corners off at all.
            let same = |at: Option<usize>| {
                let Some(line) = at.filter(|&l| l < buf.len_lines()) else { return false };
                let from = buf.line_start(line);
                marks_on(&buf.git.hunks, from, from + buf.line_len(line)).0 == Some(kind)
            };
            let line = buf.text.char_to_line(span.0);
            let ends = (!same(line.checked_sub(1)), !same(Some(line + 1)) && bottom <= floor);
            let r = if self.radius() == 0 { 0 } else { w / 2 };
            self.fill_round_ends(left, y, w, bottom.min(floor) - y, r, rgb(color(kind)), ends);
        }
        // A wedge pointing at the gap, wholly inside this line: the next one's
        // stripe would be painted over the half that spilled.
        let gone = rgb(color(HunkKind::Deleted));
        let size = self.pt(5);
        for i in 0..size {
            if above {
                self.fill(left + i, y, 1, size - i, gone);
            }
            if below && bottom <= floor {
                self.fill(left + i, bottom - (size - i), 1, size - i, gone);
            }
        }
    }

    /// The blame, `x` being where the row's text ended and `right` the pane's
    /// edge. Cut to fit, and in the pane's own size whatever the line's is: it
    /// is a note about the line and not part of it.
    pub(crate) fn draw_blame(&mut self, editor: &Editor, text: &str, x: i32, y: i32, right: i32, zoom: u16) {
        let cell = scaled(self.cell_w, zoom).max(1);
        let x = x + BLAME_GAP as i32 * cell;
        let room = ((right - self.pt(8) - x) / cell).max(0) as usize;
        if room < BLAME_LEAST {
            return;
        }
        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        let c = rgb(editor.theme.color(HlKind::Comment, mix(bg, fg, 0.45)));
        self.draw_run(&truncate(text, room), x, y, c, Cut::plain(scale_step(zoom)));
    }
}

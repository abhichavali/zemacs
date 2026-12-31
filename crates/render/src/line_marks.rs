//! What is drawn behind a line because of where you are: the mark on the line
//! with the cursor, the selection, and what a search found.
//!
//! The selection is one shape and not a row of boxes. Every row of it knows the
//! rows above and below, so a corner is rounded where the outline turns, bent the
//! other way where it turns back in, and left alone where it only runs on.

use super::*;
use crate::hit::Walk;
use crate::shapes::{Piece, Quarter};
use zemacs_core::look::{Backdrop, LineStyle as Mark};

/// One row of the text, and the stretches of it that are selected, in pixels
/// from left to right.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Chosen {
    pub y: i32,
    pub h: i32,
    pub spans: Vec<(i32, i32)>,
}

/// A corner of a selected stretch: how it turns, and by how much.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Turn {
    /// The outline runs straight on.
    None,
    Out(i32),
    /// Into the box beside it, which reaches further.
    In(i32),
}

/// How a stretch turns at one end where it meets the row above or below it.
/// `edge` is the end's x, `inside` which way the stretch lies from it.
pub(crate) fn turn(edge: i32, inside: i32, beside: &[(i32, i32)], r: i32) -> Turn {
    // Which stretches of the other row this end stands against.
    let against = beside.iter().find(|s| match inside > 0 {
        true => s.0 <= edge && edge < s.1,
        false => s.0 < edge && edge <= s.1,
    });
    // The curve on the other row's end has to fit in the same step.
    let near = |from: i32| r.min((edge - from).abs() / 2);
    match against {
        Some(s) => match near(if inside > 0 { s.0 } else { s.1 }) {
            0 => Turn::None,
            r => Turn::In(r),
        },
        None => {
            let ends = beside.iter().map(|s| if inside > 0 { s.0 } else { s.1 });
            // Only an end that this row reaches past is a step in this outline.
            let step = ends.filter(|e| (e - edge) * inside > 0).map(near).min();
            match step.unwrap_or(r) {
                0 => Turn::None,
                r => Turn::Out(r),
            }
        }
    }
}

impl Renderer {
    /// Every selected row on screen, for [`Renderer::draw_chosen`]. A walk of its
    /// own before the text is drawn, because a row has to know the one below it;
    /// nothing at all when nothing is selected.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn chosen_rows(
        &self,
        m: Metrics,
        buf: &Buffer,
        win: &Window,
        set: &Settings,
        pane: Area,
        rim: Rim,
        selection: &[(usize, usize)],
    ) -> Vec<Chosen> {
        if selection.is_empty() {
            return Vec::new();
        }
        chosen(m, buf, win, set, pane, rim, selection)
    }

    /// The radius of a selection's corners: small beside a letter, whatever the
    /// look has its panels at.
    pub(crate) fn mark_radius(&self, cell_w: i32, row_h: i32) -> i32 {
        (self.radius() / 2).min(cell_w * 2 / 3).min(row_h / 4)
    }

    /// The part of the selection on the row at `y`.
    pub(crate) fn draw_chosen(&mut self, rows: &[Chosen], y: i32, cell_w: i32, color: Color) {
        let Ok(i) = rows.binary_search_by_key(&y, |r| r.y) else { return };
        let row = &rows[i];
        let r = self.mark_radius(cell_w, row.h);
        // Only a row that touches this one: a picture may stand between them.
        let touching = |j: Option<usize>, y: i32, foot: bool| {
            let row = rows.get(j?)?;
            (if foot { row.y + row.h } else { row.y } == y).then_some(&row.spans[..])
        };
        let above = touching(i.checked_sub(1), row.y, true).unwrap_or(&[]);
        let below = touching(Some(i + 1), row.y + row.h, false).unwrap_or(&[]);
        for &(a, b) in &row.spans {
            let turns = [
                turn(a, 1, above, r),
                turn(b, -1, above, r),
                turn(a, 1, below, r),
                turn(b, -1, below, r),
            ];
            let radii = turns.map(|t| if let Turn::Out(r) = t { r } else { 0 });
            self.fill_corners(Area { x: a, y: row.y, w: b - a, h: row.h }, radii, color);
            let foot = row.y + row.h;
            for (t, which) in turns.into_iter().zip([
                // The bend at our top left is filled by the top *right* of what is
                // outside a disc, and so on round.
                (Quarter::TopRight, true, true),
                (Quarter::TopLeft, false, true),
                (Quarter::BottomRight, true, false),
                (Quarter::BottomLeft, false, false),
            ]) {
                let (Turn::In(r), (quarter, left, top)) = (t, which) else { continue };
                let x = if left { a - r } else { b };
                self.quarter(Piece::Notch(r), quarter, x, if top { row.y } else { foot - r }, color);
            }
        }
    }

    /// What a search found, a block round each piece of it.
    pub(crate) fn draw_hit(&mut self, a: Area, cell_w: i32, color: Color) {
        let r = self.mark_radius(cell_w, a.h);
        let inset = if r > 0 { self.pt(1) } else { 0 };
        self.fill_rounded(a.x, a.y + inset, a.w, a.h - 2 * inset, r, color);
    }

    /// The mark on the line the cursor is on, `y` and `h` being all of its rows.
    /// `doc` is the text rectangle, which in a pane with a measure is a column in
    /// the middle of it.
    pub(crate) fn draw_line_mark(&mut self, editor: &Editor, pane: Area, doc: Area, y: i32, h: i32) {
        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        let ground = editor.theme.color(HlKind::CurrentLine, mix(bg, fg, 0.05));
        let r = self.radius_in(self.pt(2)).min(self.pt(8)).min(h / 3);
        // Clear of the window's edges where it has corners to show, and round the
        // text alone where that is a column with the page either side of it.
        let gap = if r > 0 { self.pt(3) } else { 0 };
        let round = self.pt(10);
        let from = (doc.x - round).max(pane.x + gap);
        let to = (doc.x + doc.w + round).min(pane.x + pane.w - gap);
        let a = Area { x: from, y, w: to - from, h };
        match self.look.line {
            Mark::Fill => {
                // Over a backdrop it is light or shade on whatever is there, or a
                // window lit from below would have a slab of the bare ground
                // lying across it.
                let c = match self.look.backdrop {
                    Backdrop::Plain => rgb(ground),
                    _ => veil(bg, ground),
                };
                let a = if r == 0 { Area { x: pane.x, w: pane.w, ..a } } else { a };
                self.fill_rounded(a.x, a.y, a.w, a.h, r, c);
            }
            Mark::Outline => {
                let line = rgb(mix(ground, fg, 0.20));
                self.ring(a, r, self.pt(1), line);
            }
            Mark::Underline => {
                let line = rgb(mix(ground, fg, 0.26));
                let w = self.pt(1);
                self.fill(a.x, y + h - w, a.w, w, line);
            }
            Mark::Edge => {
                let (w, inset) = (self.pt(3), if r > 0 { self.pt(2) } else { 0 });
                let c = rgb(accent(editor));
                self.fill_rounded(pane.x + if r > 0 { self.pt(1) } else { 0 }, y + inset, w, h - 2 * inset, w / 2 * i32::from(r > 0), c);
            }
        }
    }
}

/// What to lay over `from` to get `to`, as faint as it can be: the furthest colour
/// that way, and as much of it as it takes.
pub(crate) fn veil(from: [f32; 3], to: [f32; 3]) -> Color {
    let room = |i: usize| {
        let d = to[i] - from[i];
        match d {
            d if d > 0.0 => (1.0 - from[i]) / d,
            d if d < 0.0 => from[i] / -d,
            _ => f32::INFINITY,
        }
    };
    let far = (0..3).map(room).fold(f32::INFINITY, f32::min);
    if !far.is_finite() {
        return rgba(to, 0);
    }
    let far = far.max(1.0);
    rgba(mix(from, to, far), (255.0 / far).round() as u8)
}

/// The pure half of [`Renderer::chosen_rows`].
pub(crate) fn chosen(
    m: Metrics,
    buf: &Buffer,
    win: &Window,
    set: &Settings,
    pane: Area,
    rim: Rim,
    selection: &[(usize, usize)],
) -> Vec<Chosen> {
    let walk = Walk::new(m, buf, win, set, pane, rim);
    let (text, hidden, px) = (walk.text, walk.hidden as i32, walk.px);
    let mut rows: Vec<Chosen> = Vec::new();
    let mut seen: Option<(usize, usize)> = None;
    for d in walk {
        let (start, len) = (buf.line_start(d.line), buf.line_len(d.line));
        let end = start + len;
        seen = Some((seen.map_or(start, |s| s.0), end));
        let Laid { b, cells, breaks, .. } = &d.laid;
        // As ranges of display cells. `end + 1` is the newline, kept as one
        // trailing cell so that a selection of whole lines visibly has the break
        // in it, and an empty line in the middle of one is not a gap.
        let picked: Vec<(usize, usize)> = selection
            .iter()
            .filter(|&&(s, e)| e > start && s <= end)
            .map(|&(s, e)| {
                let to = e.min(end + 1) - start;
                let last = if to > len { cells.len() + 1 } else { visual_col(cells, to) };
                (visual_col(cells, s.max(start) - start), last)
            })
            .collect();
        if picked.is_empty() {
            continue;
        }
        let h = b.tall as i32 * m.line_h;
        for (r, (rs, _)) in wrap_rows(breaks, cells.len()).enumerate() {
            let y = text.y + (d.row as i32 - hidden + (d.laid.head + r * b.tall) as i32) * m.line_h - px;
            let x0 = text.x + b.indent + d.laid.shift(r);
            // As far as the row goes and not only as far as its text does: a row
            // that word wrap ended early is selected to the margin.
            let mut spans: Vec<(i32, i32)> = picked
                .iter()
                .filter_map(|&s| row_span(s, rs, rs + d.laid.cols(r)))
                .map(|(from, to)| (x0 + d.laid.x(rs, from), x0 + d.laid.x(rs, to)))
                .collect();
            spans.sort_unstable();
            // Two that touch are one, or there would be a seam between them.
            spans.dedup_by(|b, a| {
                let joined = b.0 <= a.1;
                if joined {
                    a.1 = a.1.max(b.1);
                }
                joined
            });
            if !spans.is_empty() {
                rows.push(Chosen { y, h, spans });
            }
        }
    }
    // A selection that goes on past the edge of the window has no corners there:
    // the row that is not drawn is taken for one like the row that is.
    if let Some((first, last)) = seen {
        let on = |row: &Chosen, y: i32| Chosen { y, ..row.clone() };
        if selection.iter().any(|s| s.0 < first) {
            if let Some(row) = rows.first().filter(|r| r.y <= text.y).map(|r| on(r, r.y - r.h)) {
                rows.insert(0, row);
            }
        }
        if selection.iter().any(|s| s.1 > last + 1) {
            if let Some(row) = rows.last().map(|r| on(r, r.y + r.h)) {
                rows.push(row);
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_veil_over_the_ground_is_the_colour_it_stands_for_and_lets_the_rest_show() {
        for (from, to) in [
            ([0.04, 0.035, 0.07], [0.09, 0.08, 0.14]),
            ([1.0, 1.0, 1.0], [0.96, 0.97, 0.98]),
            ([0.99, 0.96, 0.89], [0.93, 0.91, 0.84]),
        ] {
            let c = veil(from, to);
            assert!(c.a < 60, "{c:?}");
            let over = |v: f32, c: u8, a: u8| v + (f32::from(c) / 255.0 - v) * f32::from(a) / 255.0;
            for (i, ch) in [c.r, c.g, c.b].into_iter().enumerate() {
                assert!((over(from[i], ch, c.a) - to[i]).abs() < 1.6 / 255.0, "{from:?} to {to:?} by {c:?}");
            }
        }
        assert_eq!(veil([0.5; 3], [0.5; 3]).a, 0);
    }

    #[test]
    fn a_selection_turns_out_where_it_ends_in_where_it_widens_and_not_at_all_where_it_runs_on() {
        let r = 6;
        // The left ends of a row under others that start at, before and after it.
        assert_eq!(turn(100, 1, &[(100, 300)], r), Turn::None);
        assert_eq!(turn(100, 1, &[(40, 300)], r), Turn::In(6));
        assert_eq!(turn(100, 1, &[(200, 300)], r), Turn::Out(6));
        assert_eq!(turn(100, 1, &[], r), Turn::Out(6), "the first row");
        // And the right ones, the same the other way round.
        assert_eq!(turn(300, -1, &[(100, 300)], r), Turn::None);
        assert_eq!(turn(300, -1, &[(100, 340)], r), Turn::In(6));
        assert_eq!(turn(300, -1, &[(100, 200)], r), Turn::Out(6));
        // A step of eight pixels has two curves in it, and so has room for four each.
        assert_eq!(turn(100, 1, &[(92, 300)], r), Turn::In(4));
        assert_eq!(turn(92, 1, &[(100, 300)], r), Turn::Out(4));
        // Rows that do not meet at all, as the first two of a selection that starts
        // near the end of a line.
        assert_eq!(turn(10, 1, &[(200, 300)], r), Turn::Out(6));
        assert_eq!(turn(50, -1, &[(200, 300)], r), Turn::Out(6));
    }
}

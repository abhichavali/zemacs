//! Where everything on a sheet is: the lines of a page that says how its lines are
//! drawn (`zemacs_core::page`), each cut into the pieces its cells are, with their
//! places in pixels, and which character a pixel is.
//!
//! Core says how high a line is, since scrolling counts that. What is *along* it is
//! only known here: a name in the editor's own face is as wide as the font says. So
//! the drawing (`page.rs`) and the mouse both ask [`Renderer::place`], and neither
//! has a second opinion about where a letter went.

use super::*;
use crate::scroll_bar::Extent;
use zemacs_core::page::{CellLook, Shape, Trim};
use zemacs_core::rows::{rows_back, sheet_text};
use zemacs_core::{unit, RowLook};

/// A run of a line's cells that is set in one way.
pub(crate) struct CellRun<'a> {
    /// The visual row it is on, which is the first unless the line wraps.
    pub row: usize,
    /// Its cells, and those of them that are drawn: fewer, when it was cut.
    pub from: usize,
    pub to: usize,
    pub shown: (usize, usize),
    pub trim: Option<Trim>,
    /// The box it has, from the left of the line's text, and where in it the letters
    /// start. Nothing wide is not drawn.
    pub x: i32,
    pub w: i32,
    pub tx: i32,
    /// How the editor's own words in it are set; `None` is the coding font.
    pub ui: Option<Ui>,
    pub look: Option<&'a CellLook>,
    pub icon: Option<&'a std::sync::Arc<str>>,
    /// Counted from the end and not from what is before it.
    right: bool,
}

impl CellRun<'_> {
    pub(crate) fn shape(&self) -> Shape {
        self.look.map_or(Shape::None, |l| l.shape)
    }
}

/// One line of a sheet, laid out.
pub(crate) struct Placed<'a> {
    pub line: usize,
    pub look: RowLook,
    pub laid: Laid<'a>,
    pub runs: Vec<OverlayRun<'a>>,
    pub pieces: Vec<CellRun<'a>>,
    /// Its three heights: the air, one visual row of it, the air.
    pub above: i32,
    pub tall: i32,
    pub below: i32,
    /// Where its text starts, from the left of the page, and the room it has.
    pub x: i32,
    pub w: i32,
}

impl Placed<'_> {
    /// All of it, the air included.
    pub(crate) fn height(&self) -> i32 {
        self.above + self.body() + self.below
    }

    pub(crate) fn body(&self) -> i32 {
        self.tall * self.laid.breaks.len() as i32
    }
}

/// What the pointer is over on a sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageHit {
    pub window: zemacs_core::frame::WindowId,
    pub line: usize,
    /// Where a click puts the cursor.
    pub at: usize,
    /// What the cell there does when it is clicked.
    pub click: Option<std::sync::Arc<str>>,
}

/// The letters of `cells`, without the blank that a wide one has for its second.
pub(crate) fn letters(cells: &[(char, usize)]) -> String {
    let mut out = String::with_capacity(cells.len());
    let mut skip = 0;
    for &(c, _) in cells {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        out.push(c);
        skip = char_cells(c).saturating_sub(1);
    }
    out
}

impl Renderer {
    /// The step of the chrome's sizes nearest `pct` in a window zoomed to `zoom`.
    pub(crate) fn ui_step(pct: u16, zoom: u16) -> i32 {
        let want = i32::from(pct) * i32::from(zoom) / 100;
        *UI_STEPS.iter().min_by_key(|s| (*s - want).abs()).expect("there are steps")
    }

    /// How high the ground of a shape round `ui` is.
    pub(crate) fn shape_h(&self, ui: Option<Ui>, line_h: i32) -> i32 {
        ui.map_or(line_h * 9 / 10, |ui| self.ui_h(ui) + self.pt(2))
    }

    /// How wide cells `a..b` are as `ui` sets them.
    fn cells_w(&self, cells: &[(char, usize)], ui: Option<Ui>, cw: i32) -> i32 {
        match ui {
            None => cells.len() as i32 * cw,
            Some(ui) => self.ui_w(&letters(cells), ui),
        }
    }

    /// As many of `cells` as fit in `w` with an ellipsis, from the end `trim` keeps.
    fn trimmed(&self, cells: &[(char, usize)], ui: Option<Ui>, cw: i32, w: i32, trim: Trim) -> (usize, usize) {
        let all = cells.len();
        let take = |n: usize| match trim {
            Trim::Back => (0, n),
            Trim::Front => (all - n, all),
        };
        let dots = self.cells_w(&[('…', 0)], ui, cw);
        // By halving, as every measure of a word is a walk along it.
        let (mut lo, mut hi) = (0, all);
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let (a, b) = take(mid);
            if self.cells_w(&cells[a..b], ui, cw) + dots <= w { lo = mid } else { hi = mid - 1 }
        }
        take(lo)
    }

    /// Line `line` of the sheet `buf`, in a page `page_w` wide. `None` when it is
    /// not drawn.
    pub(crate) fn place<'a>(&self, m: Metrics<'a>, buf: &'a Buffer, line: usize, page_w: i32, zoom: u16) -> Option<Placed<'a>> {
        let laid = lay_out(m, buf, line, page_w, false, m.editor.settings.tab_width)?;
        let look = buf.row_look(line).unwrap_or_default();
        let (start, end) = (buf.line_start(line), buf.line_end(line));
        let runs = overlays_for_line(buf.overlays_on(start, end), start, end);
        let (x, w) = sheet_text(&look, page_w, m.cell_w);
        let (above, tall, below) = look.px(m.line_h);
        let mut pieces = Vec::new();
        for r in 0..laid.breaks.len() {
            let (from, to) = wrap_row_range(&laid.breaks, r, laid.cells.len());
            let hang = if r > 0 { laid.hang as i32 * m.cell_w } else { 0 };
            self.pieces(&laid.cells, (r, from, to), &runs, m.cell_w, hang, zoom, &mut pieces);
        }
        if laid.breaks.len() == 1 {
            self.settle_row(&laid.cells, &mut pieces, w, m.cell_w);
        }
        Some(Placed { line, look, laid, runs, pieces, above: above as i32, tall: tall as i32, below: below as i32, x, w })
    }

    /// Cut a visual row where one way of setting it ends and the next begins, each
    /// at the width it would like, one after the other.
    #[allow(clippy::too_many_arguments)]
    fn pieces<'a>(
        &self,
        cells: &[(char, usize)],
        (row, from, to): (usize, usize, usize),
        runs: &[OverlayRun<'a>],
        cw: i32,
        hang: i32,
        zoom: u16,
        out: &mut Vec<CellRun<'a>>,
    ) {
        let set = |src: usize| {
            runs.iter().rev().find(|&&(s, e, o)| s <= src && src < e && (o.cell.is_some() || o.icon.is_some()))
        };
        let (mut at, mut x) = (from, hang);
        while at < to {
            let over = set(cells[at].1);
            let same = |i: usize| match (over, set(cells[i].1)) {
                (None, None) => true,
                (Some(a), Some(b)) => std::ptr::eq(a.2, b.2),
                _ => false,
            };
            let end = (at + 1..to).find(|&i| !same(i)).unwrap_or(to);
            let look = over.and_then(|r| r.2.cell.as_deref());
            let ui = look.filter(|l| l.ui > 0).map(|l| {
                let (bold, italic) = overlay_emphasis(runs, cells[at].1, FaceStyle::default());
                Ui { pct: Self::ui_step(l.ui, zoom), bold, italic }
            });
            let icon = over.and_then(|r| r.2.icon.as_ref());
            // What is behind the letters goes out into the blanks beside them, so that a
            // name on a block is in line with the ones that are on none.
            let w = if icon.is_some() { (end - at) as i32 * cw } else { self.cells_w(&cells[at..end], ui, cw) };
            let mut piece = CellRun {
                row,
                from: at,
                to: end,
                shown: (at, end),
                trim: None,
                x,
                w,
                tx: x,
                ui,
                look,
                icon,
                right: look.is_some_and(|l| l.right > 0),
            };
            if let Some(l) = look.filter(|l| l.wide > 0) {
                let room = i32::from(l.wide) * cw;
                if w > room {
                    self.trim(cells, &mut piece, room, cw, Trim::Back);
                }
                let free = room - piece.w;
                let by = match l.place {
                    None => 0,
                    Some(Align::Center) => free / 2,
                    Some(Align::Right) => free,
                };
                // Of a shape it is the ground that is put there, and of bare text
                // the column that is as wide as it says.
                piece.tx += by;
                piece.w = room;
            }
            x += piece.w;
            at = end;
            out.push(piece);
        }
    }

    /// Make `piece` no wider than `room`, or nothing when not a letter would be left.
    fn trim(&self, cells: &[(char, usize)], piece: &mut CellRun, room: i32, cw: i32, trim: Trim) {
        let (a, b) = match piece.icon {
            Some(_) => (0, 0),
            None => self.trimmed(&cells[piece.from..piece.to], piece.ui, cw, room, trim),
        };
        if a == b {
            piece.w = 0;
            piece.shown = (piece.from, piece.from);
            return;
        }
        piece.shown = (piece.from + a, piece.from + b);
        piece.trim = Some(trim);
        let dots = self.cells_w(&[('…', 0)], piece.ui, cw);
        piece.w = self.cells_w(&cells[piece.shown.0..piece.shown.1], piece.ui, cw) + dots;
        piece.tx = piece.x;
    }

    /// Fit a row in `w`: what stands at the right edge goes there, or goes, and what
    /// is on the left is cut where it said it may be.
    fn settle_row(&self, cells: &[(char, usize)], pieces: &mut [CellRun], w: i32, cw: i32) {
        let gap = 2 * cw;
        let least = |p: &CellRun| match p.look.and_then(|l| l.cut) {
            Some(Trim::Front) => 0,
            Some(Trim::Back) => p.w.min(10 * cw),
            None if p.look.is_none() => p.w.min(24 * cw),
            None => p.w,
        };
        let left: i32 = pieces.iter().filter(|p| !p.right).map(|p| p.w).sum();
        // The left is not asked to go below its least, nor below half of the row when
        // it has that much to say.
        let need = pieces.iter().filter(|p| !p.right).map(least).sum::<i32>().max(left.min(w / 2));
        let rank = |p: &CellRun| p.look.map_or(0, |l| l.right);
        let right: Vec<_> = pieces.iter().filter(|p| p.right).map(|p| (rank(p), p.w, p.look.is_some_and(|l| l.wide > 0))).collect();
        let out = least_kept(&right, need, gap, w);
        pieces.iter_mut().filter(|p| p.right && rank(p) < out).for_each(|p| (p.w, p.shown) = (0, (p.from, p.from)));
        let taken = pieces.iter().filter(|p| p.right).map(|p| p.w).sum::<i32>();
        let room = w - if taken > 0 { taken + gap } else { 0 };

        let mut over = left - room;
        for end in [Trim::Front, Trim::Back] {
            for p in pieces.iter_mut().filter(|p| !p.right && p.look.is_some_and(|l| l.cut == Some(end))) {
                if over > 0 {
                    let was = p.w;
                    self.trim(cells, p, (was - over).max(least(p)), cw, end);
                    over -= was - p.w;
                }
            }
        }
        let (mut x, mut edge) = (0, w - taken);
        // Of a row of buttons the ones that fit, each with all of its label. A word that
        // may be cut is no button, though a click on it does something.
        let ends = |pieces: &[CellRun], i: usize| -> i32 {
            let click = pieces[i].look.filter(|l| l.cut.is_none()).and_then(|l| l.click.as_ref());
            let of = pieces[i..].iter().take_while(|p| p.look.and_then(|l| l.click.as_ref()) == click);
            if click.is_some() { of.map(|p| p.w).sum() } else { 0 }
        };
        for i in 0..pieces.len() {
            if !pieces[i].right && x + ends(pieces, i) > room {
                x = room;
            }
            let p = &mut pieces[i];
            let to = if p.right { edge } else { x };
            (p.tx, p.x) = (p.tx - p.x + to, to);
            if !p.right && p.w > 0 && x + p.w > room {
                self.trim(cells, p, (room - x).max(0), cw, Trim::Back);
                // Nothing after it: what did not fit is all one thing.
                x = room;
            }
            if p.right { edge += p.w } else { x += p.w }
        }
    }

    /// Where cell `cell` of `placed` starts: the visual row it is on, and the pixels
    /// from the left of the line's text. The end of the line, for one past the last.
    pub(crate) fn cell_x(&self, placed: &Placed, cell: usize, cw: i32) -> (usize, i32) {
        let cells = &placed.laid.cells;
        let Some(p) = placed.pieces.iter().find(|p| (p.from..p.to).contains(&cell)) else {
            let end = placed.pieces.iter().rev().find(|p| p.w > 0);
            return end.map_or((0, 0), |p| (p.row, p.tx + self.shown_w(cells, p, p.to, cw)));
        };
        (p.row, p.tx + self.shown_w(cells, p, cell, cw))
    }

    /// How far into the letters of `p` its cell `cell` is.
    pub(crate) fn shown_w(&self, cells: &[(char, usize)], p: &CellRun, cell: usize, cw: i32) -> i32 {
        if p.w == 0 {
            return 0;
        }
        if p.icon.is_some() {
            return (cell - p.from) as i32 * cw;
        }
        let dots = || self.cells_w(&[('…', 0)], p.ui, cw);
        let front = if p.trim == Some(Trim::Front) { dots() } else { 0 };
        if cell < p.shown.0 {
            return 0;
        }
        let upto = cell.min(p.shown.1);
        let end = if p.trim == Some(Trim::Back) && cell >= p.to { dots() } else { 0 };
        front + self.cells_w(&cells[p.shown.0..upto], p.ui, cw) + end
    }

    /// The cell of visual row `row` that is `x` pixels from the left of the text,
    /// and the piece it is in. Past the last one there is, in the empty end of a row,
    /// the piece is `None`.
    pub(crate) fn cell_under<'p, 'a>(
        &self,
        placed: &'p Placed<'a>,
        row: usize,
        x: i32,
        cw: i32,
    ) -> (usize, Option<&'p CellRun<'a>>) {
        let cells = &placed.laid.cells;
        let on = placed.pieces.iter().filter(|p| p.row == row && p.w > 0);
        if let Some(p) = on.clone().find(|p| (p.x..p.x + p.w).contains(&x)) {
            let (a, b) = p.shown;
            let hit = (a..b).find(|&i| p.tx + self.shown_w(cells, p, i + 1, cw) > x);
            return (hit.unwrap_or(b.max(a + 1) - 1), Some(p));
        }
        // Between the two ends of a row, or beyond both of them.
        let before = on.filter(|p| p.x <= x).last();
        (before.map_or(0, |p| if p.to >= cells.len() { cells.len() } else { p.to - 1 }), None)
    }

    // --- the mouse ----------------------------------------------------------

    /// The lines of a sheet in a pane, each with the pixel its air starts at.
    pub(crate) fn sheet_rows<'a>(
        &self,
        m: Metrics<'a>,
        buf: &'a Buffer,
        win: &Window,
        doc: Area,
    ) -> Vec<(i32, Placed<'a>)> {
        let zoom = win.zoom.max(100);
        let mut out: Vec<(i32, Placed)> = Vec::new();
        let (mut line, mut y) = (win.view.scroll, doc.y);
        while y < doc.y + doc.h && line < buf.len_lines() {
            if let Some(placed) = self.place(m, buf, line, doc.w, zoom) {
                if out.is_empty() && line == win.view.scroll {
                    y -= (win.view.scroll_row as i32).min(placed.height() - 1);
                }
                let h = placed.height();
                out.push((y, placed));
                y += h;
            }
            line += 1;
        }
        out
    }

    /// What of a sheet is under the pointer: `None` over anything that is none.
    pub fn page_hit(&self, editor: &Editor, frame_index: usize, x: i32, y: i32) -> Option<PageHit> {
        let frame = editor.frames.get(frame_index)?;
        let p = frame.pane_at(area_rect(area_of(self.content_area())), x, y)?;
        let win = frame.window(p.window)?;
        let buf = editor.buffer_by_id(win.buffer).filter(|b| b.is_sheet() && b.scene.is_none())?;
        let zoom = win.zoom.max(100);
        let m = Metrics {
            editor,
            cell_w: scaled(self.cell_w, zoom),
            line_h: scaled(self.line_h, zoom),
            ascent: self.ascent,
        };
        let doc = doc_rect(area_of(p.rect), self.rim(&editor.settings), measure_px(buf, &editor.settings, m.cell_w));
        if y >= doc.y + doc.h {
            return None;
        }
        let rows = self.sheet_rows(m, buf, win, doc);
        // Above the first line is the first line, and under the last is its end.
        let last = rows.len().checked_sub(1)?;
        let i = rows.iter().position(|(top, d)| y < top + d.height()).unwrap_or(last);
        let (top, d) = &rows[i];
        let below = y >= top + d.height();
        let row = ((y - top - d.above).max(0) / d.tall.max(1)).min(d.laid.breaks.len() as i32 - 1) as usize;
        let (cell, piece) = self.cell_under(d, row, x - doc.x - d.x, m.cell_w);
        let start = buf.line_start(d.line);
        let exact = start + d.laid.cells.get(cell).map_or(buf.line_len(d.line), |c| c.1);
        // On a line that is a thing and not a text, a click is on the thing. One in
        // the coding font throughout is a text.
        let code = d.pieces.iter().all(|p| p.ui.is_none() && p.icon.is_none());
        Some(PageHit {
            window: p.window,
            line: d.line,
            at: if code { exact } else { buf.row_start(d.line) },
            click: piece.filter(|_| !below).and_then(|p| p.look?.click.clone()),
        })
    }

    /// [`Renderer::lines_on_screen`] of a sheet.
    pub(crate) fn sheet_lines(&self, m: Metrics, buf: &Buffer, win: &Window, doc: Area) -> Vec<LineOnScreen> {
        let rows = self.sheet_rows(m, buf, win, doc);
        rows.iter()
            .filter_map(|(y, d)| {
                let (from, to) = (y + d.above, y + d.above + d.body());
                let (top, bottom) = (from.max(doc.y), to.min(doc.y + doc.h));
                let x = |cell: usize| doc.x + d.x + self.cell_x(d, cell, m.cell_w).1;
                let home = buf.row_start(d.line) - buf.line_start(d.line);
                let left = d.pieces.iter().filter(|p| !p.right && p.w > 0).map(|p| p.x + p.w).max().unwrap_or(0);
                (bottom > top).then(|| LineOnScreen {
                    line: d.line,
                    band: zemacs_core::Rect::new(doc.x, top, doc.w, bottom - top),
                    end: doc.x + d.x + left,
                    home: x(d.laid.cells.iter().position(|c| c.1 >= home).unwrap_or(0)),
                })
            })
            .collect()
    }
}

/// How many rows of the view a pane has room for: lines of the text, or pixels.
pub(crate) fn doc_rows(pane: Area, rim: Rim, buf: &Buffer, line_h: i32) -> usize {
    doc_lines(pane, rim, unit(buf, line_h))
}

/// How much of a sheet of which `at` lines are above the window is in it, for its
/// scroll bar, the window having room for `shown` rows of the view. In lines, as of a
/// text, and the last of them that can be at the top is found from the end: a window
/// full of titles has fewer in it than one of code.
pub(crate) fn sheet_extent(buf: &Buffer, at: f32, shown: usize, rows_of: impl Fn(usize) -> usize) -> Option<Extent> {
    let last = buf.last_line();
    let (line, row) = rows_back(&rows_of, (last, rows_of(last).max(1) - 1), shown.max(1) - 1);
    let most = (line as f32 + row as f32 / rows_of(line).max(1) as f32).max(at);
    (most > 0.0).then_some(Extent { at, most, shown: (last + 1) as f32 - most })
}

/// Which of the cells at the right edge of a row `w` wide there is room for beside
/// `need` of what is on its left: those whose rank is this or more. Each of `right` is its
/// rank, its width and whether it is one of a column.
///
/// A column is measured against half of the row and not against what this row happens to
/// say. It is there on every row of a page or on none: an author on the one commit whose
/// subject is short is not a column.
fn least_kept(right: &[(u8, i32, bool)], need: i32, gap: i32, w: i32) -> u8 {
    let mut ranks: Vec<u8> = right.iter().map(|r| r.0).collect();
    ranks.sort_unstable();
    ranks.dedup();
    let fits = |&rank: &u8| {
        let kept = || right.iter().filter(move |r| r.0 >= rank);
        let need = if kept().any(|r| r.0 == rank && r.2) { need.max(w / 2) } else { need };
        need + gap + kept().map(|r| r.1).sum::<i32>() <= w
    };
    ranks.into_iter().find(fits).unwrap_or(u8::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Who and when on a log's line, in pixels of a letter: 18 and 10 wide.
    #[test]
    fn a_column_is_on_every_row_of_a_page_or_on_none() {
        let margin = [(5, 20, true), (9, 12, true)];
        let kept = |w: i32| [10, 30, w / 2].map(|need| least_kept(&margin, need, 2, w));
        assert_eq!(kept(100), [5; 3], "who and when");
        assert_eq!(kept(60), [9; 3], "only when, and not who on the row that says little");
        // What is no column has the room the row leaves it: the path beside a short title.
        assert_eq!([7, 30].map(|need| least_kept(&[(1, 27, false)], need, 2, 52)), [1, u8::MAX]);
        assert_eq!(least_kept(&[], 10, 2, 60), u8::MAX);
    }

    #[test]
    fn a_thumb_is_as_long_as_what_the_last_window_of_a_sheet_holds() {
        let text = |n: usize| {
            let mut ed = Editor::new();
            ed.load(&vec!["x"; n].join("\n"), None, None);
            ed.buffer
        };
        // Ten rows of 100 pixels and then ten of 20, in a window of 300: the last ten
        // and one more.
        let rows = |l: usize| if l < 10 { 100 } else { 20 };
        let extent = sheet_extent(&text(20), 0.0, 300, rows).unwrap();
        assert!((extent.most - 9.0).abs() < 0.02 && (extent.shown - 11.0).abs() < 0.02, "{extent:?}");
        // The end of the track is the end of the page, part of a line and all.
        let end = sheet_extent(&text(20), 8.5, 350, rows).unwrap();
        assert!((end.most - 8.5).abs() < 0.02, "{end:?}");
        assert_eq!(sheet_extent(&text(3), 0.0, 300, rows), None, "all of it is in the window");
    }
}

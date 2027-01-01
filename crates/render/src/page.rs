//! A sheet drawn: a page whose lines say how they are drawn, as magit's do, with
//! its bands, blocks and buttons, its graph, and one highlight that goes from row to row
//! where a text has a block cursor.
//!
//! In a file of its own and not in `document.rs` because hardly a line of the two
//! is the same. A text is a grid, and there a character's place is arithmetic. Here
//! it is what [`Renderer::place`] (`sheet.rs`) says, and what is drawn is things:
//! the grounds of the cards first, then of the rows, then where you are, then the
//! words. The keys, the search and the selection are the text's own all the same.
//!
//! How the words of each kind of row and cell are set is not said here but in
//! `crates/core/src/page_style.rs`. What is *behind* them is painted in [`Paint`], by
//! one function to a shape.

use super::*;
use crate::line_marks::{veil, Chosen};
use std::cell::RefCell;
use zemacs_core::look::LineStyle as Mark;
use zemacs_core::page::{Ink, Shape, Trim};
use zemacs_core::rows::{line_rows, rows_between, SHEET_PAD};

/// The bar down the edge of the part of a page the cursor is in, in points.
const PART_BAR: i32 = 3;
/// How far a highlight with round corners stays from the edge of the window.
const ROW_GAP: i32 = 4;
/// The least contrast of words with what they are on: of what is read, and of code on a
/// band, and of what is only looked for.
const READ: f32 = 4.5;
const SEEN: f32 = 3.0;
/// A graph's lines, and the dot that is a commit.
const GRAPH_W: f32 = 1.6;
const GRAPH_DOT: i32 = 7;

/// Where a window's highlight was last, to know how far it has to go. Counted from
/// where it began and not from the top of the page, whose height nobody knows
/// without counting every line of it.
#[derive(Clone, Copy)]
pub(crate) struct Glide {
    buffer: BufferId,
    key: i64,
    line: usize,
    far: f32,
}

/// What a page is painted in, looked up once a frame. All of it is the theme's, by way
/// of the names the panels and the pages made of boxes use: see [`Tones`].
struct Paint {
    bg: [f32; 3],
    fg: [f32; 3],
    quiet: [f32; 3],
    faint: [f32; 3],
    accent: [f32; 3],
    /// The ground of a card, of the name over it, and a line between two things.
    raised: [f32; 3],
    bar: [f32; 3],
    line: [f32; 3],
    /// The row the cursor is on, as a veil, since a line of a diff has a ground that
    /// has to be seen through it; and the one the pointer is on.
    chosen: Color,
    hover: Color,
    active: bool,
}

impl Paint {
    fn of(editor: &Editor, active: bool) -> Paint {
        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        let chosen = chosen_ground(editor, bg);
        Paint {
            bg,
            fg,
            quiet: quiet(editor, bg),
            faint: faint(editor, bg),
            accent: accent(editor),
            raised: mix(bg, popup_bg(editor, 0.0), 0.55),
            bar: modeline_bg(editor, true),
            line: divider_shade(editor),
            chosen: veil(bg, if active { chosen } else { mix(bg, chosen, 0.5) }),
            hover: Color { a: (255.0 * HOVER) as u8, ..rgb(fg) },
            active,
        }
    }

    /// What is laid over a row to say that the cursor is on it. A line that came or went
    /// is lit in its own colour: the theme's for a selection would turn a red line
    /// purple, and which of the two it is has to be seen on the very line you stage.
    fn lit(&self, editor: &Editor, look: &zemacs_core::RowLook) -> Color {
        let more = match look.ground {
            Some(HlKind::DiffAdded) => HlKind::DiffAddedWord,
            Some(HlKind::DiffRemoved) => HlKind::DiffRemovedWord,
            _ => return self.chosen,
        };
        let c = rgb(crate::git_marks::face_color(&editor.theme, more, self.fg));
        // Short of the colour of a word that differs, which is still to stand out on it.
        Color { a: if self.active { 150 } else { 75 }, ..c }
    }

    /// The colour of words that are as loud as `ink`, and `own` where they have one.
    fn word(&self, own: Option<[f32; 3]>, ink: Ink) -> [f32; 3] {
        own.unwrap_or(match ink {
            Ink::Full => self.fg,
            Ink::Quiet => self.quiet,
            Ink::Faint => self.faint,
        })
    }
}

/// `c` with `veil` laid over it.
fn under(c: [f32; 3], veil: Color) -> [f32; 3] {
    mix(c, [veil.r, veil.g, veil.b].map(|v| f32::from(v) / 255.0), f32::from(veil.a) / 255.0)
}

/// Colours made readable on the ground of one row, each worked out once: a row of code
/// asks a hundred times about five of them.
struct Readable {
    ground: [f32; 3],
    seen: Vec<([f32; 3], f32, [f32; 3])>,
}

impl Readable {
    fn of(&mut self, c: [f32; 3], least: f32) -> [f32; 3] {
        if let Some(s) = self.seen.iter().find(|s| s.0 == c && s.1 == least) {
            return s.2;
        }
        let out = legible(c, self.ground, least);
        self.seen.push((c, least, out));
        out
    }
}

impl Renderer {
    /// [`Renderer::draw_document`] for a buffer that is a sheet.
    pub(crate) fn draw_things(&mut self, editor: &Editor, buf: &Buffer, win: &Window, pane: Area, rim: Rim, active: bool) {
        let set = &editor.settings;
        let zoom = win.zoom.max(100);
        let m = Metrics {
            editor,
            cell_w: scaled(self.cell_w, zoom),
            line_h: scaled(self.line_h, zoom),
            ascent: self.ascent,
        };
        let doc = doc_rect(pane, rim, measure_px(buf, set, m.cell_w));
        let rows = self.sheet_rows(m, buf, win, doc);
        let Some(last) = rows.last().map(|r| r.1.line) else { return };
        if active {
            self.begin_page();
        }
        self.within(Area { x: pane.x, y: doc.y, w: pane.w, h: doc.h }, |r| r.draw_rows(editor, buf, win, m, &rows, last, (pane, doc), active));
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_rows(
        &mut self,
        editor: &Editor,
        buf: &Buffer,
        win: &Window,
        m: Metrics,
        rows: &[(i32, Placed)],
        last: usize,
        (pane, doc): (Area, Area),
        active: bool,
    ) {
        let (zoom, paint) = (win.zoom.max(100), Paint::of(editor, active));
        let (cur_line, _) = line_col(buf, win.cursor);
        let selection = if active { editor.selection_ranges() } else { Vec::new() };
        let chosen = self.chosen_on(buf, rows, (pane, doc), m.cell_w, &selection);
        let hits = editor.search_hits(buf, win.view.scroll, last + 1);
        let covered = self.scenes.covered || editor.context_menu.is_some();
        let pointer = self.pointer.filter(|&(x, y)| {
            !covered && (doc.x..doc.x + doc.w).contains(&x) && (doc.y..doc.y + doc.h).contains(&y)
        });

        self.draw_cards(editor, buf, rows, doc, &paint);
        for (y, d) in rows {
            self.draw_line_ground(editor, buf, *y, d, (pane, doc), &paint);
        }
        for (y, d) in rows {
            let over = pointer.is_some_and(|(_, py)| (y + d.above..y + d.above + d.body()).contains(&py));
            if over && !d.look.wrap && buf.row_key(d.line) != 0 && d.line != cur_line {
                let alpha = self.entrance(Moving::Hover("page-row", d.line as u64));
                let a = (f32::from(paint.hover.a) * alpha.clamp(0.0, 1.0)) as u8;
                self.row_ground(y + d.above, d.body(), self.row_edge(d, pane, doc), Color { a, ..paint.hover });
            }
        }
        if selection.is_empty() {
            self.draw_current(editor, buf, win, rows, cur_line, (pane, doc), active, &paint);
        }
        // Everything of the part the cursor is in is marked down its edge, and
        // over the highlight, which would wash a piece of it out.
        let part = rows.iter().find(|r| r.1.line == cur_line).map(|r| (r.1.look.card, r.1.look.part)).filter(|p| p.1 != 0);
        if let Some(part) = part.filter(|_| active && selection.is_empty()) {
            let of: Vec<_> = rows.iter().filter(|r| (r.1.look.card, r.1.look.part) == part).collect();
            if let (Some((top, a)), Some((bottom, b))) = (of.first(), of.last()) {
                let (y0, y1) = (top + a.above, bottom + b.above + b.body());
                // Inside of the line round a window that stands clear of the others,
                // which is drawn when the page is done and would cover it.
                let framed = self.look.pane_gap > 0 || editor.frames.iter().any(|f| f.is_floating(win.id));
                let edge = if part.0 != 0 || framed { self.pt(self.look.border) } else { 0 };
                let x = edge + if part.0 != 0 { doc.x } else { pane.x };
                self.fill(x, y0, self.pt(PART_BAR), y1 - y0, rgb(paint.accent));
            }
        }
        let mut si = 0;
        for (y, d) in rows {
            if active {
                self.note_row(d.line == cur_line);
            }
            let on = self.row_color(editor, buf, d, d.line == cur_line && selection.is_empty(), &paint);
            si = self.draw_row(editor, buf, m, *y, d, doc, &paint, on, (&chosen, &hits), si, pointer, zoom);
        }
        self.carets.noting = false;
        if active {
            self.place_carets(editor, buf, m, rows, win.cursor, doc);
        }
    }

    /// What the words of a line are on, to be read against.
    fn row_color(&self, editor: &Editor, buf: &Buffer, d: &Placed, current: bool, paint: &Paint) -> [f32; 3] {
        let own = match d.look.ground {
            Some(k) => crate::git_marks::face_color(&editor.theme, k, paint.fg),
            None if d.look.head => paint.bar,
            None if d.look.card != 0 => paint.raised,
            None => paint.bg,
        };
        let lit = current && self.look.line == Mark::Fill && buf.row_key(d.line) != 0 && buf.line_len(d.line) > 0;
        if lit { under(own, paint.lit(editor, &d.look)) } else { own }
    }

    /// From where to where the highlight of a row goes, and how round it is. Across the
    /// window, as a line is lit in any buffer; inside of the card it is on, and clear of
    /// the edges where the look has round corners to show.
    fn row_edge(&self, d: &Placed, pane: Area, doc: Area) -> (i32, i32, i32) {
        if self.radius() == 0 {
            let edge = self.pt(self.look.border);
            return if d.look.card != 0 { (doc.x + edge, doc.w - 2 * edge, 0) } else { (pane.x, pane.w, 0) };
        }
        let gap = self.pt(ROW_GAP);
        let inset = if d.look.card != 0 { gap } else { (gap - (doc.x - pane.x)).max(0) };
        (doc.x + inset, doc.w - 2 * inset, self.radius_in(self.pt(3)))
    }

    /// The block behind a name that is to be found at once.
    fn chip(&mut self, at: Area, c: [f32; 3]) {
        self.fill_rounded(at.x, at.y, at.w, at.h, self.radius_in(self.pt(3)).min(at.h / 2), rgb(c));
    }

    /// A button: the ground of the bars with a released button's light on it, as Emacs
    /// draws a `:box', and round where the look is. Answers the colour it is.
    fn button(&mut self, at: Area, hot: bool, paint: &Paint) -> [f32; 3] {
        let ground = if hot { under(paint.bar, Color { a: 2 * paint.hover.a, ..paint.hover }) } else { paint.bar };
        match self.radius_in(self.pt(3)) {
            0 => {
                self.fill(at.x, at.y, at.w, at.h, rgb(ground));
                self.draw_bevel(at, self.pt(1).max(2), ground);
            }
            r => self.framed(at, r.min(at.h / 2), rgb(ground), rgb(paint.line)),
        }
        ground
    }

    /// The ground of the row the cursor is on, or of the one under the pointer.
    fn row_ground(&mut self, y: i32, h: i32, (x, w, r): (i32, i32, i32), c: Color) {
        self.fill_rounded(x, y, w, h, r.min(h / 2), c);
    }

    /// The highlight of the row the cursor is on, on its way there.
    #[allow(clippy::too_many_arguments)]
    fn draw_current(
        &mut self,
        editor: &Editor,
        buf: &Buffer,
        win: &Window,
        rows: &[(i32, Placed)],
        line: usize,
        (pane, doc): (Area, Area),
        active: bool,
        paint: &Paint,
    ) {
        let key = buf.row_key(line);
        let was = self.glides.get(&win.id).copied().filter(|g| g.buffer == buf.id);
        // The page moved under it, or it is the first time: no way to go.
        let mut now = was.unwrap_or(Glide { buffer: buf.id, key, line, far: 0.0 });
        let mut fresh = was.is_none();
        if (now.line, now.key) != (line, key) {
            if now.key != key {
                let p = win.view.pane;
                let m = Metrics { editor, cell_w: p.cell_w, line_h: p.line_h, ascent: p.ascent };
                let of = |l| line_rows(m, buf, l, p.text_w, false, editor.settings.tab_width);
                match rows_between(of, buf.last_line(), (now.line, 0), (line, 0), 2 * p.rows) {
                    Some(n) => now.far += n as f32,
                    None => fresh = true,
                }
            }
            (now.line, now.key) = (line, key);
        }
        if fresh {
            // Somewhere no highlight was: a number of its own, so that nothing glides.
            now.far = 0.0;
        }
        self.glides.insert(win.id, now);
        let Some((y, d)) = rows.iter().find(|r| r.1.line == line) else { return };
        if key == 0 || buf.line_len(line) == 0 {
            return;
        }
        let id = win.id;
        let (off, h) = match fresh {
            true => (0.0, d.body() as f32),
            false => (
                self.toward(Moving::PageRow(id, 0), now.far) - now.far,
                self.toward(Moving::PageRow(id, 1), d.body() as f32),
            ),
        };
        let ground = paint.lit(editor, &d.look);
        let (y, h) = (y + d.above + off.round() as i32, h.round() as i32);
        // In the way that this look marks a line of a text, but in the accent: on a
        // page of things it stands for the cursor, and has to be found at once.
        let line = rgb(if active { paint.accent } else { paint.line });
        let edge = self.row_edge(d, pane, doc);
        let (x, w, r) = edge;
        match self.look.line {
            Mark::Fill => self.row_ground(y, h, edge, ground),
            Mark::Outline => self.outline(Area { x, y, w, h }, r.min(h / 2), self.pt(1), line),
            Mark::Underline => {
                let thick = self.pt(if active { 2 } else { 1 });
                self.fill(x, y + h - thick, w, thick, line);
            }
            Mark::Edge => {
                self.row_ground(y, h, edge, Color { a: ground.a / 2, ..ground });
                let w = self.pt(3);
                self.fill_rounded(pane.x + if self.radius() > 0 { self.pt(1) } else { 0 }, y, w, h, self.radius().min(w / 2), line);
            }
        }
    }

    /// The selection, a row at a time, as [`Renderer::draw_chosen`] wants it: the
    /// width of the page where the newline is in it as well, since whole lines are a
    /// block and not one as ragged as what is on them.
    fn chosen_on(&self, buf: &Buffer, rows: &[(i32, Placed)], (pane, doc): (Area, Area), cw: i32, selection: &[(usize, usize)]) -> Vec<Chosen> {
        let mut out = Vec::new();
        for (y, d) in rows.iter().filter(|_| !selection.is_empty()) {
            let (start, end) = (buf.line_start(d.line), buf.line_end(d.line));
            let cells = &d.laid.cells;
            for r in 0..d.laid.breaks.len() {
                let (rs, re) = wrap_row_range(&d.laid.breaks, r, cells.len());
                let mut spans: Vec<(i32, i32)> = Vec::new();
                for &(a, b) in selection.iter().filter(|&&(a, b)| b > start && a <= end) {
                    if a <= start && b > end {
                        let (x, w, _) = self.row_edge(d, pane, doc);
                        spans = vec![(x, x + w)];
                        break;
                    }
                    let (from, to) = (visual_col(cells, a.max(start) - start).max(rs), visual_col(cells, b.min(end) - start).min(re));
                    let x0 = doc.x + d.x;
                    match from < to {
                        true => spans.push((x0 + self.cell_x(d, from, cw).1, x0 + self.end_x(d, to, cw))),
                        // Its newline, or all there is of an empty line.
                        false if b > end && from >= re && r + 1 == d.laid.breaks.len() => {
                            let x = x0 + self.cell_x(d, cells.len(), cw).1;
                            spans.push((x, x + cw));
                        }
                        false => {}
                    }
                }
                if !spans.is_empty() {
                    spans.sort_unstable();
                    out.push(Chosen { y: y + d.above + r as i32 * d.tall, h: d.tall, spans });
                }
            }
        }
        out
    }

    /// The grounds of the cards that any of `rows` is on. One that runs off the
    /// screen is drawn on past the edge, where the clip takes its corners.
    fn draw_cards(&mut self, editor: &Editor, buf: &Buffer, rows: &[(i32, Placed)], doc: Area, paint: &Paint) {
        let card = |line: Option<usize>| line.and_then(|l| buf.row_look(l)).map_or(0, |l| l.card);
        let far = 4 * self.radius() + self.pt(8);
        let mut i = 0;
        while i < rows.len() {
            let id = rows[i].1.look.card;
            let n = rows[i..].iter().take_while(|r| r.1.look.card == id).count();
            let (first, end) = (&rows[i], &rows[i + n - 1]);
            i += n;
            if id == 0 {
                continue;
            }
            let more_above = card(first.1.line.checked_sub(1)) == id;
            let more_below = card(Some(end.1.line + 1)) == id && end.1.line < buf.last_line();
            let top = if more_above { doc.y - far } else { first.0 + first.1.above };
            let bottom = if more_below { doc.y + doc.h + far } else { end.0 + end.1.above + end.1.body() };
            // Out a little into the air round it, so that no line of letters is on the edge;
            // but not past a name over it, whose ground is the top of the card.
            let room = self.pt(4);
            let top = if first.1.look.head || more_above { top } else { top - room };
            let bottom = if more_below { bottom } else { bottom + room };
            let area = Area { x: doc.x, y: top, w: doc.w, h: bottom - top };
            let r = self.radius().min(area.h / 2);
            // One that is about something has a line of its colour round it.
            let line = first.1.look.tone.map_or(paint.line, |k| crate::git_marks::face_color(&editor.theme, k, paint.line));
            self.framed(area, r, rgb(paint.raised), rgb(line));
        }
    }

    /// The ground a line has of its own: added, removed, the head of a card. Across the
    /// window, or the card it is on.
    fn draw_line_ground(&mut self, editor: &Editor, buf: &Buffer, y: i32, d: &Placed, (pane, doc): (Area, Area), paint: &Paint) {
        let look = d.look;
        let (top, h) = (y + d.above, d.body());
        let b = if look.card != 0 { self.pt(self.look.border) } else { 0 };
        let (x, w) = if look.card != 0 { (doc.x + b, doc.w - 2 * b) } else { (pane.x, pane.w) };
        let inner = Area { x, y: top, w, h };
        let on = |l: Option<usize>| look.card != 0 && l.and_then(|l| buf.row_look(l)).is_some_and(|l| l.card == look.card);
        let (above, below) = (on(d.line.checked_sub(1)), d.line < buf.last_line() && on(Some(d.line + 1)));
        if look.head || look.ground.is_some() {
            let ground = match look.ground {
                Some(k) => crate::git_marks::face_color(&editor.theme, k, paint.fg),
                None => paint.bar,
            };
            let (first, last) = (!above && look.card != 0, !below && look.card != 0);
            // Inside of the card's line, on the sides where it has one.
            let (up, down) = (if first { b } else { 0 }, if last { b } else { 0 });
            let r = (self.radius() - b).max(0).min(h / 2);
            self.fill_round_ends(inner.x, top + up, inner.w, h - up - down, r, rgb(ground), (first, last));
            if look.head && below {
                self.fill(inner.x, top + h - self.pt(1), inner.w, self.pt(1), rgb(paint.line));
            }
        }
        if look.rule {
            let x = if look.card != 0 { inner.x } else { doc.x + d.x };
            let w = if look.card != 0 { inner.w } else { d.w };
            // Half way between what it parts.
            self.fill(x, y + d.above / 2, w, self.pt(1), rgb(paint.line));
        }
    }

    /// One line's words, and what is behind them. Answers where in the buffer's
    /// colours the next line is to look.
    #[allow(clippy::too_many_arguments)]
    fn draw_row(
        &mut self,
        editor: &Editor,
        buf: &Buffer,
        m: Metrics,
        y: i32,
        d: &Placed,
        doc: Area,
        paint: &Paint,
        on: [f32; 3],
        (chosen, hits): (&[Chosen], &[(usize, usize)]),
        si: usize,
        pointer: Option<(i32, i32)>,
        zoom: u16,
    ) -> usize {
        let (start, end) = (buf.line_start(d.line), buf.line_end(d.line));
        let (si, spans) = spans_for_line(&buf.highlights, si, start, end);
        let (cells, cw, theme) = (&d.laid.cells, m.cell_w, &editor.theme);
        let (x0, top) = (doc.x + d.x, y + d.above);
        let row_y = |r: usize| top + r as i32 * d.tall;

        // Where the selection and the search are, under the words. The selection lets
        // through what is on the line's own ground, or it would be hard to say which
        // of the lines about to be staged are the ones that go.
        let region = veil(paint.bg, theme.color(HlKind::Region, mix(paint.bg, paint.fg, 0.28)));
        // The rows of it that are in the window. A line of a minified file is a thousand
        // rows, and all but thirty of them are somewhere else.
        let whole = self.content_area();
        let in_sight = |r: usize| row_y(r) + d.tall > whole.y && row_y(r) < whole.y + whole.h;
        let rows = 0..d.laid.breaks.len();
        let seen = rows.clone().find(|&r| in_sight(r)).unwrap_or(0)..rows.rev().find(|&r| in_sight(r)).map_or(0, |r| r + 1);
        for r in seen.clone() {
            self.draw_chosen(chosen, row_y(r), cw, region);
        }
        for &(a, b) in hits.iter().filter(|h| h.1 > start && h.0 < end) {
            let c = rgb(theme.color(HlKind::Match, mix(paint.bg, paint.accent, 0.38)));
            let (from, to) = (visual_col(cells, a.max(start) - start), visual_col(cells, b.min(end) - start));
            for r in seen.clone() {
                let (rs, re) = wrap_row_range(&d.laid.breaks, r, cells.len());
                let (a, b) = (from.max(rs), to.min(re));
                if a < b {
                    let (left, right) = (self.cell_x(d, a, cw).1, self.end_x(d, b, cw));
                    self.draw_hit(Area { x: x0 + left, y: row_y(r), w: right - left, h: d.tall }, cw, c);
                }
            }
        }

        let (old, new) = (usize::from(d.look.digits.0), usize::from(d.look.digits.1));
        let at = doc.x + (SHEET_PAD + i32::from(d.look.inset)) * cw;
        let after = if old > 0 { (old as i32 + 1) * cw } else { 0 };
        for (n, digits, x) in [(d.look.numbers.0, old, at), (d.look.numbers.1, new, at + after)] {
            if n > 0 && digits > 0 {
                // Chosen to be faint on the page, which on the bar of a row can be gone.
                let c = theme.color(HlKind::LineNumber, paint.faint);
                let c = if on == paint.bg { c } else { legible(c, on, SEEN) };
                let ty = top + (d.tall - m.line_h) / 2;
                self.draw_run(&format!("{n:>digits$}"), x, ty, rgb(c), Cut::plain(scale_step(zoom)));
            }
        }

        // One baseline for all of the row: the one its biggest letters have when they
        // are in the middle of it.
        let rise = |s: &Self, ui: Option<Ui>| match ui {
            Some(ui) => (s.ui_h(ui), s.ui_ascent(ui)),
            None => (m.line_h, scaled(s.ascent, zoom)),
        };
        let words = d.pieces.iter().filter(|p| p.w > 0 && p.icon.is_none() && p.shape() != Shape::Graph);
        let lead = words.map(|p| rise(self, p.ui)).max_by_key(|r| r.0).unwrap_or((m.line_h, m.line_h * 3 / 4));
        let base = (d.tall - lead.0) / 2 + lead.1;

        let links = buf.links_on(d.line);
        let read = RefCell::new(Readable { ground: on, seen: Vec::new() });
        let pointed = pointer.is_some_and(|(_, my)| (top..top + d.body()).contains(&my));
        let mut lit = None;
        for (i, p) in d.pieces.iter().enumerate() {
            if p.w == 0 || !seen.contains(&p.row) {
                continue;
            }
            let py = row_y(p.row);
            let mid = py + d.tall / 2;
            let click = p.look.and_then(|l| l.click.as_ref());
            // Neighbours that do one thing are one button.
            if let (Some(click), true, Some((mx, my))) = (click, lit.is_none(), pointer) {
                let same = |q: &&CellRun| q.w > 0 && q.row == p.row && q.look.is_some_and(|l| l.click.as_ref() == Some(click));
                let of: Vec<_> = d.pieces[i..].iter().take_while(|q| q.w == 0 || same(q)).collect();
                let (from, to) = (p.x, of.last().map_or(p.x, |q| q.x + q.w));
                if (py..py + d.tall).contains(&my) && (x0 + from..x0 + to).contains(&mx) {
                    lit = Some(click);
                    // A key and what it does, which are words until they are pointed at.
                    if p.shape() == Shape::None && of.len() > 1 {
                        let pad = self.pt(4);
                        self.row_ground(py, d.tall, (x0 + from - pad, to - from + 2 * pad, self.radius_in(pad)), paint.hover);
                    }
                }
            }
            let hot = click.is_some() && lit == click;
            // What colours these letters. Asked of each letter, and a long line has
            // thousands that colour something else.
            let within = cells[p.from].1..cells[p.to.max(p.from + 1) - 1].1 + 1;
            let (near, runs);
            let (spans, runs) = match spans.len() + d.runs.len() > 32 {
                true => {
                    near = spans.iter().filter(|s| s.0 < within.end && within.start < s.1).copied().collect::<Vec<_>>();
                    runs = d.runs.iter().filter(|r| r.0 < within.end && within.start < r.1).copied().collect::<Vec<_>>();
                    (&near, &runs)
                }
                false => (&spans, &d.runs),
            };
            // The ink of a cell, by its overlay or by the page's own colours.
            let ink = |cell: usize| {
                let src = cells[cell].1;
                let linked = links.iter().any(|l| (l.start..l.end).contains(&src));
                let (_, over, ground) = overlay_face(runs, src, theme, paint.fg);
                let kind = spans.iter().find(|s| s.0 <= src && src < s.1).map(|s| s.2);
                let kind = if linked { Some(HlKind::Link) } else { kind };
                let own = over.or_else(|| kind.map(|k| crate::git_marks::face_color(theme, k, paint.fg)));
                (own, kind.unwrap_or(HlKind::Default), linked, ground)
            };
            let first = ink(p.from);
            let loud = p.look.map_or(Ink::Full, |l| if hot { Ink::Full } else { l.ink });

            if let Some(icon) = p.icon {
                let pct = p.look.map_or(100, |l| if l.ui > 0 { i32::from(l.ui) } else { 100 });
                let px = (p.w.min(m.line_h) * 94 / 100 * pct / 100).max(1);
                let c = rgb(read.borrow_mut().of(paint.word(first.0, loud), SEEN));
                self.draw_icon(icon, x0 + p.x + (p.w - px) / 2, mid - px / 2, px, c);
                continue;
            }
            let text_w = self.shown_w(cells, p, p.to, cw);
            // What the letters are on, when it is not the row.
            let mut block = None;
            match p.shape() {
                Shape::Graph => {
                    self.draw_graph(buf, d, p, (x0, py), cw, rgb(paint.word(first.0, loud)));
                    continue;
                }
                // For a mouse, and so there when the mouse is.
                Shape::Button if !pointed => continue,
                Shape::Chip | Shape::Button => {
                    let pad = cw * 2 / 5;
                    let h = self.shape_h(p.ui, m.line_h).min(d.tall);
                    // About the letters and not about the row, whose line they share
                    // with bigger ones.
                    let letters = p.ui.map_or(mid, |ui| py + base - self.ui_ascent(ui) + self.ui_h(ui) / 2);
                    let area = Area { x: x0 + p.tx - pad, y: letters - h / 2, w: text_w + 2 * pad, h };
                    let ground = if p.shape() == Shape::Button {
                        self.button(area, hot, paint)
                    } else {
                        let tint = p.look.and_then(|l| l.tint).map(|k| crate::git_marks::face_color(theme, k, paint.fg));
                        let c = tint.or(first.0).unwrap_or(paint.quiet);
                        self.chip(area, c);
                        c
                    };
                    block = Some(ground);
                }
                Shape::None => {}
            }

            let plain = match block {
                // Knocked out to the page, where that can be read.
                Some(c) if p.shape() == Shape::Chip => legible(paint.bg, c, READ),
                Some(c) => legible(paint.fg, c, READ),
                None => read.borrow_mut().of(paint.word(None, loud), if loud == Ink::Faint { SEEN } else { READ }),
            };
            // Of code it is the theme that says how loud a colour is, down to where it
            // is lost on a band.
            let least = if p.look.is_some() { READ } else { SEEN };
            let color = |own: Option<[f32; 3]>| match own {
                Some(c) if block.is_none() => read.borrow_mut().of(c, least),
                _ => plain,
            };
            let mut x = x0 + p.tx;
            let dots = |s: &mut Self, x: i32| match p.ui {
                Some(ui) => s.ui_text("…", x, py + base - s.ui_ascent(ui), rgb(plain), ui),
                None => {
                    s.draw_run("…", x, py + base - scaled(s.ascent, zoom), rgb(paint.faint), Cut::plain(scale_step(zoom)))
                }
            };
            if p.trim == Some(Trim::Front) {
                x = dots(self, x);
            }
            if let Some(ui) = p.ui {
                // A stretch of one colour at a time.
                let mut a = p.shown.0;
                while a < p.shown.1 {
                    let of = ink(a);
                    let b = (a + 1..p.shown.1).find(|&i| ink(i).0 != of.0).unwrap_or(p.shown.1);
                    let left = x0 + p.tx + self.shown_w(cells, p, a, cw);
                    let y = py + base - self.ui_ascent(ui);
                    let to = self.ui_text(&letters(&cells[a..b]), left, y, rgb(color(of.0)), ui);
                    if of.2 || (hot && p.shape() == Shape::None && d.pieces.len() > 1) {
                        self.fill(left, py + base + self.pt(2), to - left, self.pt(1), rgb(color(of.0)));
                    }
                    x = to;
                    a = b;
                }
            } else {
                x = self.draw_code(editor, d, (p, runs), (x, py, base), m, zoom, &ink, &color);
            }
            // A cell is under a line, or has one through it, as a whole.
            let (under, through) = overlay_rules(runs, cells[p.from].1);
            for y in [under.then_some(self.pt(2)), through.then_some(-self.ascent * 3 / 10)].into_iter().flatten() {
                self.fill(x0 + p.tx, py + base + y, x - x0 - p.tx, self.pt(1), rgb(color(first.0)));
            }
            if p.trim == Some(Trim::Back) {
                dots(self, x);
            }
        }
        si
    }

    /// A piece in the coding font, a cell to a character, with the words that changed
    /// on a ground of their own and the operators the font joins. Answers the x after.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn draw_code(
        &mut self,
        editor: &Editor,
        d: &Placed,
        (p, runs): (&CellRun, &[OverlayRun]),
        (x0, py, base): (i32, i32, i32),
        m: Metrics,
        zoom: u16,
        ink: &dyn Fn(usize) -> (Option<[f32; 3]>, HlKind, bool, Option<[f32; 3]>),
        color: &dyn Fn(Option<[f32; 3]>) -> [f32; 3],
    ) -> i32 {
        let cells = &d.laid.cells;
        let (from, to) = p.shown;
        let cw = m.cell_w;
        let at = |i: usize| x0 + (i - from) as i32 * cw;
        let ty = py + base - scaled(self.ascent, zoom);
        let mut a = from;
        while a < to {
            let ground = ink(a).3;
            let b = (a + 1..to).find(|&i| ink(i).3 != ground).unwrap_or(to);
            if let Some(c) = ground {
                let r = self.radius().min(self.pt(3));
                self.fill_rounded(at(a), py, at(b) - at(a), d.tall, r, rgb(c));
            }
            a = b;
        }
        let ligatures = editor.settings.ligatures && self.body.ligates();
        let mut ops = Operators::default();
        let row = &cells[from..to];
        // The last one worked out: what has a ground of its own is a word, in one colour.
        let mut known = ([0.0; 3], [0.0; 3], Color::RGB(0, 0, 0));
        for (col, &(ch, src)) in row.iter().enumerate() {
            let (own, kind, linked, ground) = ink(from + col);
            let (of, ..) = overlay_face(runs, src, &editor.theme, editor.settings.foreground);
            let (bold, italic) = overlay_emphasis(runs, src, editor.theme.style(of.unwrap_or(kind)));
            let c = match (color(own), ground) {
                (c, None) => rgb(c),
                // What was searched for, in a comment, is not as quiet as the comment.
                (c, Some(g)) => {
                    if (known.0, known.1) != (c, g) || col == 0 {
                        known = (c, g, rgb(legible(c, g, SEEN)));
                    }
                    known.2
                }
            };
            let x = at(from + col);
            if linked {
                self.fill(x, py + base + self.pt(2), cw, self.pt(1), c);
            }
            let cut = Cut { pct: scale_step(zoom), bold, italic, family: Family::Mono };
            if ligatures && ops.hold(row, col, false, |_| false) {
                ops.gather(ch, x, (c, cut), |run, x, ink| self.draw_operators(run, x, ty, cw, ink));
            } else {
                self.draw_glyph(ch, x, ty, c, cut);
            }
        }
        at(to)
    }

    /// Where the letters before cell `cell` end, which is not where that cell starts
    /// when something else is between the two.
    fn end_x(&self, d: &Placed, cell: usize, cw: i32) -> i32 {
        let piece = d.pieces.iter().find(|p| p.from < cell && cell <= p.to);
        piece.map_or(0, |p| p.tx + self.shown_w(&d.laid.cells, p, cell, cw))
    }

    /// The cursors, for a page whose highlight is not all there is to say: along the
    /// line from where its page put it, on a line that is about nothing, or in a text
    /// somebody writes. Drawn after the text and in the look's own shape, as any are.
    fn place_carets(&mut self, editor: &Editor, buf: &Buffer, m: Metrics, rows: &[(i32, Placed)], cursor: usize, doc: Area) {
        let selecting = !editor.selection_ranges().is_empty();
        for (at, point) in std::iter::once((cursor, true)).chain(editor.other_cursors().map(|at| (at, false))) {
            let (line, col) = line_col(buf, at);
            let Some((y, d)) = rows.iter().find(|r| r.1.line == line) else { continue };
            let cell = visual_col(&d.laid.cells, col);
            let (row, x) = self.cell_x(d, cell, m.cell_w);
            let h = m.line_h.min(d.tall);
            let (x, y) = (doc.x + d.x + x, y + d.above + row as i32 * d.tall + (d.tall - h) / 2);
            if point {
                self.caret = Some(Caret { x, y, cw: m.cell_w, row_h: h });
            }
            let home = at <= buf.row_start(line) && buf.row_key(line) != 0;
            if home && editor.mode != Mode::Insert && !selecting {
                continue;
            }
            let to = doc.x + d.x + self.end_x(d, cell + 1, m.cell_w);
            self.note_cursor(Area { x, y, w: (to - x).max(m.cell_w * 2 / 3), h }, point);
        }
    }

    // --- a graph --------------------------------------------------------------

    /// The part of a graph that is in one row, as lines that go on into the rows
    /// above and below. What git draws with `*`, `|`, `/` and `\` is in the text as
    /// `●`, `│`, `╱` and `╲`, two columns to a line of history.
    fn draw_graph(&mut self, buf: &Buffer, d: &Placed, p: &CellRun, (x0, y): (i32, i32), cw: i32, color: Color) {
        let cells = &d.laid.cells;
        let h = d.tall;
        // Counted from where the graph starts on each line, which is behind a hash
        // that may be longer on one than on the next.
        let start = |l: usize| {
            let at = buf.line_start(l);
            let on = buf.overlays_on(at, at + buf.line_len(l));
            let graph = on.iter().filter(|o| o.cell.as_ref().is_some_and(|c| c.shape == Shape::Graph));
            graph.map(|o| o.start.saturating_sub(at)).min()
        };
        let Some(from) = start(d.line) else { return };
        let mid = |col: i32| (x0 + p.tx + (col - p.from as i32) * cw) as f32 + cw as f32 / 2.0;
        let line = |l: Option<usize>| -> Vec<char> {
            let l = l.filter(|&l| l < buf.len_lines()).and_then(|l| Some((l, start(l)?)));
            l.map_or(Vec::new(), |(l, at)| buf.text.line(l).chars().skip(at).take(cells.len() + 2).collect())
        };
        let (up, down) = (line(d.line.checked_sub(1)), line(Some(d.line + 1)));
        let is = |of: &[char], at: Option<usize>, c: &[char]| at.and_then(|i| of.get(i)).is_some_and(|x| c.contains(x));
        let w = (self.density * GRAPH_W).max(1.0);
        for at in p.shown.0..p.shown.1 {
            let c = at as i32;
            let i = cells[at].1.saturating_sub(from);
            match cells[at].0 {
                '│' | '|' => self.fill_curve((mid(c), mid(c)), (y, h), w, color),
                '╲' => self.fill_curve((mid(c - 1), mid(c + 1)), (y, h), w, color),
                '╱' => self.fill_curve((mid(c + 1), mid(c - 1)), (y, h), w, color),
                '─' => {
                    let thick = w.round() as i32;
                    self.fill(mid(c) as i32 - cw, y + (h - thick) / 2, 2 * cw, thick, color);
                }
                '●' => {
                    let above = is(&up, Some(i), &['│', '●'])
                        || is(&up, i.checked_sub(1), &['╲'])
                        || is(&up, Some(i + 1), &['╱']);
                    let below = is(&down, Some(i), &['│', '●'])
                        || is(&down, Some(i + 1), &['╲'])
                        || is(&down, i.checked_sub(1), &['╱']);
                    if above {
                        self.fill_curve((mid(c), mid(c)), (y, h / 2), w, color);
                    }
                    if below {
                        self.fill_curve((mid(c), mid(c)), (y + h / 2, h - h / 2), w, color);
                    }
                    let r = self.pt(GRAPH_DOT);
                    self.fill_rounded(mid(c).round() as i32 - r / 2, y + (h - r) / 2, r, r, r / 2, color);
                }
                _ => {}
            }
        }
    }

    /// A line `w` wide from `xs.0` at the top of a band to `xs.1` at its foot,
    /// upright at both ends so that it runs on into the bands beside it. A row of
    /// pixels at a time, the edges by how much of a pixel they cover.
    fn fill_curve(&mut self, xs: (f32, f32), (y, h): (i32, i32), w: f32, color: Color) {
        let edge = |s: &mut Self, x: i32, y: i32, h: i32, part: f32| {
            let a = (f32::from(color.a) * part) as u8;
            if a > 8 {
                s.fill(x, y, 1, h, Color { a, ..color });
            }
        };
        let band = |s: &mut Self, left: f32, right: f32, y: i32, h: i32| {
            let (a, b) = (left.ceil(), right.floor());
            if b > a {
                s.fill(a as i32, y, (b - a) as i32, h, color);
            }
            edge(s, a as i32 - 1, y, h, a - left);
            edge(s, b as i32, y, h, right - b);
        };
        if xs.0 == xs.1 {
            return band(self, xs.0 - w / 2.0, xs.0 + w / 2.0, y, h);
        }
        let at = |t: f32| xs.0 + (xs.1 - xs.0) * t * t * (3.0 - 2.0 * t);
        for i in 0..h {
            let (a, b) = (at(i as f32 / h as f32), at((i + 1) as f32 / h as f32));
            // As thick across the line as an upright one is.
            let slope = (b - a).abs();
            let half = w / 2.0 * (1.0 + slope * slope).sqrt();
            band(self, (a + b) / 2.0 - half, (a + b) / 2.0 + half, y + i, 1);
        }
    }
}

//! Display rows: how many a buffer line occupies in a pane, and the scroll
//! arithmetic over them.
//!
//! The counting half lived in the renderer until `scroll` grew a row. A view
//! that starts partway down a wrapped line is something core has to position
//! (search, `C-d`, `z z`, keeping point on screen), and it can only do that by
//! counting rows exactly as the draw loop spends them — so the one answer moved
//! here and the renderer asks it. What core cannot know, the pane's pixels, the
//! renderer parks on the window each frame as a [`Pane`].

use crate::display::{str_cells, visual_col, wrap_breaks, wrap_row_of, wrap_row_range, char_at_cell};
use crate::overlay::{fold_hiding, Overlay};
use crate::display::on_line;
use crate::video::{picture, Film};
use crate::{wraps, Buffer, Editor, HlKind};

/// What the renderer measured about a window's pane the last time it drew it.
/// All zero until then, which every reader takes as "count buffer lines" — so a
/// headless `Editor` scrolls exactly as it did before rows existed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pane {
    /// Display rows of document the pane has.
    pub rows: usize,
    /// Pixels between the gutter and the right edge.
    pub text_w: i32,
    pub cell_w: i32,
    pub line_h: i32,
    pub ascent: i32,
}

/// The pane facts a row count needs and a `Buffer` cannot carry: the em box
/// this pane measures in, and the editor the bitmaps live in.
///
/// One struct rather than three more arguments on each of `offset_at`,
/// `visible_lines` and [`line_rows`], because all three want the *same*
/// three and a pane that handed one of them a different set is precisely the
/// disagreement this bundle exists to make impossible. It is a parameter list,
/// not an abstraction: no methods, `Copy`, and every field is read exactly
/// once.
///
/// `cell_w` and `line_h` are this pane's own — a zoomed window measures in
/// bigger ones — while `ascent` is the body's, which is what
/// `Renderer::draw_document` has always passed [`image_rows`]. ponytail: so
/// in a *zoomed* pane the rows an image claims are counted against a taller row
/// and a shorter ascent than `Renderer::draw_image` then places it with.
/// Ceiling: a LaTeX preview in a window somebody has zoomed, a row too tall.
/// Upgrade path: a per-pane ascent, which means asking the face cache for the
/// zoomed body face rather than reading `self.ascent`.
#[derive(Clone, Copy)]
pub struct Metrics<'a> {
    pub editor: &'a Editor,
    pub cell_w: i32,
    pub line_h: i32,
    pub ascent: i32,
}

/// Everything the overlays touching a line say about the **line** rather than
/// about its cells: how big its type is, what colour the band behind it is, and
/// what sits in front of it.
///
/// Resolved once per line and then consulted by four different loops — the draw
/// pass, the row count, the cursor's row, and the click map — which is the only
/// way those four can agree about where a line ends.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LineStyle<'a> {
    /// Percent of body size, already snapped to a [`SCALE_STEPS`] entry. 0 means
    /// nothing claimed a size, and reads as 100 everywhere below.
    pub scale: u16,
    pub background: Option<HlKind>,
    /// The prefix and the colour to draw it in — one overlay carries both, so a
    /// quote bar is `(overlay-put ov 'line-prefix "▎ ")` beside that overlay's
    /// own `face` rather than a second colour property nothing else would use.
    pub prefix: Option<(&'a str, Option<HlKind>)>,
    /// A mark for the gutter, and its colour, the same way. Deliberately *not*
    /// folded into `prefix`: this one is not part of [`LineBox`] at all, because
    /// the whole point of it is that it takes no columns off the line — see
    /// [`crate::Overlay::gutter`].
    pub gutter: Option<(&'a str, Option<HlKind>)>,
}

/// One buffer line's grid, once its overlays have had their say.
///
/// The four numbers every loop that touches a line needs, and the reason they
/// travel together: a scaled line has a wider cell *and* a taller row *and*
/// therefore fewer columns, and a prefix takes columns off the front. Working
/// any one of them out without the others is how the cursor ends up drawn in a
/// column the text is not in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineBox {
    /// Cell width for this line, in pixels.
    pub cw: i32,
    /// Display rows one *visual* row of this line occupies. This is the whole of
    /// "a scaled line is taller": [`image_rows`] already established that a line
    /// may own several rows, and a scaled one claims them by the same rule, so
    /// `doc_lines`, `scroll` and the gutter keep counting whole rows.
    pub tall: usize,
    /// Pixels this line's text is pushed right by its prefix.
    pub indent: i32,
    /// Columns of text left after the prefix.
    pub cols: usize,
}

/// Whole columns that fit in `w` pixels. Long lines are cut here rather than
/// drawn and clipped, so a 10k-character line costs one pane's worth of blits.
pub fn visible_cols(w: i32, cell_w: i32) -> usize {
    (w.max(0) / cell_w.max(1)) as usize
}

/// The cells of buffer line `l`. The renderer's one entry into
/// [`crate::display`], and the same call `Editor::line_cells` makes — `j`
/// and the glyph it lands on have to be laid out by the same function.
///
/// Overlays included, which is what a click and a row count both need: a heading
/// whose stars became one bullet is shorter than its text, so the character
/// under the pointer and the row a wrapped line ends on are both decided after
/// the substitution. The draw loop does not come through here only because it
/// also has images, which need a cell width in pixels.
pub fn line_cells(buf: &Buffer, l: usize, tab_width: usize) -> Vec<(char, usize)> {
    let start = buf.line_start(l);
    let end = start + buf.line_len(l);
    let text = buf.slice_string(start, end);
    crate::display::line_cells(&text, tab_width, buf.overlays_on(start, end), start, end)
}

/// The type sizes the renderer will ever open a face at, as percentages of the
/// body size. A `scale` from Lisp is snapped to the nearest of them.
///
/// **This list is the glyph cache's bound**, and that is why it is a list rather
/// than a range: a face is a `Font` plus a texture per character it has drawn,
/// so an editor that honoured `1.37×` literally would open a face and grow a
/// cache per distinct number any config ever passed. Four steps times four
/// styles is sixteen possible faces, and the two the editor draws almost
/// everything in are not even in this map (see `Renderer::faces`).
///
/// Snapping rather than clamping-and-rounding because the steps are not evenly
/// spaced: they are the sizes a document actually uses — body, a subheading, a
/// heading, a title — and a config asking for 1.4 wants the 1.5 rather than a
/// face of its own.
pub const SCALE_STEPS: [u16; 4] = [100, 125, 150, 200];

/// The step nearest `pct`. Out of range clamps to the ends, which is the honest
/// answer for `0.5×` (there is no smaller step: shrinking text is a separate
/// problem, since a cell narrower than the body's would make a *short* line and
/// nothing wants that) and for `4×` alike.
pub fn scale_step(pct: u16) -> u16 {
    *SCALE_STEPS
        .iter()
        .min_by_key(|s| s.abs_diff(pct))
        .expect("SCALE_STEPS is not empty")
}

/// A body-size measurement at `pct` of body size. One pixel minimum, since a
/// zero-wide cell is a division by zero two functions later.
pub fn scaled(v: i32, pct: u16) -> i32 {
    (v * pct as i32 / 100).max(1)
}

/// The line attributes in force on `[start, end)`.
///
/// Later beats earlier per attribute, as everywhere else here — *except* the
/// scale, which is a `max`. An overlay cannot shrink a line under another
/// overlay's type: the row height has to hold every run on the line, and a
/// last-wins rule would let a later 1× overlay clip a 2× one's glyphs into the
/// line below.
pub fn line_style<'a>(
    overlays: impl IntoIterator<Item = &'a Overlay>,
    start: usize,
    end: usize,
) -> LineStyle<'a> {
    let mut style = LineStyle::default();
    for o in overlays.into_iter().filter(|o| on_line(o, start, end)) {
        if let Some(s) = o.scale {
            style.scale = style.scale.max(scale_step(s));
        }
        style.background = o.line_background.or(style.background);
        if let Some(p) = &o.line_prefix {
            style.prefix = Some((p.as_str(), o.face));
        }
        if let Some(g) = &o.gutter {
            style.gutter = Some((g.as_str(), o.gutter_face.or(o.face)));
        }
    }
    style
}

/// [`LineBox`] for a line styled `style`, given `text_w` pixels between the
/// gutter and the pane's right edge.
///
/// `tall` is `ceil(scale)` and nothing cleverer: a run set at 1.5× has a 1.5×
/// em box, so it needs two of the body's rows and gets exactly two. The type
/// sits at the *bottom* of that block — see the draw loop — which puts the slack
/// above the line, where a heading wants its air.
pub fn line_box(style: &LineStyle, text_w: i32, cell_w: i32) -> LineBox {
    let pct = style.scale.max(100);
    let cw = scaled(cell_w, pct);
    let indent = match style.prefix {
        Some((p, _)) => str_cells(p) as i32 * cw,
        None => 0,
    };
    LineBox {
        cw,
        tall: usize::from(pct).div_ceil(100),
        indent,
        cols: visible_cols(text_w - indent, cw),
    }
}

/// Display rows a bitmap needs, under the rule that its baseline lands on the
/// baseline of the *last* of them.
///
/// The vertical twin of `image_cells`, and the only reason a row's height is
/// not a constant. One row already offers `ascent` pixels above the baseline —
/// which is every inline fragment, since `$x_1$` is set at the text's own size —
/// and anything taller than that buys whole further rows above it. `depth` is
/// the part that hangs *below* the baseline and is therefore free: it lands in
/// the last row's descender space, exactly where a `g` puts its tail.
pub fn image_rows(height: u32, depth: u32, line_h: i32, ascent: i32) -> usize {
    let above = (height as i32 - depth as i32).max(0) - ascent;
    1 + (above.max(0) as usize).div_ceil(line_h.max(1) as usize)
}

/// Display rows buffer line `l` must own because of the bitmaps on it — one
/// when there are none, which is every line of every file nobody has typeset.
///
/// **The one answer, asked by all four loops that spend rows.** It was written
/// out inside `Renderer::draw_document` and nowhere else, so the draw pass
/// grew a line to hold a display equation while [`line_rows`], `visible_lines`
/// and `offset_at` still charged it the rows its text alone needed. What that
/// cost: a click below an equation landed a row or two high, and the pane
/// reported a `viewport_lines` bigger than what it drew — which is the number
/// core clamps `scroll` against, so the view could run past the end of the file.
///
/// The two rules are the draw loop's own and are copied rather than re-derived.
/// An overlay *starting* on an earlier line contributes nothing here: its bitmap
/// belongs to that line, and this one is one of the blank rows it already bought.
/// And a fragment spanning several source lines is charged only the shortfall,
/// because those later lines are blank rows it owns — which is why
/// `\begin{equation}` is unchanged and a one-line `$$…$$` is not.
///
/// Asks for the line's overlays a second time, after [`line_rows`]. The
/// `has_images` guard keeps that off every session that has never rasterised
/// anything, which is nearly all of them.
pub fn image_tall(m: Metrics, buf: &Buffer, l: usize) -> usize {
    if !m.editor.has_images() && !buf.overlays.has_films() {
        return 1;
    }
    let start = buf.line_start(l);
    let end = start + buf.line_len(l);
    let mut tall = 1usize;
    for o in buf.overlays_on(start, end).into_iter().filter(|o| on_line(o, start, end)) {
        // A continuation row: the bitmap is the earlier line's, and this row is
        // one of the blank ones the substitution left behind.
        if o.start < start {
            continue;
        }
        let Some((_, height, depth)) = picture(m.editor, o) else {
            continue; // no bitmap yet — the `display` string has the say, and it
                      // is text, so `line_cells` has already counted it
        };
        // The continuation rows the source lines became — but only the ones
        // still *drawn*. A preview of a `\begin{align}` folds its own rows
        // away, and a hidden row buys no height: counting it here is what let
        // the equation's lower half paint over the heading beneath it.
        let last = buf.text.char_to_line(o.end.saturating_sub(1));
        let blanked = (l + 1..=last).filter(|&k| buf.fold_over(k).is_none()).count();
        let want = image_rows(height, depth, m.line_h, m.ascent);
        tall = tall.max(want.saturating_sub(blanked).max(1));
    }
    tall
}

/// Display rows buffer line `l` has under its text, for the films drawn there:
/// those of the overlays that end on it.
pub fn film_rows(m: Metrics, buf: &Buffer, l: usize) -> usize {
    if !buf.overlays.has_films() {
        return 0;
    }
    films_under(buf, l).map(|(_, f)| (f.size.1 as usize).div_ceil(m.line_h.max(1) as usize)).sum()
}

/// The films drawn under line `l`, each with the column its overlay starts in.
pub fn films_under(buf: &Buffer, l: usize) -> impl Iterator<Item = (usize, &Film)> {
    let start = buf.line_start(l);
    buf.overlays_on(start, start + buf.line_len(l)).into_iter().filter_map(move |o| {
        let film = o.film.as_deref().filter(|f| f.under)?;
        let first = buf.text.char_to_line(o.start);
        (buf.text.char_to_line(o.end.saturating_sub(1)) == l).then(|| (o.start - buf.line_start(first), film))
    })
}

/// Display rows buffer line `l` occupies: none at all when a fold is hiding it,
/// one when the pane truncates body-size text, and its wrapped height times its
/// type size otherwise — never fewer than an image on it claimed.
///
/// The counting twin of the drawing loop, and the reason folding is a *line*
/// mechanism rather than another overlay payload: everything else an overlay
/// carries replaces cells with cells, and this is a height of zero. A scale is
/// the same mechanism pointing the other way — a height of two or three — which
/// is why both are resolved here and not in two places.
///
/// The final `max` is `Renderer::draw_document`'s `need`, spelled the same
/// way, and it is the whole of what used to make a pane report more lines than
/// it drew: the draw loop grew a line to hold its equation and this did not.
pub fn line_rows(
    m: Metrics,
    buf: &Buffer,
    l: usize,
    text_w: i32,
    wrap: bool,
    tab_width: usize,
) -> usize {
    let start = buf.line_start(l);
    let end = start + buf.line_len(l);
    let on = buf.overlays_on(start, end);
    let on = || on.iter().copied();
    if fold_hiding(on(), start).is_some() {
        return 0;
    }
    let b = line_box(&line_style(on(), start, end), text_w, m.cell_w);
    let visual = match wrap {
        true => {
            let text = buf.slice_string(start, end);
            let cells = crate::display::line_cells(&text, tab_width, on(), start, end);
            wrap_breaks(&cells, b.cols).len()
        }
        false => 1,
    };
    (visual * b.tall).max(image_tall(m, buf, l)) + film_rows(m, buf, l)
}

/// Display rows of line `l` that sit above the pane's top edge when the view
/// starts `scroll_row` rows into it: any number of them, never the last. The
/// draw loop, the row count and the click map all subtract this.
///
/// Any number, rather than whole visual rows, so the wheel moves through a
/// heading or a figure a row at a time. Rounding down to whole visual rows made
/// a 2-row heading a wall one notch could not climb, and a figure a line shown
/// whole or not at all. The renderer skips the whole visual rows and draws the
/// line the rest higher, clipped at the pane's top edge.
///
/// ponytail: on a *wrapped* line carrying an image, a skipped visual row takes
/// its bitmap with it (`draw_document` blits only from the row it starts on).
/// Ceiling: a figure inside a wrapped paragraph vanishes once its row scrolls
/// off. Upgrade path: blit images from rows above the top edge too.
pub fn hidden_rows(
    m: Metrics,
    buf: &Buffer,
    l: usize,
    text_w: i32,
    wrap: bool,
    tab_width: usize,
    scroll_row: usize,
) -> usize {
    if scroll_row == 0 || l >= buf.len_lines() {
        return 0;
    }
    scroll_row.min(line_rows(m, buf, l, text_w, wrap, tab_width).saturating_sub(1))
}

/// The pixels of the top row above the pane's edge, given where the view is and
/// what `scroll_px` was set for: zero once anything else has moved the view.
pub fn sub_row_px(scroll: usize, scroll_row: usize, (line, row, px): (usize, usize, i32)) -> i32 {
    if (line, row) == (scroll, scroll_row) { px } else { 0 }
}

// The three walks below take the row count as a function rather than an
// `Editor`, because the renderer's slide walks panes that are not the live one.

/// The position `n` rows above `(line, row)`, stopping at the first row.
/// `rows_of` is [`line_rows`] for the pane being asked about.
pub fn rows_back(
    rows_of: impl Fn(usize) -> usize,
    (mut line, mut row): (usize, usize),
    mut n: usize,
) -> (usize, usize) {
    loop {
        if n <= row {
            return (line, row - n);
        }
        n -= row;
        // The nearest line above that is drawn at all; a fold is no rows.
        let mut l = line;
        let h = loop {
            if l == 0 {
                return (line, 0);
            }
            l -= 1;
            let h = rows_of(l);
            if h > 0 {
                break h;
            }
        };
        // One past its last row, so the next turn's `row - n` lands in it.
        (line, row) = (l, h);
    }
}

/// The position `n` rows below `(line, row)`, stopping at the last row of `last`.
pub fn rows_fwd(
    rows_of: impl Fn(usize) -> usize,
    last: usize,
    (mut line, mut row): (usize, usize),
    mut n: usize,
) -> (usize, usize) {
    loop {
        let h = rows_of(line);
        if row + n < h {
            return (line, row + n);
        }
        let Some(next) = (line + 1..=last).find(|&l| rows_of(l) > 0) else {
            return (line, h.saturating_sub(1));
        };
        n -= h.saturating_sub(row).min(n);
        (line, row) = (next, 0);
    }
}

/// Rows from `a` down to `b`, negative when `b` is above, or `None` past `cap`:
/// the walk stops there, so asking about the far end of a long file is cheap.
pub fn rows_between(
    rows_of: impl Fn(usize) -> usize,
    last: usize,
    a: (usize, usize),
    b: (usize, usize),
    cap: usize,
) -> Option<i64> {
    // `a` may name a line an edit has since deleted.
    let [(l0, r0), (l1, r1)] = [a.min(b), a.max(b)].map(|p| if p.0 > last { (last, 0) } else { p });
    let mut n = r1 as i64 - r0 as i64;
    for l in l0..l1 {
        n += rows_of(l) as i64;
        if n - r1 as i64 > cap as i64 {
            return None;
        }
    }
    (n <= cap as i64).then_some(if a <= b { n } else { -n })
}

// --- the view, in rows ------------------------------------------------------
//
// A position is `(line, row)`: display row `row` of buffer line `line`. The top
// of the view is `(scroll, scroll_row)`.

impl Editor {
    /// Whether a frame has been drawn, so rows can be counted at all.
    pub(crate) fn rows_known(&self) -> bool {
        self.view.pane.rows > 0 && self.view.pane.cell_w > 0
    }

    /// Rows a "screenful" is: the pane's rows, or its lines before any frame.
    pub(crate) fn page_rows(&self) -> usize {
        if self.rows_known() { self.view.pane.rows } else { self.view.viewport_lines }
    }

    fn metrics(&self) -> Metrics<'_> {
        let p = self.view.pane;
        Metrics { editor: self, cell_w: p.cell_w, line_h: p.line_h, ascent: p.ascent }
    }

    fn rows_of(&self, l: usize) -> usize {
        let wrap = wraps(&self.buffer, &self.settings);
        line_rows(self.metrics(), &self.buffer, l, self.view.pane.text_w, wrap, self.settings.tab_width)
    }

    fn hidden(&self, l: usize, row: usize) -> usize {
        let wrap = wraps(&self.buffer, &self.settings);
        hidden_rows(self.metrics(), &self.buffer, l, self.view.pane.text_w, wrap, self.settings.tab_width, row)
    }

    /// The top of the view as the renderer will actually draw it.
    fn top(&self) -> (usize, usize) {
        (self.view.scroll, self.hidden(self.view.scroll, self.view.scroll_row))
    }

    /// The furthest down the top of the view may go.
    fn top_limit(&self) -> (usize, usize) {
        let last = self.buffer.last_line();
        if self.settings.scroll_past_end && !self.buffer.kind.is_generated() {
            (last, usize::MAX)
        } else {
            // The last row of the document on the last row of the pane.
            self.rows_back(last, self.rows_of(last).saturating_sub(1), self.view.pane.rows - 1)
        }
    }

    /// Put the top of the view at `(line, row)`, no further than the end allows.
    pub(crate) fn set_top(&mut self, (line, row): (usize, usize)) {
        let (line, row) = (line, row).min(self.top_limit());
        self.view.scroll = line;
        self.view.scroll_row = self.hidden(line, row);
    }

    /// The buffer line and its box, as wrapped rows: (breaks, cells, tall).
    fn wrapped(&self, line: usize) -> (Vec<usize>, Vec<crate::display::Cell>, usize) {
        let buf = &self.buffer;
        let start = buf.line_start(line);
        let end = start + buf.line_len(line);
        let b = line_box(
            &line_style(buf.overlays_on(start, end), start, end),
            self.view.pane.text_w,
            self.view.pane.cell_w,
        );
        let cells = line_cells(buf, line, self.settings.tab_width);
        let breaks = match wraps(buf, &self.settings) {
            true => wrap_breaks(&cells, b.cols),
            false => vec![0],
        };
        (breaks, cells, b.tall)
    }

    /// Whether point is drawn with the view's top at `top`: any row of it, not
    /// all. A heading or a figure is several rows, and demanding all of them
    /// pulled the view straight back each time the wheel moved it partway in.
    fn point_shown(&self, (line, r0, r1): (usize, usize, usize), top: (usize, usize)) -> bool {
        (line, r1) >= top && (line, r0) <= self.rows_fwd(top.0, top.1, self.view.pane.rows - 1)
    }

    /// The cursor's line, and the first and last display row of it point is on.
    pub fn cursor_rows(&self) -> (usize, usize, usize) {
        let (line, col) = self.buffer.cursor_line_col();
        let total = self.rows_of(line).max(1);
        let (breaks, cells, tall) = self.wrapped(line);
        if breaks.len() == 1 {
            return (line, 0, total - 1);
        }
        let r = wrap_row_of(&breaks, visual_col(&cells, col));
        (line, r * tall, ((r + 1) * tall - 1).min(total - 1))
    }

    /// Char offset of cell column `vcol` on display row `row` of `line`.
    fn offset_at_row(&self, line: usize, row: usize, vcol: usize) -> usize {
        let (breaks, cells, tall) = self.wrapped(line);
        let r = (row / tall.max(1)).min(breaks.len() - 1);
        let (start, end) = wrap_row_range(&breaks, r, cells.len());
        let buf = &self.buffer;
        buf.line_start(line) + char_at_cell(&cells, (start + vcol).min(end), buf.line_len(line))
    }

    /// The position `n` rows above `(line, row)`, stopping at the first row.
    pub(crate) fn rows_back(&self, line: usize, row: usize, n: usize) -> (usize, usize) {
        rows_back(|l| self.rows_of(l), (line, row), n)
    }

    /// The position `n` rows below `(line, row)`, stopping at the last row.
    pub(crate) fn rows_fwd(&self, line: usize, row: usize, n: usize) -> (usize, usize) {
        rows_fwd(|l| self.rows_of(l), self.buffer.last_line(), (line, row), n)
    }

    /// Move the view `delta` rows and drag point only as far as keeps it drawn.
    pub(crate) fn scroll_rows(&mut self, delta: i64) {
        let (line, row) = self.top();
        let n = delta.unsigned_abs() as usize;
        self.set_top(match delta < 0 {
            true => self.rows_back(line, row, n),
            false => self.rows_fwd(line, row, n),
        });
        let top = self.top();
        let bottom = self.rows_fwd(top.0, top.1, self.view.pane.rows - 1);
        let (line, r0, r1) = self.cursor_rows();
        if self.point_shown((line, r0, r1), top) {
            return;
        }
        let to = if (line, r0) < top {
            top
        } else if (line, r1) > bottom {
            bottom
        } else {
            return;
        };
        self.buffer.cursor = self.offset_at_row(to.0, to.1, self.cursor_vcol());
    }

    /// Move the view `d` pixels: whole rows through [`Editor::scroll_rows`], the
    /// rest as an offset into the top row that the renderer draws everything up
    /// by. Pinned to zero at either end, so the first row is never pushed down
    /// and the last never scrolled away.
    pub(crate) fn scroll_pixels(&mut self, d: i32) {
        if !self.rows_known() {
            return;
        }
        let h = self.view.pane.line_h.max(1);
        let total = sub_row_px(self.view.scroll, self.view.scroll_row, self.view.scroll_px) + d;
        self.scroll_rows(total.div_euclid(h) as i64);
        let t = self.top();
        let pinned = match total < 0 {
            true => self.rows_back(t.0, t.1, 1) == t,
            false => t >= self.top_limit() || self.rows_fwd(t.0, t.1, 1) == t,
        };
        let px = if pinned { 0 } else { total.rem_euclid(h) };
        self.view.scroll_px = (self.view.scroll, self.view.scroll_row, px);
    }

    /// Put the cursor's row at the top (`0`), middle (`1`) or bottom (`2`).
    pub(crate) fn recenter(&mut self, place: u8) {
        let (line, r0, r1) = self.cursor_rows();
        let rows = self.view.pane.rows;
        self.set_top(match place {
            0 => (line, r0),
            1 => self.rows_back(line, r0, rows / 2),
            _ => self.rows_back(line, r1, rows - 1),
        });
    }

    /// `ensure_cursor_visible`, counted in rows: the least movement of the view
    /// that puts point on screen — see [`Editor::point_shown`] for "on".
    pub(crate) fn ensure_cursor_rows_visible(&mut self) {
        let (line, r0, r1) = self.cursor_rows();
        let top = self.top();
        self.set_top(if self.point_shown((line, r0, r1), top) {
            top // only the end-of-document clamp
        } else if (line, r0) < top {
            (line, r0)
        } else {
            self.rows_back(line, r1, self.view.pane.rows - 1)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EditorCommand, LineOverflow, Mode};

    /// A ten-row, forty-column pane over five short lines, one line of sixty
    /// rows, and twenty more short ones — what the renderer would have parked.
    fn wrapped() -> Editor {
        let mut ed = Editor::new();
        ed.mode = Mode::Normal;
        let long = "word ".repeat(480); // 2400 cells: sixty rows of forty
        let text = format!("{}{long}\n{}", "short\n".repeat(5), "tail\n".repeat(20));
        ed.buffer = Buffer::from_str(&text);
        ed.settings.line_overflow = LineOverflow::Wrap;
        ed.view.wrap_cols = 40;
        ed.view.pane = Pane { rows: 10, text_w: 400, cell_w: 10, line_h: 20, ascent: 15 };
        ed
    }

    /// Whether the rows point is on fall inside the pane.
    fn on_screen(ed: &Editor) -> bool {
        let (line, r0, r1) = ed.cursor_rows();
        let top = ed.top();
        (line, r0) >= top && (line, r1) <= ed.rows_fwd(top.0, top.1, ed.view.pane.rows - 1)
    }

    #[test]
    fn the_view_follows_point_into_a_line_taller_than_the_pane() {
        let mut ed = wrapped();
        // Where a search would land: thirty rows into the long line.
        let deep = ed.buffer.line_start(5) + 1203;
        ed.apply(EditorCommand::MoveTo(deep));
        assert_eq!(ed.view.scroll, 5, "the view starts inside the long line");
        assert!(ed.view.scroll_row > 0, "and partway down it, or the match is off screen");
        assert!(on_screen(&ed));

        // Half a page is five *rows*: still inside the same buffer line.
        let before = (ed.view.scroll_row, ed.cursor_rows().1);
        for cmd in ed.handle_key(crate::Key::Ctrl('d')) {
            ed.apply(cmd);
        }
        assert_eq!((ed.view.scroll_row, ed.cursor_rows().1), (before.0 + 5, before.1 + 5));
        assert!(on_screen(&ed));

        // The wheel moves the view by rows and drags point only to the edge.
        ed.apply(EditorCommand::ScrollLines(-20));
        assert_eq!(ed.view.scroll_row, before.0 + 5 - 20);
        assert!(on_screen(&ed));

        // Back to the top, and the offset goes with it.
        ed.apply(EditorCommand::MoveTo(0));
        assert_eq!((ed.view.scroll, ed.view.scroll_row), (0, 0));
    }

    #[test]
    fn the_wheel_scrolls_through_a_tall_image_a_row_at_a_time() {
        let mut ed = Editor::new();
        ed.mode = Mode::Normal;
        ed.buffer = Buffer::from_str(&format!("above\n[[fig.png]]\n{}", "below\n".repeat(30)));
        ed.view.pane = Pane { rows: 10, text_w: 400, cell_w: 10, line_h: 20, ascent: 15 };
        // 200 px tall: eleven rows on a 20 px line, taller than the pane.
        ed.add_image(1, crate::overlay::Image { width: 40, height: 200, depth: 0, rgba: vec![0; 40 * 200 * 4] });
        let fig = ed.buffer.line_start(1);
        ed.make_overlay_with(fig, fig + 11, |o| o.image = Some(1));
        assert_eq!(ed.rows_of(1), 11);

        // Point on the figure, view a row above it: each notch moves one row,
        // into the figure, and point stays on it.
        ed.apply(EditorCommand::MoveTo(fig));
        for want in 1..=5 {
            ed.apply(EditorCommand::ScrollLines(1));
            assert_eq!(ed.top(), (1, want - 1), "notch {want}");
        }
        assert_eq!(ed.top(), (1, 4), "half the figure is above the edge");
        assert_eq!(ed.buffer.cursor_line_col().0, 1, "point was not dragged off it");

        // And back up through it the same way.
        ed.apply(EditorCommand::ScrollLines(-2));
        assert_eq!(ed.top(), (1, 2));
    }

    #[test]
    fn the_glide_moves_the_view_by_pixels_and_never_past_either_end() {
        let mut ed = wrapped(); // 20 px rows
        let px = |ed: &Editor| sub_row_px(ed.view.scroll, ed.view.scroll_row, ed.view.scroll_px);

        // Up from the very top: nothing to show above the first row.
        ed.apply(EditorCommand::ScrollPixels(-7));
        assert_eq!((ed.top(), px(&ed)), ((0, 0), 0));

        // 7 px is part of a row; 7 more and 30 more carry into whole rows.
        ed.apply(EditorCommand::ScrollPixels(7));
        assert_eq!((ed.top(), px(&ed)), ((0, 0), 7));
        ed.apply(EditorCommand::ScrollPixels(37));
        assert_eq!((ed.top(), px(&ed)), ((2, 0), 4));
        ed.apply(EditorCommand::ScrollPixels(-10));
        assert_eq!((ed.top(), px(&ed)), ((1, 0), 14));

        // Anything else that moves the view voids the offset.
        ed.apply(EditorCommand::MoveTo(ed.buffer.line_start(20)));
        assert_eq!(px(&ed), 0);

        // And the last row is never scrolled away.
        ed.apply(EditorCommand::ScrollPixels(100_000));
        assert_eq!(px(&ed), 0);
        ed.apply(EditorCommand::ScrollPixels(5));
        assert_eq!(px(&ed), 0);
    }
}

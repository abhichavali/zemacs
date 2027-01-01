//! Display rows: how many a buffer line occupies in a pane, and the scroll
//! arithmetic over them.
//!
//! The counting half lived in the renderer until `scroll` grew a row. A view
//! that starts partway down a wrapped line is something core has to position
//! (search, `C-d`, `z z`, keeping point on screen), and it can only do that by
//! counting rows exactly as the draw loop spends them — so the one answer moved
//! here and the renderer asks it. What core cannot know, the pane's pixels, the
//! renderer parks on the window each frame as a [`Pane`].

use crate::display::{
    char_at_cell, char_cells, display_subs, expand_line, on_line, str_cells, substitute, visual_col, wrap_breaks_hanging,
    wrap_row_of, wrap_row_range, Cell,
};
use crate::overlay::{fold_hiding, Align, ImagePlace, Overlay, Panel};
use crate::video::{picture, Film};
use crate::{unit, wraps, Buffer, Editor, HlKind, RowLook};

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
    /// Pixels in a line of the text.
    pub line_h: i32,
    pub ascent: i32,
    /// Pixels in one of `rows`: a line of the text, which is what 0 says as well, or
    /// one, on a sheet (see [`unit`]).
    pub row_h: i32,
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
    /// A hairline over the line: see [`Overlay::line_rule`].
    pub rule: bool,
    /// A bar beside all of its rows: see [`Overlay::line_bar`].
    pub bar: Option<HlKind>,
    /// The prefix and the colour to draw it in — one overlay carries both, so a
    /// quote bar is `(overlay-put ov 'line-prefix "▎ ")` beside that overlay's
    /// own `face` rather than a second colour property nothing else would use.
    pub prefix: Option<(&'a str, Option<HlKind>)>,
    /// A mark for the gutter, and its colour, the same way. Deliberately *not*
    /// folded into `prefix`: this one is not part of [`LineBox`] at all, because
    /// the whole point of it is that it takes no columns off the line — see
    /// [`crate::Overlay::gutter`].
    pub gutter: Option<(&'a str, Option<HlKind>)>,
    pub align: Option<Align>,
    /// Columns every row but the first is moved in by. See [`Overlay::hang`].
    pub hang: usize,
    /// The box behind the line, and the range of the overlay it is one of the
    /// lines of: the renderer rounds the corners at the two ends of that.
    pub panel: Option<(Panel, usize, usize)>,
}

/// Columns between a [`Panel`]'s edge and the text in it, on either side.
pub const PANEL_PAD: i32 = 2;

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
    /// Pixels this line's text is pushed right by its prefix and its panel.
    pub indent: i32,
    /// Columns of text left after those.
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
        style.rule |= o.line_rule && o.start >= start;
        style.bar = o.line_bar.or(style.bar);
        if let Some(p) = &o.line_prefix {
            style.prefix = Some((p.as_str(), o.face));
        }
        if let Some(g) = &o.gutter {
            style.gutter = Some((g.as_str(), o.gutter_face.or(o.face)));
        }
        // Of a picture beside the text this says where the picture goes.
        if o.place == ImagePlace::In {
            style.align = o.align.or(style.align);
        }
        style.hang = o.hang.map_or(style.hang, usize::from);
        if let Some(p) = o.panel {
            style.panel = Some((p, o.start, o.end));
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
    let pad = if style.panel.is_some() { PANEL_PAD * cell_w } else { 0 };
    let indent = pad
        + match style.prefix {
            Some((p, _)) => str_cells(p) as i32 * cw,
            None => 0,
        };
    LineBox {
        cw,
        tall: usize::from(pct).div_ceil(100),
        indent,
        cols: visible_cols(text_w - indent - pad, cw),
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

/// A picture on a line, at the size it is drawn: the one it has, unless the text
/// is narrower than that.
#[derive(Clone, Copy, Debug)]
pub struct Picture<'a> {
    /// The cell it starts at. Nothing, for one above or under the text.
    pub col: usize,
    pub w: u32,
    pub h: u32,
    pub depth: u32,
    pub overlay: &'a Overlay,
}

/// One buffer line laid out in a pane: which cells, on which rows, with what
/// pictures among them, above them and under them.
///
/// **The one answer, asked by everybody**: the draw loop, the row count, the
/// click map and the cursor. Each of them used to work this out for itself, and
/// each was a chance to disagree with the frame. The last such disagreement was
/// the images: only the drawing knew how many cells one takes the place of, so a
/// paragraph with a line of LaTeX in it was counted as many rows as its *source*
/// wraps to, and everything under it was clicked and scrolled that far out.
pub struct Laid<'a> {
    pub style: LineStyle<'a>,
    pub b: LineBox,
    pub cells: Vec<Cell>,
    /// Where each visual row starts in `cells`.
    pub breaks: Vec<usize>,
    /// Pictures drawn in the text, in place of some of it.
    pub within: Vec<Picture<'a>>,
    /// ... and the ones with rows of their own, over the text and under it.
    pub above: Vec<Picture<'a>>,
    pub under: Vec<Picture<'a>>,
    /// Display rows those three parts take. `foot` counts the films too.
    pub head: usize,
    pub body: usize,
    pub foot: usize,
    line_h: i32,
    /// How far left of its column what follows each cell is drawn, in pixels, or
    /// empty for a line where nothing is: see [`closed_up`].
    close: Vec<i32>,
    /// Columns every row but the first is moved in by, once it is known to fit.
    pub hang: usize,
}

impl Laid<'_> {
    /// How many columns there are on visual row `r`.
    pub fn cols(&self, r: usize) -> usize {
        if r > 0 { self.b.cols.saturating_sub(self.hang) } else { self.b.cols }
    }

    pub fn rows(&self) -> usize {
        self.head + self.body + self.foot
    }

    /// Display rows a picture above or under the text takes.
    pub fn picture_rows(&self, p: &Picture) -> usize {
        (p.h as usize).div_ceil(self.line_h.max(1) as usize).max(1)
    }

    /// Pixels between the left edge of the text and something `w` wide.
    pub fn margin(&self, w: i32) -> i32 {
        self.placed(w, self.style.align)
    }

    /// The same for a picture above or under the text, which is in the middle unless
    /// its overlay says otherwise.
    pub fn picture_margin(&self, p: &Picture) -> i32 {
        self.placed(p.w as i32, p.overlay.align.or(Some(Align::Center)))
    }

    fn placed(&self, w: i32, align: Option<Align>) -> i32 {
        let free = (self.b.cols as i32 * self.b.cw - w).max(0);
        match align {
            None => 0,
            Some(Align::Center) => free / 2,
            Some(Align::Right) => free,
        }
    }

    /// Pixels from the start of a visual row, whose first cell is `from`, to the
    /// left edge of the cell `col` columns into it.
    ///
    /// Not `col * cw`, which is what makes this a function: a picture is seldom a
    /// whole number of cells wide, and what follows one is drawn against it.
    pub fn x(&self, from: usize, col: usize) -> i32 {
        let close = match col {
            0 => 0,
            _ => self.close.get((from + col).min(self.close.len()).wrapping_sub(1)).copied().unwrap_or(0),
        };
        col as i32 * self.b.cw - close
    }

    /// The column of the row starting at `from` that is `x` pixels into it: the
    /// other direction of [`Laid::x`].
    pub fn col_at(&self, from: usize, x: i32) -> usize {
        let mut col = (x.max(0) / self.b.cw.max(1)) as usize;
        while !self.close.is_empty() && from + col < self.close.len() && self.x(from, col + 1) <= x {
            col += 1;
        }
        col
    }

    /// Pixels visual row `r` starts to the right of the left edge of the text.
    ///
    /// By the width of what is on it, and a picture is not a whole number of
    /// cells wide: alone on its row, one that goes to the right margin has to
    /// reach it, because the last thing in it is an equation's number.
    pub fn shift(&self, r: usize) -> i32 {
        if self.style.align.is_none() {
            return if r > 0 { self.hang as i32 * self.b.cw } else { 0 };
        }
        let (from, to) = wrap_row_range(&self.breaks, r, self.cells.len());
        let row = &self.cells[from.min(to)..to];
        // The blanks at either end are not a part of what is being placed.
        let Some(lead) = row.iter().position(|&(c, _)| c != ' ') else {
            return self.margin(0);
        };
        let end = row.iter().rposition(|&(c, _)| c != ' ').map_or(0, |last| last + 1);
        let lead_x = self.x(from, lead);
        self.margin(self.x(from, end) - lead_x) - lead_x
    }
}

/// For each cell, how many pixels left of its column the *next* one is drawn.
///
/// `$\Delta$ on` is a picture 11 pixels wide in two cells of 10, and drawn on the
/// grid there is a hole of nine pixels before the space, and one between
/// `$x$` and the comma after it: every inline equation in a paragraph looked like
/// it had been typed with a blank too many. So the text closes up to the picture,
/// and the columns are the grid's again at the start of a row and after two blanks
/// together, which in prose there never are and in a table are what its columns
/// are made of.
fn closed_up(cells: &[Cell], breaks: &[usize], within: &[Picture], cw: i32) -> Vec<i32> {
    if within.is_empty() {
        return Vec::new();
    }
    let mut out = vec![0; cells.len()];
    for r in 0..breaks.len() {
        let (from, to) = wrap_row_range(breaks, r, cells.len());
        let mut close = 0;
        for i in from..to {
            let blank = |i: usize| (from..to).contains(&i) && cells[i].0 == ' ';
            if blank(i) && blank(i + 1) {
                close = 0;
            }
            close += within
                .iter()
                .filter(|p| p.col >= from && p.col + picture_cells(p.w, cw) == i + 1)
                .map(|p| picture_cells(p.w, cw) as i32 * cw - p.w as i32)
                .sum::<i32>();
            out[i] = close;
        }
    }
    out
}

/// Cells a bitmap `width` pixels across reserves. At least one, so an image
/// narrower than a cell still hides the character it replaced.
pub fn picture_cells(width: u32, cell_w: i32) -> usize {
    (width as usize).div_ceil(cell_w.max(1) as usize).max(1)
}

/// What a picture's cells hold. Not a space, because a line may be broken at one:
/// an equation is a word, and the comma after it stays with it.
pub const PICTURE_CELL: char = '\u{a0}';

/// [`Laid`] for buffer line `l`, or `None` when it is not drawn at all.
pub fn lay_out<'a>(
    m: Metrics<'a>,
    buf: &'a Buffer,
    l: usize,
    text_w: i32,
    wrap: bool,
    tab_width: usize,
) -> Option<Laid<'a>> {
    let start = buf.line_start(l);
    let end = start + buf.line_len(l);
    let on = buf.overlays_on(start, end);
    if fold_hiding(on.iter().copied(), start).is_some() {
        return None;
    }
    if let Some(look) = buf.row_look(l) {
        return Some(lay_row(m, buf, l, look, &on, text_w, tab_width));
    }
    let style = line_style(on.iter().copied(), start, end);
    let b = line_box(&style, text_w, m.cell_w);
    // Not where it would leave less than half of the row, nor on a line that is put
    // somewhere as a whole.
    let hang = if style.align.is_none() && style.hang * 2 <= b.cols { style.hang } else { 0 };
    let mut cells = expand_line(&buf.slice_string(start, end), tab_width);

    let (mut within, mut above, mut under) = (Vec::new(), Vec::new(), Vec::new());
    // `display` and an image both *replace* the cells they cover, which is what
    // makes wrapping, the cursor and the selection follow the substitution
    // instead of having to be told about it separately. Images first, and the
    // order is the rule: `substitute` gives the earliest start the range and the
    // sort is stable, so an overlay carrying both draws as an image, while one
    // whose bitmap has not been rasterised yet still falls back to its string.
    let mut subs: Vec<(usize, usize, String)> = Vec::new();
    let widest = (b.cols as i32 * b.cw).max(b.cw) as u32;
    for o in on.iter().copied().filter(|o| (o.image.is_some() || o.film.is_some()) && on_line(o, start, end)) {
        let Some((mut w, mut h, mut depth)) = picture(m.editor, o) else {
            continue;
        };
        // A film has its own ideas about its size, and a pane nobody has
        // measured has none.
        if w > widest && o.film.is_none() && text_w > 0 {
            let fit = |v: u32| (u64::from(v) * u64::from(widest) / u64::from(w)) as u32;
            (h, depth) = (fit(h).max(1), fit(depth));
            w = widest;
        }
        let placed = Picture { col: 0, w, h, depth, overlay: o };
        match o.place {
            _ if o.film.is_some() => {}
            ImagePlace::In => {}
            ImagePlace::Above => {
                above.extend((o.start >= start).then_some(placed));
                continue;
            }
            ImagePlace::Under => {
                under.extend((o.end <= end + 1).then_some(placed));
                continue;
            }
        }
        // An overlay reaching onto later lines substitutes on the first one and
        // blanks the rest: one image, then the empty rows its own source lines
        // have become.
        let (from, to) = (o.start.max(start) - start, o.end.min(end) - start);
        if o.start < start {
            subs.push((from, to, String::new()));
            continue;
        }
        let blank = PICTURE_CELL.to_string().repeat(picture_cells(w, b.cw).min(b.cols.max(1)));
        subs.push((from, to, blank));
        within.push(Picture { col: from, ..placed });
    }
    subs.extend(display_subs(on.iter().copied(), start, end));
    if !subs.is_empty() {
        subs.sort_by_key(|&(s, _, _)| s);
        cells = substitute(&cells, &subs);
        // A blit needs a *column*, and the substitution is what decided which. An
        // image another overlay drew over has no cells, so it has none and is left
        // out: an equation in `=verbatim=`, whose run is one `display` string.
        // Asked for its column anyway, `visual_col` answers the front of that
        // string, and the equation was painted over the word there.
        within.retain(|p| cells.iter().any(|&(_, i)| i == p.col));
        for p in &mut within {
            p.col = visual_col(&cells, p.col);
        }
    }

    let breaks = if wrap { wrap_breaks_hanging(&cells, b.cols, hang) } else { vec![0] };
    let close = closed_up(&cells, &breaks, &within, b.cw);
    let mut laid = Laid { style, b, cells, breaks, within, above, under, head: 0, body: 0, foot: 0, line_h: m.line_h, close, hang };
    laid.head = laid.above.iter().map(|p| laid.picture_rows(p)).sum();
    laid.body = (laid.breaks.len() * b.tall).max(tallest(m, buf, l, &laid.within));
    laid.foot = laid.under.iter().map(|p| laid.picture_rows(p)).sum::<usize>() + film_rows(m, buf, l);
    Some(laid)
}

/// Cells between the edge of a sheet and what is on it, on either side. Inside of
/// a card and outside of one alike, so that a heading is in line with the names in
/// the cards under it.
pub const SHEET_PAD: i32 = 1;

/// Where the text of a line of a sheet is, from the page's left edge, and how much
/// room there is for it, in pixels.
pub fn sheet_text(look: &RowLook, text_w: i32, cell_w: i32) -> (i32, i32) {
    let x = (SHEET_PAD + i32::from(look.inset) + look.gutter() as i32) * cell_w;
    (x, (text_w - x - SHEET_PAD * cell_w).max(0))
}

/// [`Laid`] for a line of a sheet, whose rows are pixels: the air over it, the text,
/// the air under it.
///
/// What is on it is one visual row, unless it wraps, and *where* on that row is the
/// renderer's to say: only it knows how wide a word is in a font whose letters are
/// not all as wide as each other. So [`Laid::x`] is of use only on a wrapping line.
fn lay_row<'a>(
    m: Metrics<'a>,
    buf: &'a Buffer,
    l: usize,
    look: RowLook,
    on: &[&'a Overlay],
    text_w: i32,
    tab_width: usize,
) -> Laid<'a> {
    let start = buf.line_start(l);
    let end = start + buf.line_len(l);
    let mut cells = expand_line(&buf.slice_string(start, end), tab_width);
    let subs = display_subs(on.iter().copied(), start, end);
    if !subs.is_empty() {
        cells = substitute(&cells, &subs);
    }
    let (indent, w) = sheet_text(&look, text_w, m.cell_w);
    let cols = visible_cols(w, m.cell_w);
    // What goes on goes on under the first word, past the mark of a changed line and
    // as far in as the line is, or the shape of the code is gone.
    let word = |c: char| c.is_alphanumeric() || "([{<\"'`#/*&@$_".contains(c);
    let first = cells.iter().position(|c| word(c.0)).unwrap_or(0);
    let hang = first.min(cols / 3);
    let breaks = if look.wrap { wrap_breaks_hanging(&cells, cols, hang) } else { vec![0] };
    let (above, tall, below) = look.px(m.line_h);
    Laid {
        style: LineStyle::default(),
        b: LineBox { cw: m.cell_w, tall, indent, cols },
        head: above,
        body: tall * breaks.len(),
        foot: below,
        cells,
        breaks,
        within: Vec::new(),
        above: Vec::new(),
        under: Vec::new(),
        line_h: 1,
        close: Vec::new(),
        hang,
    }
}

/// Display rows line `l` must own because of the pictures in its text.
///
/// A fragment spanning several source lines is charged only the shortfall,
/// because those later lines are blank rows it owns, which is why
/// `\begin{equation}` is unchanged and a one-line `$$…$$` is not. But only the
/// ones still *drawn*. A preview of a `\begin{align}` folds its own rows away,
/// and a hidden row buys no height: counting it is what let the equation's lower
/// half paint over the heading beneath it.
fn tallest(m: Metrics, buf: &Buffer, l: usize, within: &[Picture]) -> usize {
    let rows = |p: &Picture| {
        let last = buf.text.char_to_line(p.overlay.end.saturating_sub(1));
        let blanked = (l + 1..=last).filter(|&k| buf.fold_over(k).is_none()).count();
        image_rows(p.h, p.depth, m.line_h, m.ascent).saturating_sub(blanked)
    };
    within.iter().map(rows).max().unwrap_or(1).max(1)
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
/// one when the pane truncates body-size text, and otherwise its wrapped height
/// times its type size and the rows its pictures take. See [`lay_out`].
pub fn line_rows(
    m: Metrics,
    buf: &Buffer,
    l: usize,
    text_w: i32,
    wrap: bool,
    tab_width: usize,
) -> usize {
    // Every line of a code buffer nobody has decorated: no cells to count.
    let start = buf.line_start(l);
    // Nor of a sheet, unless the line goes on under itself. Asked of a screenful of
    // lines several times a frame, so whether it does is told by counting its
    // characters, and only one that does is laid out. How long a line is and what is
    // on it are a fifth of a frame when every row is asked, so only one that could
    // go on is.
    if let Some(look) = buf.row_look(l) {
        let len = match look.wrap {
            true if l < buf.last_line() => buf.line_start(l + 1) - 1 - start,
            true => buf.line_len(l),
            false => 0,
        };
        let on = buf.overlays_on(start, start + len);
        if fold_hiding(on.iter().copied(), start).is_some() {
            return 0;
        }
        let one = || {
            let cols = visible_cols(sheet_text(&look, text_w, m.cell_w).1, m.cell_w);
            let cells = |c| if c == '\t' { tab_width } else { char_cells(c) };
            on.iter().all(|o| o.display.is_none())
                && (len * tab_width.max(2) <= cols || len <= 2 * cols && buf.text.line(l).chars().map(cells).sum::<usize>() <= cols)
        };
        if !look.wrap || one() {
            let (above, tall, below) = look.px(m.line_h);
            return above + tall + below;
        }
        return lay_out(m, buf, l, text_w, wrap, tab_width).map_or(0, |laid| laid.rows());
    }
    if !wrap && buf.overlays_on(start, start + buf.line_len(l)).is_empty() {
        return 1;
    }
    lay_out(m, buf, l, text_w, wrap, tab_width).map_or(0, |laid| laid.rows())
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
        if self.rows_known() { self.pane_rows() } else { self.view.viewport_lines }
    }

    /// The rows the pane has of the buffer that is in it now. It was measured with
    /// the last one in it, and the first frame of a page after a file, or of a file
    /// after a page, has to be scrolled before it can be measured again.
    fn pane_rows(&self) -> usize {
        let p = self.view.pane;
        let was = if p.row_h > 0 { p.row_h } else { p.line_h.max(1) };
        match unit(&self.buffer, p.line_h) {
            now if now == was => p.rows,
            now => (p.rows * was as usize / now as usize).max(1),
        }
    }

    /// Rows that a line of the text is, for whoever counts in those: one, and on a
    /// sheet as many as it is pixels high.
    pub(crate) fn rows_in_line(&self) -> usize {
        match self.rows_known() && self.buffer.is_sheet() {
            true => self.view.pane.line_h.max(1) as usize,
            false => 1,
        }
    }

    /// Take the live pane's measurements, from the frame that is about to draw it.
    ///
    /// A pane can hold fewer rows than it did a frame ago without anybody having
    /// moved: a theme with wider margins, a taller row, a window dragged smaller.
    /// Point then stays on screen if that is where it was. Where it was not, the
    /// view had been wheeled away from it, and is left alone.
    pub fn set_pane(&mut self, pane: Pane) {
        let shrank = self.rows_known() && pane.rows > 0 && pane.rows < self.view.pane.rows;
        let shown = shrank && self.point_shown(self.cursor_rows(), self.top());
        self.view.pane = pane;
        if shown {
            self.ensure_cursor_rows_visible();
        }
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
    pub(crate) fn top(&self) -> (usize, usize) {
        (self.view.scroll, self.hidden(self.view.scroll, self.view.scroll_row))
    }

    /// The furthest down the top of the view may go.
    fn top_limit(&self) -> (usize, usize) {
        let last = self.buffer.last_line();
        if self.settings.scroll_past_end && !self.buffer.kind.is_generated() {
            (last, usize::MAX)
        } else {
            // The last row of the document on the last row of the pane.
            self.rows_back(last, self.rows_of(last).saturating_sub(1), self.pane_rows() - 1)
        }
    }

    /// Put the top of the view at `(line, row)`, no further than the end allows.
    pub(crate) fn set_top(&mut self, (line, row): (usize, usize)) {
        let (line, row) = (line, row).min(self.top_limit());
        self.view.scroll = line;
        self.view.scroll_row = self.hidden(line, row);
    }

    /// Line `line` as the live pane lays it out.
    /// What `line` of the live buffer says as it is drawn, with every overlay on it
    /// having had its say, or `None` when it is not drawn. How a test asks what the
    /// renderer would put there.
    pub fn drawn_line(&self, line: usize) -> Option<String> {
        self.laid(line).map(|l| l.cells.iter().map(|c| c.0).collect())
    }

    pub(crate) fn laid(&self, line: usize) -> Option<Laid<'_>> {
        let buf = &self.buffer;
        // Before a frame there are no pixels, only the columns a test or a
        // headless editor was given: one unit to the cell.
        let (m, text_w) = match self.rows_known() {
            true => (self.metrics(), self.view.pane.text_w),
            false => {
                let m = Metrics { editor: self, cell_w: 1, line_h: 1, ascent: 1 };
                (m, self.view.wrap_cols.max(1) as i32)
            }
        };
        lay_out(m, buf, line, text_w, wraps(buf, &self.settings), self.settings.tab_width)
    }

    /// Pixels of text a row has at char `at` of overlay-carrying `buf`, its panel
    /// and its prefix taken off: what a picture there can be as wide as. Measured
    /// in the live window's pane, and 0 before that has been drawn.
    pub fn text_px(&self, buf: &Buffer, at: usize) -> i32 {
        if !self.rows_known() {
            return 0;
        }
        let line = buf.line_of(at);
        let (start, end) = (buf.line_start(line), buf.line_end(line));
        let b = line_box(&line_style(buf.overlays_on(start, end), start, end), self.view.pane.text_w, self.view.pane.cell_w);
        b.cols as i32 * b.cw
    }

    /// Whether point is drawn with the view's top at `top`: any row of it, not
    /// all. A heading or a figure is several rows, and demanding all of them
    /// pulled the view straight back each time the wheel moved it partway in.
    ///
    /// On a sheet it is all of them, but for a line taller than the pane: a row
    /// there is a pixel, and a name with one pixel showing is not shown.
    fn point_shown(&self, (line, r0, r1): (usize, usize, usize), top: (usize, usize)) -> bool {
        if self.buffer.is_sheet() && r1 - r0 < self.pane_rows() {
            return (line, r0) >= top && (line, r1) <= self.rows_fwd(top.0, top.1, self.pane_rows() - 1);
        }
        (line, r1) >= top && (line, r0) <= self.rows_fwd(top.0, top.1, self.pane_rows() - 1)
    }

    /// The cursor's line, and the first and last display row of it point is on.
    pub fn cursor_rows(&self) -> (usize, usize, usize) {
        let (line, col) = self.buffer.cursor_line_col();
        let Some(laid) = self.laid(line) else {
            return (line, 0, 0);
        };
        let last = laid.rows().max(1) - 1;
        // The row and not the air round it, which may be off the screen.
        if self.buffer.is_sheet() {
            return (line, laid.head, laid.head + laid.body - 1);
        }
        if laid.breaks.len() == 1 {
            return (line, 0, last);
        }
        let r = wrap_row_of(&laid.breaks, visual_col(&laid.cells, col));
        let first = laid.head + r * laid.b.tall;
        (line, first.min(last), (first + laid.b.tall - 1).min(last))
    }

    /// [`Editor::step_line`], past the lines of a sheet that say there is nothing to
    /// do on them; the line itself when there are no others that way.
    pub(crate) fn step_row(&self, line: usize, down: bool) -> usize {
        let mut at = line;
        loop {
            match self.step_line(at, down) {
                next if next == at => return line,
                next if !self.passed_over(next) => return next,
                next => at = next,
            }
        }
    }

    fn passed_over(&self, line: usize) -> bool {
        self.buffer.row_look(line).is_some_and(|l| l.skip)
    }

    /// The line of a sheet a motion from `from` to `to` ends on: `to` itself, or when
    /// there is nothing to do on that, on the way it was going; back, at the end of the
    /// page.
    pub(crate) fn landing(&self, from: usize, to: usize) -> usize {
        match self.passed_over(to) {
            true => [to > from, to <= from].iter().map(|&down| self.step_row(to, down)).find(|&l| l != to).unwrap_or(to),
            false => to,
        }
    }

    /// Where on line `to` the cursor goes from where it is on `from`, on a sheet: to
    /// the column its page gave that line when it is in the one it gave this, or before
    /// it, and to the same column when somebody has moved it along the line.
    pub(crate) fn along(&self, from: usize, to: usize) -> usize {
        let buf = &self.buffer;
        let col = buf.cursor_line_col().1;
        let to = self.landing(from, to);
        match buf.line_start(from) + col <= buf.row_start(from) {
            true => buf.row_start(to),
            false => buf.line_start(to) + col.min(buf.line_len(to).saturating_sub(1)),
        }
    }

    /// Char offset of cell column `vcol` on display row `row` of `line`.
    fn offset_at_row(&self, line: usize, row: usize, vcol: usize) -> usize {
        let buf = &self.buffer;
        let Some(laid) = self.laid(line) else {
            return buf.line_start(line);
        };
        let r = (row.saturating_sub(laid.head) / laid.b.tall.max(1)).min(laid.breaks.len() - 1);
        let (start, end) = wrap_row_range(&laid.breaks, r, laid.cells.len());
        buf.line_start(line) + char_at_cell(&laid.cells, (start + vcol).min(end), buf.line_len(line))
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
        let bottom = self.rows_fwd(top.0, top.1, self.pane_rows() - 1);
        let (line, r0, r1) = self.cursor_rows();
        if self.point_shown((line, r0, r1), top) {
            return;
        }
        if self.buffer.is_sheet() {
            // Onto the first or the last line that is all there, or `apply` would
            // take the view straight back to it.
            let (to, down) = if (line, r0) < top { (top.0, true) } else { (bottom.0, false) };
            let whole = std::iter::successors(Some(to), |&l| Some(self.step_line(l, down)).filter(|&n| n != l))
                .take(8)
                .find(|&l| self.laid(l).is_some_and(|d| self.point_shown((l, d.head, d.head + d.body - 1), top)));
            self.buffer.cursor = self.along(line, whole.unwrap_or(to));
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
        let h = unit(&self.buffer, self.view.pane.line_h);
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

    /// Put the top of the view `part` thousandths into line `line`, and drag point
    /// only as far as keeps it drawn. A line and not a distance, because a hand
    /// that is halfway down the track of a scroll bar means halfway down the text,
    /// however much of it there is to lay out in between.
    pub(crate) fn scroll_to(&mut self, line: usize, part: u32) {
        if !self.rows_known() {
            return;
        }
        let line = line.min(self.buffer.last_line());
        self.set_top((line, 0));
        self.view.scroll_px = (self.view.scroll, self.view.scroll_row, 0);
        let row = i64::from(unit(&self.buffer, self.view.pane.line_h));
        let tall = if self.view.scroll == line { self.rows_of(line) as i64 * row } else { 0 };
        self.scroll_pixels((tall * i64::from(part.min(999)) / 1000) as i32);
    }

    /// Put the cursor's row at the top (`0`), middle (`1`) or bottom (`2`).
    pub(crate) fn recenter(&mut self, place: u8) {
        let (line, r0, r1) = self.cursor_rows();
        let rows = self.pane_rows();
        self.set_top(match place {
            0 => (line, r0),
            1 => self.rows_back(line, r0, rows / 2),
            _ => self.rows_back(line, r1, rows - 1),
        });
    }

    /// `ensure_cursor_visible`, counted in rows: the least movement of the view
    /// that puts point on screen — see [`Editor::point_shown`] for "on".
    pub(crate) fn ensure_cursor_rows_visible(&mut self) {
        let (line, mut r0, mut r1) = self.cursor_rows();
        let top = self.top();
        if self.buffer.is_sheet() && !self.point_shown((line, r0, r1), top) {
            // With its air, so that a card is not drawn against the pane's edge.
            (r0, r1) = (0, self.rows_of(line).max(1) - 1);
        }
        self.set_top(if self.point_shown((line, r0, r1), top) {
            top // only the end-of-document clamp
        } else if (line, r0) < top {
            // On the first line of a sheet that anybody can be on, its title is on
            // the screen as well.
            let first = self.buffer.is_sheet() && self.step_row(line, false) == line;
            if first { (0, 0) } else { (line, r0) }
        } else {
            self.rows_back(line, r1, self.pane_rows() - 1)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EditorCommand, Image, LineOverflow, Mode, OverlayEdit};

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
        ed.view.pane = Pane { rows: 10, text_w: 400, cell_w: 10, line_h: 20, ascent: 15, ..Default::default() };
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
        ed.view.pane = Pane { rows: 10, text_w: 400, cell_w: 10, line_h: 20, ascent: 15, ..Default::default() };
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

    #[test]
    fn a_pane_that_gets_shorter_keeps_point_in_it_unless_it_was_already_out_of_sight() {
        let mut ed = wrapped();
        let pane = ed.view.pane;
        ed.apply(EditorCommand::ScrollTo(0, 0));
        let last = ed.rows_fwd(0, 0, pane.rows - 1).0;
        ed.apply(EditorCommand::MoveTo(ed.buffer.line_start(last)));
        assert_eq!(ed.top(), (0, 0));
        ed.set_pane(Pane { rows: pane.rows / 2, ..pane });
        assert!(ed.point_shown(ed.cursor_rows(), ed.top()), "point went off the bottom");
        let top = ed.top();
        ed.set_pane(pane);
        assert_eq!(ed.top(), top, "nothing moves when there is more room");
        // Out of sight by the wheel: not dragged back by a window's edge.
        ed.set_top((0, 0));
        ed.buffer.cursor = ed.buffer.line_start(ed.buffer.last_line());
        ed.set_pane(Pane { rows: pane.rows / 2, ..pane });
        assert_eq!(ed.top(), (0, 0));
    }

    #[test]
    fn a_hand_on_the_scroll_bar_puts_a_line_at_the_top_and_point_comes_along() {
        let mut ed = wrapped();
        let px = |ed: &Editor| sub_row_px(ed.view.scroll, ed.view.scroll_row, ed.view.scroll_px);
        ed.apply(EditorCommand::ScrollTo(12, 0));
        assert_eq!((ed.top(), px(&ed)), ((12, 0), 0));
        let line = ed.buffer.cursor_line_col().0;
        assert!((12..12 + ed.view.pane.rows).contains(&line), "point is at {line}, off the screen");
        // Part of the way into a line, and the same place again is the same view.
        let tall = ed.rows_of(12) as i32 * 20;
        for _ in 0..2 {
            ed.apply(EditorCommand::ScrollTo(12, 500));
            let down = ed.top().1 as i32 * 20 + px(&ed);
            assert_eq!((ed.top().0, down), (12, tall / 2));
        }
        // Past the end is the end, and back up is the start.
        ed.apply(EditorCommand::ScrollTo(100_000, 0));
        assert!(ed.top().0 <= ed.buffer.last_line());
        ed.apply(EditorCommand::ScrollTo(0, 0));
        assert_eq!((ed.top(), px(&ed)), ((0, 0), 0));
    }

    /// A pane with cells ten pixels wide, on `text`.
    fn pane(text: &str, cols: usize) -> Editor {
        let mut ed = Editor::new();
        ed.buffer = Buffer::from_str(text);
        ed.settings.line_overflow = LineOverflow::Wrap;
        ed.view.wrap_cols = cols;
        ed.view.pane = Pane { rows: 10, text_w: cols as i32 * 10, cell_w: 10, line_h: 20, ascent: 15, ..Default::default() };
        ed
    }

    /// A picture of a letter is 14 pixels in two cells of 10, and the comma after it is
    /// drawn against it and not where the third cell starts.
    #[test]
    fn text_closes_up_to_a_picture_in_it() {
        let mut ed = pane("a $x$, b  c", 40);
        ed.add_image(9, Image { width: 14, height: 12, depth: 0, rgba: vec![0; 14 * 12 * 4] });
        let ov = ed.make_overlay(2, 5);
        ed.apply(EditorCommand::Overlay(OverlayEdit::Image(ov, Some(9))));
        let laid = ed.laid(0).unwrap();
        let text: String = laid.cells.iter().map(|c| c.0).collect();
        let col = |c: char| text.chars().position(|d| d == c).unwrap();
        assert_eq!((col(','), laid.x(0, 2)), (4, 20), "the picture itself is on the grid");
        assert_eq!(laid.x(0, col(',')), 34);
        assert_eq!(laid.x(0, col('b')), 54);
        // Two blanks are what the columns of a table are made of.
        assert_eq!(laid.x(0, col('c')), col('c') as i32 * 10);
        // The mouse finds what is drawn there, by the same arithmetic.
        for c in [',', 'b', 'c'] {
            assert_eq!(laid.col_at(0, laid.x(0, col(c)) + 3), col(c));
        }
    }

    /// The second row of an item starts where its first letter does, and has that many
    /// fewer columns to break at.
    #[test]
    fn the_rows_of_a_hanging_line_start_under_its_text() {
        let mut ed = pane("- one two three four", 10);
        let ov = ed.make_overlay(0, 1);
        let rows = |ed: &Editor| -> Vec<(i32, String)> {
            let laid = ed.laid(0).unwrap();
            (0..laid.breaks.len())
                .map(|r| {
                    let (from, to) = wrap_row_range(&laid.breaks, r, laid.cells.len());
                    (laid.shift(r), laid.cells[from..to].iter().map(|c| c.0).collect::<String>().trim_end().to_string())
                })
                .collect()
        };
        ed.apply(EditorCommand::Overlay(OverlayEdit::Hang(ov, Some(2))));
        let text = |s: &str| s.to_string();
        assert_eq!(rows(&ed), [(0, text("- one two")), (20, text("three")), (20, text("four"))]);
        // Not when there would be nothing left to write in.
        ed.apply(EditorCommand::Overlay(OverlayEdit::Hang(ov, Some(6))));
        assert_eq!(rows(&ed)[1].0, 0);
    }
}

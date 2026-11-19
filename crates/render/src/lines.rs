//! The arithmetic of a line, testable with no window: the text rectangle of a
//! pane, wrapping and truncation, folds, the gutter, overlays and type scale,
//! and the rows an image grows its line by.

use super::*;

/// The text rectangle inside a pane: everything above its modeline, inset by
/// [`PAD`] and, when `measure` is positive, narrowed to that many pixels and
/// centred in what is left.
///
/// Returned as the *text* rectangle rather than the whole remainder so the row
/// count and the drawing loop cannot disagree about the inset.
///
/// **The measure is applied here and nowhere else**, and that is the whole
/// design of it. `visible_cols`, the wrap points, the block cursor, the
/// relative gutter and the click-to-offset map in [`offset_at`] all take their
/// geometry from this rectangle, so narrowing it moves every one of them
/// together. Centring by shifting the glyphs at draw time instead would have
/// left the mouse and the wrap points reading the pane's full width — which is
/// the bug `olivetti-mode` spent years having.
///
/// The modeline is deliberately *not* narrowed: it belongs to the window rather
/// than to the page, and a status bar floating in the middle of a pane reads as
/// a second document rather than as a frame around the first.
pub(crate) fn doc_rect(pane: Area, status_h: i32, measure: i32) -> Area {
    let modeline = modeline_rect(pane, status_h);
    let avail = (pane.w - 2 * PAD).max(0);
    // A measure wider than the pane is not an error and must not become a
    // negative inset — it simply means the pane is the narrower constraint.
    let w = match measure {
        m if m > 0 => m.min(avail),
        _ => avail,
    };
    Area {
        x: pane.x + PAD + (avail - w) / 2,
        y: pane.y + PAD,
        w,
        h: (pane.h.max(0) - modeline.h - PAD).max(0),
    }
}

/// How many whole cells fit in the document area of `pane` — the arithmetic
/// behind [`Renderer::terminal_grid`], as a free function so it can be tested
/// against [`doc_rect`] without a window to open.
///
/// `measure` is 0 because [`Renderer::draw_terminal`] is called with 0: a
/// terminal is a grid the child owns, so `text-width` does not narrow it the
/// way it narrows a document.
pub(crate) fn terminal_grid(cell_w: i32, line_h: i32, set: &Settings, pane: Area) -> (usize, usize) {
    let doc = doc_rect(pane, modeline_h(line_h, set), 0);
    let cols = (doc.w / cell_w.max(1)).max(1) as usize;
    let rows = (doc.h / line_h.max(1)).max(1) as usize;
    (cols, rows)
}

/// The measure in pixels, from the columns this *buffer* is held to and the
/// font's cell.
///
/// Columns rather than pixels is the setting's whole point — see
/// [`Settings::text_width`] — so this is the one place the two units meet, and
/// every caller of [`doc_rect`] that draws a *document* goes through it.
///
/// The buffer's own measure wins over the editor's, exactly as `gutter_w` takes
/// the buffer's own gutter: a measure is drawn per *pane*, and two panes
/// routinely show different kinds of thing. Reading only the setting here is
/// what made focusing a terminal in a split un-centre the org document beside
/// it — nothing about that pane had changed but the one global number it was
/// measured by. See [`Buffer::text_width`].
pub(crate) fn measure_px(buf: &Buffer, set: &Settings, cell_w: i32) -> i32 {
    buf.text_width.unwrap_or(set.text_width) as i32 * cell_w.max(1)
}

/// Document lines that fit in a pane — the window's `viewport_lines`.
///
/// Zero for a pane too short to show one: the modeline is still drawn, the text
/// just has nowhere to go. Core clamps this with `.max(1)` wherever it divides
/// by it, so an honest zero is safe and a lie about one row is not.
pub(crate) fn doc_lines(pane: Area, status_h: i32, line_h: i32) -> usize {
    // No measure: it only ever insets horizontally, and this is a question
    // about height. Passing one would be an invitation to believe otherwise.
    (doc_rect(pane, status_h, 0).h / line_h.max(1)).max(0) as usize
}

/// Whole columns that fit in `w` pixels. Long lines are cut here rather than
/// drawn and clipped, so a 10k-character line costs one pane's worth of blits.
pub(crate) fn visible_cols(w: i32, cell_w: i32) -> usize {
    (w.max(0) / cell_w.max(1)) as usize
}

/// (line, column) of an arbitrary char offset. `Buffer::cursor_line_col` reads
/// the buffer's own cursor, which is only the *focused* window's.
pub(crate) fn line_col(buf: &Buffer, cursor: usize) -> (usize, usize) {
    let c = cursor.min(buf.len_chars());
    let line = buf.text.char_to_line(c);
    (line, c - buf.line_start(line))
}

// --- line overflow ---------------------------------------------------------
//
// Everything below counts *display cells*, never source chars and never bytes:
// a tab is several cells and a `→` is one, so wrapping on anything else puts
// the break in the wrong place (or, for bytes, mid-codepoint).

/// The cell range `[start, end)` shown on each display row of a line, in order.
/// Truncation takes the first of these and nothing else.
///
/// Where the rows *are* is [`wrap_breaks`]'s answer and not this function's —
/// core's `j` and `k` read the same list, and a renderer that broke lines
/// somewhere else would draw the cursor where core does not think it is.
///
/// ponytail: a wide character whose first cell is the last column of a row is
/// still cut in half, because a break opportunity is a space and `漢漢漢` has
/// none. Ceiling: a CJK paragraph in a narrow pane. Upgrade path is the UAX #14
/// note on `wrap_breaks`, which subsumes this.
pub(crate) fn wrap_rows(breaks: &[usize], len: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
    (0..breaks.len()).map(move |r| wrap_row_range(breaks, r, len))
}

/// Column of the truncation marker for a line of `len` cells in `cols`
/// columns, or `None` when the whole line is visible.
///
/// A line that exactly fills the pane is *not* marked: the marker claims there
/// is more text, and it costs a column to say so, so saying it falsely is worse
/// than staying quiet.
pub(crate) fn truncation_marker(len: usize, cols: usize) -> Option<usize> {
    (cols > 0 && len > cols).then(|| cols - 1)
}

/// The part of display-cell range `sel` that lands on row `[rs, re)`, as
/// columns within that row — `None` when it misses the row entirely.
///
/// Clipped to the row's own end and not to `cols`, which is what stops a
/// selection running off the pane *and*, since the rows stopped being uniform,
/// what stops it running past a short row into the whitespace beside it: the
/// range may extend one cell past the line's last character (the newline a
/// linewise selection swallows) and a row's range is unbounded to the right
/// until it is cut here.
pub(crate) fn row_span(sel: (usize, usize), rs: usize, re: usize) -> Option<(usize, usize)> {
    let (a, b) = (sel.0.max(rs), sel.1.min(re));
    (b > a).then(|| (a - rs, b - rs))
}

/// (row, column) of a cursor on display cell `vc` of a line whose rows start at
/// `breaks`, in a pane `cols` wide.
///
/// The cursor may sit one cell *past* the last character — insert mode at end
/// of line — and on a line ending exactly at the pane's edge that cell is the
/// first column of a row this line does not own. Emacs opens a continuation row
/// for it; we park it on the trailing margin of the last row the line does own,
/// one cell left of where Emacs draws it and, more importantly, inside the
/// pane. Truncated lines (one row) land there too: with no horizontal scrolling
/// there is nowhere else to say "the cursor is off to the right".
pub(crate) fn cursor_pos(vc: usize, breaks: &[usize], len: usize, cols: usize) -> (usize, usize) {
    if cols == 0 {
        return (0, 0);
    }
    // Past the line's last cell: the trailing margin of the last row, as above.
    // Asked before the row lookup because `wrap_row_of` would answer the last
    // row anyway and then subtract the wrong start.
    if vc > len {
        return (breaks.len().saturating_sub(1), cols);
    }
    let r = wrap_row_of(breaks, vc);
    let (start, _) = wrap_row_range(breaks, r, len);
    ((r).min(breaks.len().saturating_sub(1)), (vc - start).min(cols))
}

/// Buffer lines that fit in `rows` display rows, given each line's row count in
/// `heights` counting down from the first visible line — the window's
/// `viewport_lines`.
///
/// When the buffer ends with the pane not full, the slack is topped up from
/// `above` — the lines *before* the first visible one, nearest first. Core
/// clamps `scroll` against this number (`len_lines - viewport_lines` is the
/// furthest it will scroll), so a count that simply shrank at the end of the
/// file would let the view scroll past it.
///
/// Topping up **by line and not by row** is the whole of the correction here.
/// The slack used to be charged one line per leftover row, which is exact while
/// every line is one row tall and a lie the moment one is not: stepping back
/// four lines to fill four rows adds *more* than four rows when one of them
/// wraps, so the clamp dragged the view up past the end of the file and the last
/// line went off the bottom — and stayed off, since a full window reports no
/// slack to correct itself with. Counting the lines that actually fill those
/// rows makes `len_lines - viewport_lines` the exact scroll at which the last
/// line sits on the bottom row, which is what core has always believed it was.
///
/// A single line taller than the whole pane still reports 1, which is what keeps
/// scrolling able to step over it.
///
/// A height of **0** is a folded line, and is the reason this adds `h` rather
/// than `h.max(1)`: such a line spans a buffer line and occupies no row, so it
/// has to be counted as a line — or `scroll` could never step over a fold — and
/// must not be charged a row.
pub(crate) fn lines_in_rows(
    heights: impl IntoIterator<Item = usize>,
    above: impl IntoIterator<Item = usize>,
    rows: usize,
) -> usize {
    let (mut used, mut lines) = (0usize, 0usize);
    for h in heights.into_iter().chain(above) {
        if used >= rows {
            break;
        }
        used += h;
        lines += 1;
    }
    lines
}

/// [`lines_in_rows`] for a real buffer. Only the visible lines are expanded —
/// the iterator is lazy and the count stops as soon as the pane is full — so a
/// 10k-line file costs one screenful, same as drawing it.
pub(crate) fn visible_lines(
    m: Metrics,
    buf: &Buffer,
    scroll: usize,
    rows: usize,
    text_w: i32,
    set: &Settings,
) -> usize {
    let wrap = zemacs_core::wraps(buf, set);
    // Truncation with nothing folded and nothing typeset is one row per line,
    // and the general path below would agree with it more slowly. A fold, a
    // scale, a prefix and an image each break that identity — the first by
    // removing rows, the second and fourth by claiming extra ones, the third by
    // narrowing the line into an earlier wrap — which is why this is not simply
    // the overflow mode.
    if !wrap && !buf.overlays().iter().any(reshapes_lines) {
        return rows;
    }
    let rows_of = |l| line_rows(m, buf, l, text_w, wrap, set.tab_width);
    // The second range is walked only when the file ends before the pane is
    // full, and then only far enough to fill it — see [`lines_in_rows`], which is
    // where the reason it counts lines rather than rows is written down.
    lines_in_rows(
        (scroll..buf.len_lines()).map(rows_of),
        (0..scroll).rev().map(rows_of),
        rows,
    )
}

/// Whether an overlay can make a line occupy a different number of rows than its
/// text alone would. The one predicate [`visible_lines`] skips its whole slow
/// path on, so anything added to [`LineBox`] belongs here too — and so does
/// `image`, which is not in [`LineBox`] at all but claims rows just the same
/// (see [`image_tall`]). Leaving it out is what let a truncating pane holding a
/// display equation take the fast path and report the pane's full height.
pub(crate) fn reshapes_lines(o: &Overlay) -> bool {
    o.fold || o.scale.is_some() || o.line_prefix.is_some() || o.image.is_some()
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
/// The final `max` is [`Renderer::draw_document`]'s `need`, spelled the same
/// way, and it is the whole of what used to make a pane report more lines than
/// it drew: the draw loop grew a line to hold its equation and this did not.
pub(crate) fn line_rows(
    m: Metrics,
    buf: &Buffer,
    l: usize,
    text_w: i32,
    wrap: bool,
    tab_width: usize,
) -> usize {
    let start = buf.line_start(l);
    if fold_hiding(buf.overlays(), start).is_some() {
        return 0;
    }
    let b = line_box(
        &line_style(buf.overlays(), start, start + buf.line_len(l)),
        text_w,
        m.cell_w,
    );
    let visual = match wrap {
        true => wrap_breaks(&line_cells(buf, l, tab_width), b.cols).len(),
        false => 1,
    };
    (visual * b.tall).max(image_tall(m, buf, l))
}

/// Visual rows of a line the draw loop actually walks, given the `fits` display
/// rows it was granted, the `tall` display rows one visual row of it costs, and
/// the `text_rows` its own text occupies.
///
/// Two clamps, and the second is the one worth a function. Rows that *begin*
/// inside the pane is the first: the last of them may overhang the bottom edge
/// and is clipped there, the same trade a tall image already makes.
///
/// The second is that a line never gets more visual rows than its text has, and
/// it is load-bearing rather than tidy. `fits` comes from a `max` with the rows
/// an *image* on the line claimed, so a tall fragment on a **truncated** line
/// used to buy row 1 and row 2 of a line the pane had already decided to cut at
/// row 0. The loop then sliced `cells[rs .. rs + shown]` on those rows with a
/// `shown` the truncation marker had pinned at `cols - 1` — past the end of any
/// line only a little wider than the pane, and a panic rather than a smear.
///
/// It is also the only reading under which the three row counts agree:
/// [`line_rows`] and [`offset_at`] both spend one visual row on a truncated line
/// whatever is drawn on it, so a click and a scroll clamp already believed this.
pub(crate) fn drawn_rows(fits: usize, tall: usize, text_rows: usize) -> usize {
    fits.div_ceil(tall.max(1)).min(text_rows.max(1))
}

/// The cells of buffer line `l`. The renderer's one entry into
/// [`zemacs_core::display`], and the same call `Editor::line_cells` makes — `j`
/// and the glyph it lands on have to be laid out by the same function.
///
/// Overlays included, which is what a click and a row count both need: a heading
/// whose stars became one bullet is shorter than its text, so the character
/// under the pointer and the row a wrapped line ends on are both decided after
/// the substitution. The draw loop does not come through here only because it
/// also has images, which need a cell width in pixels.
pub(crate) fn line_cells(buf: &Buffer, l: usize, tab_width: usize) -> Vec<(char, usize)> {
    let start = buf.line_start(l);
    let end = start + buf.line_len(l);
    let text = buf.slice_string(start, end);
    zemacs_core::display::line_cells(&text, tab_width, buf.overlays(), start, end)
}

/// What the gutter says beside buffer line `line`.
///
/// Absolute is the buffer line number; relative is the distance in **buffer
/// lines** from the cursor's, and the cursor's own line keeps its absolute
/// number — vim's `number relativenumber` pair, and Emacs'
/// `display-line-numbers-current-absolute`.
///
/// It used to count *visual rows*, on the argument that `j` and `k` move by row
/// here, so `3j` should land on the row labelled 3. That argument is correct and
/// the result was still wrong, because it made the gutter unreadable at exactly
/// the moment it had the most to say: a wrapped line got a number on every one
/// of its rows, so one line of prose showed three descending numbers and looked
/// like three lines. Worse, a wrapped line *containing the cursor* showed its
/// absolute number on one row and a relative number on the others — the same
/// line labelled two different things.
///
/// One number per line, then, and the continuation rows stay blank in both
/// modes. What it costs is real and small: with wrapping on, `3j` may land
/// somewhere other than the line labelled 3, because the count is of lines and
/// the motion is of rows. Wrapping is off in every code buffer, and counted
/// jumps are not how anyone reads prose.
///
/// ponytail: Emacs makes this a choice — `display-line-numbers-type` is `t`,
/// `'relative` or `'visual`, and the old behaviour was `'visual`. If someone
/// wants it back, that is the setting to add, not a second numbering rule.
pub(crate) fn gutter_number(line: usize, cur_line: usize, relative: bool) -> usize {
    match relative && line != cur_line {
        true => line.abs_diff(cur_line),
        false => line + 1,
    }
}

/// Digits reserved for the line-number gutter. Sized from the whole file so the
/// text column does not shift as you scroll into four-digit territory.
pub(crate) fn gutter_digits(buf: &Buffer) -> usize {
    buf.len_lines().to_string().len().max(3)
}

/// Whether `buf` shows a line-number gutter at all.
///
/// The buffer decides, falling back to the editor. Per buffer because the
/// gutter is drawn per *pane*: an org file and a source file side by side want
/// different answers, and a single editor-wide flag can only give them the same
/// one — whichever mode was entered last.
///
/// The two kinds are not a policy anyone configures. A dashboard is a menu and a
/// terminal's rows are a grid the shell owns; neither has buffer lines to
/// number, so neither is a decision Lisp should have to remember to make.
///
/// **Its own function because two loops ask it**, and they used to ask it
/// differently: [`gutter_w`] reserved the columns from *this* answer while the
/// draw loop decided whether to write a number from `settings.line_numbers`
/// alone. On the config we ship — `(set-line-numbers t)` plus
/// `(set-no-gutter-modes '("org-mode" …))` — those two disagree on every org
/// buffer, which reserved no columns and then printed the numbers into the first
/// three of the text.
/// `pub` for a third caller that does not draw: `--control`'s `screen` renders
/// the panes as text and has to agree with the two loops here about whether
/// there is a number column, or it reports a gutter the editor is not showing.
/// Exported rather than restated for the reason the paragraph above gives — the
/// last time this rule existed in two places they disagreed on every org buffer.
pub fn gutter_on(buf: &Buffer, set: &Settings) -> bool {
    match buf.kind {
        BufferKind::Dashboard | BufferKind::Terminal => false,
        _ => buf.line_numbers.unwrap_or(set.line_numbers),
    }
}

/// Width of the line-number gutter in pixels — zero when they are off. Both the
/// row count and the drawing loop need it, and they must not disagree about how
/// many columns the text has left.
pub(crate) fn gutter_w(buf: &Buffer, set: &Settings, cell_w: i32) -> i32 {
    match gutter_on(buf, set) {
        true => (gutter_digits(buf) as i32 + 1) * cell_w,
        false => 0,
    }
}

// --- overlays --------------------------------------------------------------

/// The overlays touching `[start, end)`, clipped to it and rebased to
/// line-relative char offsets, in creation order.
///
/// A linear scan of the whole list per line. ponytail: the same ceiling
/// `zemacs_core::overlay` names — right for the tens of overlays a config makes
/// by hand, wrong for one per hit of a search, and the fix is on that side.
pub(crate) fn overlays_for_line<'a>(overlays: &'a [Overlay], start: usize, end: usize) -> Vec<OverlayRun<'a>> {
    overlays
        .iter()
        .filter(|o| on_line(o, start, end))
        .map(|o| (o.start.max(start) - start, o.end.min(end) - start, o))
        .collect()
}

/// The foreground and background in force at line-relative source char `src`,
/// each as the colour to use — `None` where no overlay claimed one.
///
/// Later beats earlier, and *per attribute*: an overlay that sets only a
/// background leaves an earlier one's foreground alone, which is what makes a
/// highlight and a face stack rather than fight.
///
/// A literal colour outranks a face name on the same overlay, per
/// [`Overlay::fg_rgb`] — a terminal's grid is the one producer that has no face
/// to name. The `HlKind`s come back too, because the *font* is picked from the
/// face and only the ink comes from here.
pub(crate) fn overlay_face(
    runs: &[OverlayRun],
    src: usize,
    theme: &Theme,
    fallback: [f32; 3],
) -> (Option<HlKind>, Option<[f32; 3]>, Option<[f32; 3]>) {
    let (mut face, mut fg, mut bg) = (None, None, None);
    for &(s, e, o) in runs {
        if s <= src && src < e {
            face = o.face.or(face);
            fg = o.fg_rgb.or_else(|| o.face.map(|k| theme.color(k, fallback))).or(fg);
            bg = o
                .bg_rgb
                .or_else(|| o.background.map(|k| theme.color(k, fallback)))
                .or(bg);
        }
    }
    (face, fg, bg)
}

/// Whether the text at line-relative source char `src` is set bold and italic,
/// with `base` — the style the theme gives the face in force there — underneath
/// the overlays.
///
/// [`overlay_face`]'s sibling, and separate from it on purpose: colour and
/// weight resolve by the same rule but are consumed at different moments — a
/// colour picks the `set_color_mod`, a weight picks the *face*, and only the
/// second can make the renderer open a font. Same tri-state, so `Some(false)`
/// from a later overlay takes an earlier one's bold off and `None` leaves it.
///
/// `base` is the bottom of that same stack rather than a separate thing OR'd on
/// at the end, and it has to be: the theme's face is the least specific claim
/// about this cell, so it is the one an overlay saying `normal` out loud gets to
/// overrule. `FaceStyle::default()` restores the old behaviour exactly, which is
/// what an unstyled face and an unfaced cell both pass.
pub(crate) fn overlay_emphasis(runs: &[OverlayRun], src: usize, base: FaceStyle) -> (bool, bool) {
    let (mut bold, mut italic) = (None, None);
    for &(s, e, o) in runs {
        if s <= src && src < e {
            bold = o.bold.or(bold);
            italic = o.italic.or(italic);
        }
    }
    (bold.unwrap_or(base.bold), italic.unwrap_or(base.italic))
}

/// The type sizes the renderer will ever open a face at, as percentages of the
/// body size. A `scale` from Lisp is snapped to the nearest of them.
///
/// **This list is the glyph cache's bound**, and that is why it is a list rather
/// than a range: a face is a `Font` plus a texture per character it has drawn,
/// so an editor that honoured `1.37×` literally would open a face and grow a
/// cache per distinct number any config ever passed. Four steps times four
/// styles is sixteen possible faces, and the two the editor draws almost
/// everything in are not even in this map (see [`Renderer::faces`]).
///
/// Snapping rather than clamping-and-rounding because the steps are not evenly
/// spaced: they are the sizes a document actually uses — body, a subheading, a
/// heading, a title — and a config asking for 1.4 wants the 1.5 rather than a
/// face of its own.
pub(crate) const SCALE_STEPS: [u16; 4] = [100, 125, 150, 200];

/// The step nearest `pct`. Out of range clamps to the ends, which is the honest
/// answer for `0.5×` (there is no smaller step: shrinking text is a separate
/// problem, since a cell narrower than the body's would make a *short* line and
/// nothing wants that) and for `4×` alike.
pub(crate) fn scale_step(pct: u16) -> u16 {
    *SCALE_STEPS
        .iter()
        .min_by_key(|s| s.abs_diff(pct))
        .expect("SCALE_STEPS is not empty")
}

/// A body-size measurement at `pct` of body size. One pixel minimum, since a
/// zero-wide cell is a division by zero two functions later.
pub(crate) fn scaled(v: i32, pct: u16) -> i32 {
    (v * pct as i32 / 100).max(1)
}

/// The line attributes in force on `[start, end)`.
///
/// Later beats earlier per attribute, as everywhere else here — *except* the
/// scale, which is a `max`. An overlay cannot shrink a line under another
/// overlay's type: the row height has to hold every run on the line, and a
/// last-wins rule would let a later 1× overlay clip a 2× one's glyphs into the
/// line below.
pub(crate) fn line_style<'a>(overlays: &'a [Overlay], start: usize, end: usize) -> LineStyle<'a> {
    let mut style = LineStyle::default();
    for o in overlays.iter().filter(|o| on_line(o, start, end)) {
        if let Some(s) = o.scale {
            style.scale = style.scale.max(scale_step(s));
        }
        style.background = o.line_background.or(style.background);
        if let Some(p) = &o.line_prefix {
            style.prefix = Some((p.as_str(), o.face));
        }
        if let Some(g) = &o.gutter {
            style.gutter = Some((g.as_str(), o.face));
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
pub(crate) fn line_box(style: &LineStyle, text_w: i32, cell_w: i32) -> LineBox {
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

/// Cells a bitmap `width` pixels across reserves. At least one, so an image
/// narrower than a cell still hides the character it replaced.
pub(crate) fn image_cells(width: u32, cell_w: i32) -> usize {
    (width as usize).div_ceil(cell_w.max(1) as usize).max(1)
}

/// Display rows a bitmap needs, under the rule that its baseline lands on the
/// baseline of the *last* of them.
///
/// The vertical twin of [`image_cells`], and the only reason a row's height is
/// not a constant. One row already offers `ascent` pixels above the baseline —
/// which is every inline fragment, since `$x_1$` is set at the text's own size —
/// and anything taller than that buys whole further rows above it. `depth` is
/// the part that hangs *below* the baseline and is therefore free: it lands in
/// the last row's descender space, exactly where a `g` puts its tail.
pub(crate) fn image_rows(height: u32, depth: u32, line_h: i32, ascent: i32) -> usize {
    let above = (height as i32 - depth as i32).max(0) - ascent;
    1 + (above.max(0) as usize).div_ceil(line_h.max(1) as usize)
}

/// Display rows buffer line `l` must own because of the bitmaps on it — one
/// when there are none, which is every line of every file nobody has typeset.
///
/// **The one answer, asked by all four loops that spend rows.** It was written
/// out inside [`Renderer::draw_document`] and nowhere else, so the draw pass
/// grew a line to hold a display equation while [`line_rows`], [`visible_lines`]
/// and [`offset_at`] still charged it the rows its text alone needed. What that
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
/// ponytail: a linear scan of the buffer's overlays per line, on top of the
/// three [`line_rows`] already makes (`fold_hiding`, `line_style`,
/// `line_cells`). Measured in `docs/boundary.org`: ≈7×10⁻⁵ ms per overlay per
/// frame per scan, so a fourth is 0.03 ms a frame at the two dozen overlays a
/// config makes by hand and 0.2 ms at the few thousand org-modern makes for a
/// long file. The `has_images` guard is what keeps that off every session that
/// has never rasterised anything, which is nearly all of them; the real upgrade
/// path is the one that crate names — an overlay list sorted by `start`, so a
/// line is binary-searched instead of scanned.
pub(crate) fn image_tall(m: Metrics, buf: &Buffer, l: usize) -> usize {
    if !m.editor.has_images() {
        return 1;
    }
    let start = buf.line_start(l);
    let end = start + buf.line_len(l);
    let mut tall = 1usize;
    for o in buf.overlays().iter().filter(|o| on_line(o, start, end)) {
        // A continuation row: the bitmap is the earlier line's, and this row is
        // one of the blank ones the substitution left behind.
        if o.start < start {
            continue;
        }
        let Some(img) = o.image.and_then(|i| m.editor.image(i)) else {
            continue; // no bitmap yet — the `display` string has the say, and it
                      // is text, so `line_cells` has already counted it
        };
        // The continuation rows the source lines became — but only the ones
        // still *drawn*. A preview of a `\begin{align}` folds its own rows
        // away, and a hidden row buys no height: counting it here is what let
        // the equation's lower half paint over the heading beneath it.
        let last = buf.text.char_to_line(o.end.saturating_sub(1));
        let blanked = (l + 1..=last)
            .filter(|&k| fold_hiding(buf.overlays(), buf.line_start(k)).is_none())
            .count();
        let want = image_rows(img.height, img.depth, m.line_h, m.ascent);
        tall = tall.max(want.saturating_sub(blanked).max(1));
    }
    tall
}

/// Highlight runs covering `[start, end)`, clipped to it and rebased to
/// line-relative char offsets.
///
/// `from` is a monotonic cursor into the (sorted) span list — pass the returned
/// value to the next line so the whole frame walks `highlights` once. It only
/// advances past spans that end before this line, so a span straddling a line
/// boundary is still seen by the next call.
pub(crate) fn spans_for_line(
    spans: &[Span],
    from: usize,
    start: usize,
    end: usize,
) -> (usize, Vec<(usize, usize, HlKind)>) {
    let mut next = from;
    while next < spans.len() && spans[next].end <= start {
        next += 1;
    }
    let mut out = Vec::new();
    let mut j = next;
    while j < spans.len() && spans[j].start < end {
        let (s, e) = (spans[j].start.max(start), spans[j].end.min(end));
        if s < e {
            out.push((s - start, e - start, spans[j].kind));
        }
        j += 1;
    }
    (next, out)
}

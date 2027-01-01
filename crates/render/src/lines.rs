//! The arithmetic of a line, testable with no window: the text rectangle of a
//! pane, wrapping and truncation, folds, the gutter, overlays and type scale,
//! and the rows an image grows its line by.

use super::*;

/// What a pane keeps round its text, in pixels: the modeline under it, and the
/// margins. One value, handed to everything that has to agree about where the
/// text is, so that a margin a theme changes cannot reach the drawing and miss
/// the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rim {
    /// The modeline's height.
    pub foot: i32,
    /// Left and right of the text.
    pub side: i32,
    /// Above it. There is none below: the text runs down to the modeline, whose
    /// own edge is margin enough, and the row that does not fit is left out.
    pub top: i32,
}

impl Rim {
    /// None at all: what a part of a page that holds a text has.
    pub(crate) const NONE: Rim = Rim { foot: 0, side: 0, top: 0 };

    /// The look's margins, over a modeline `foot` high.
    ///
    /// Less of it above than beside, once it is more than a sliver: a page is set
    /// in from its sides, and the same again over its first line only pushes the
    /// text down.
    pub(crate) fn new(set: &Settings, density: f32, foot: i32) -> Rim {
        let px = |points: i32| (points as f32 * density).round() as i32;
        let side = set.look.air(set.look.page_margin);
        Rim { foot, side: px(side), top: px(side.min(8 + (side - 8).max(0) / 3)) }
    }
}

impl Renderer {
    /// The [`Rim`] of every pane under these settings.
    pub(crate) fn rim(&self, set: &Settings) -> Rim {
        Rim::new(set, self.density, self.status_h(set))
    }
}

/// The text rectangle inside a pane: everything above its modeline, inside the
/// margins of `rim` and, when `measure` is positive, narrowed to that many pixels
/// and centred in what is left.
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
pub(crate) fn doc_rect(pane: Area, rim: Rim, measure: i32) -> Area {
    let modeline = modeline_rect(pane, rim.foot);
    let avail = (pane.w - 2 * rim.side).max(0);
    // A measure wider than the pane is not an error and must not become a
    // negative inset — it simply means the pane is the narrower constraint.
    let w = match measure {
        m if m > 0 => m.min(avail),
        _ => avail,
    };
    Area {
        x: pane.x + rim.side + (avail - w) / 2,
        y: pane.y + rim.top,
        w,
        h: (pane.h.max(0) - modeline.h - rim.top).max(0),
    }
}

/// How many whole cells fit in the document area of `pane` — the arithmetic
/// behind [`Renderer::terminal_grid`], as a free function so it can be tested
/// against [`doc_rect`] without a window to open.
///
/// `measure` is 0 because [`Renderer::draw_terminal`] is called with 0: a
/// terminal is a grid the child owns, so `text-width` does not narrow it the
/// way it narrows a document.
pub(crate) fn terminal_grid(cell_w: i32, line_h: i32, rim: Rim, pane: Area) -> (usize, usize) {
    let doc = doc_rect(pane, rim, 0);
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
    if buf.in_page() {
        return 0; // the page's to say, which has given it its box
    }
    buf.text_width.unwrap_or(set.text_width) as i32 * cell_w.max(1)
}

/// Document lines that fit in a pane — the window's `viewport_lines`.
///
/// Zero for a pane too short to show one: the modeline is still drawn, the text
/// just has nowhere to go. Core clamps this with `.max(1)` wherever it divides
/// by it, so an honest zero is safe and a lie about one row is not.
pub(crate) fn doc_lines(pane: Area, rim: Rim, line_h: i32) -> usize {
    // No measure: it only ever insets horizontally, and this is a question
    // about height. Passing one would be an invitation to believe otherwise.
    (doc_rect(pane, rim, 0).h / line_h.max(1)).max(0) as usize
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
    (scroll, scroll_row): (usize, usize),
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
    if !wrap && !buf.is_sheet() && !buf.overlays().iter().any(reshapes_lines) {
        return rows;
    }
    // The top line may start partway down: the rows above the edge are not
    // spent in this pane.
    let hidden = hidden_rows(m, buf, scroll, text_w, wrap, set.tab_width, scroll_row);
    let rows_of = |l| {
        line_rows(m, buf, l, text_w, wrap, set.tab_width) - if l == scroll { hidden } else { 0 }
    };
    // The second range is walked only when the file ends before the pane is
    // full, and then only far enough to fill it — see [`lines_in_rows`], which is
    // where the reason it counts lines rather than rows is written down.
    lines_in_rows(
        (scroll..buf.len_lines()).map(rows_of),
        (0..scroll).rev().map(|l| line_rows(m, buf, l, text_w, wrap, set.tab_width)),
        rows,
    )
}

/// Whether an overlay can make a line occupy a different number of rows than its
/// text alone would. The one predicate [`visible_lines`] skips its whole slow
/// path on, so anything added to [`LineBox`] belongs here too — and so does
/// `image`, which is not in [`LineBox`] at all but claims rows just the same
/// (see [`lay_out`](zemacs_core::rows::lay_out)). Leaving it out is what let a
/// truncating pane holding a display equation take the fast path and report the
/// pane's full height.
pub(crate) fn reshapes_lines(o: &Overlay) -> bool {
    o.fold
        || o.hide != Hide::No
        || o.scale.is_some()
        || o.line_prefix.is_some()
        || o.panel.is_some()
        || o.image.is_some()
        || o.film.is_some()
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
        _ if buf.in_page() => false,
        _ => buf.line_numbers.unwrap_or(set.line_numbers),
    }
}

/// Width of the line-number gutter in pixels — zero when they are off. Both the
/// row count and the drawing loop need it, and they must not disagree about how
/// many columns the text has left.
pub(crate) fn gutter_w(buf: &Buffer, set: &Settings, cell_w: i32) -> i32 {
    match gutter_on(buf, set) {
        true => gutter_digits(buf) as i32 * cell_w + gutter_gap(set, cell_w),
        false => 0,
    }
}

/// The air between the numbers and the text, which two things live in: a mark on
/// the line, in the first cell of it, and git's bar, hard against the text.
fn gutter_gap(set: &Settings, cell_w: i32) -> i32 {
    set.look.air(2 * cell_w)
}

// --- overlays --------------------------------------------------------------

/// The overlays touching `[start, end)`, clipped to it and rebased to
/// line-relative char offsets, in creation order.
///
/// `overlays` is what [`Buffer::overlays_on`] says is on the line; which of them
/// count, at a line's two ends, is [`on_line`]'s to say.
pub(crate) fn overlays_for_line<'a>(
    overlays: impl IntoIterator<Item = &'a Overlay>,
    start: usize,
    end: usize,
) -> Vec<OverlayRun<'a>> {
    overlays
        .into_iter()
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

/// Whether the text at line-relative source char `src` has a rule under it, and
/// one through it.
pub(crate) fn overlay_rules(runs: &[OverlayRun], src: usize) -> (bool, bool) {
    let on = runs.iter().filter(|&&(s, e, _)| s <= src && src < e);
    on.fold((false, false), |(u, s), (_, _, o)| (u || o.underline, s || o.strike))
}

/// The face of the wavy line under the text there, the newest overlay's that has one.
pub(crate) fn overlay_wave(runs: &[OverlayRun], src: usize) -> Option<HlKind> {
    runs.iter().rev().find(|&&(s, e, o)| s <= src && src < e && o.wave.is_some()).and_then(|(_, _, o)| o.wave)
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

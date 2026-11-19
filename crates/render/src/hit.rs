//! Pointing: what a click, a wheel notch, a modeline click, a gutter click or a
//! context-menu click landed on, from the same arithmetic the frame was drawn
//! with.

use super::*;

impl Renderer {
    // --- pointing ----------------------------------------------------------

    /// The window a click at `(x, y)` landed in, and the buffer offset under
    /// the pointer.
    ///
    /// The inverse of [`Renderer::draw_document`]'s row loop, and it has to
    /// live next to it: every step from a pixel to a character goes through a
    /// layout fact core cannot see. The gutter's width depends on the font;
    /// where a line breaks depends on the pane's width; a folded line occupies
    /// no row at all; a wrapped one occupies several; and a tab or a CJK glyph
    /// occupies several *cells* per character. Core knows none of that, which
    /// is why the event loop cannot do this arithmetic itself and why the
    /// answer comes back as an offset rather than as a (line, column).
    ///
    /// `None` when the click was on a divider, or in a pane showing something
    /// that is not buffer text — the dashboard and a terminal both draw rows
    /// that no rope position corresponds to.
    pub fn click_target(
        &self,
        editor: &Editor,
        frame_index: usize,
        x: i32,
        y: i32,
    ) -> Option<(zemacs_core::frame::WindowId, usize)> {
        let area = area_rect(area_of(self.content_area()));
        let status_h = modeline_h(self.line_h, &editor.settings);
        let frame = editor.frames.get(frame_index)?;
        let p = frame.panes(area).into_iter().find(|p| p.rect.contains(x, y))?;
        let win = frame.window(p.window)?;
        let buf = editor.buffer_by_id(win.buffer)?;
        if matches!(buf.kind, BufferKind::Dashboard | BufferKind::Terminal) {
            return None;
        }

        // In the pane's own units, not the editor's: a click has to land on the
        // character the eye is over, and in a zoomed window that character is
        // wider and taller than the body cell. Passing the unscaled metrics here
        // is the one way this could disagree with what was drawn, since the draw
        // loop and this function are otherwise the same arithmetic twice.
        let zoom = win.zoom.max(100);
        let m = Metrics {
            editor,
            cell_w: scaled(self.cell_w, zoom),
            line_h: scaled(self.line_h, zoom),
            ascent: self.ascent,
        };
        let at = offset_at(m, buf, win, &editor.settings, area_of(p.rect), status_h, x, y);
        Some((p.window, at))
    }

    /// Buffer lines worth `rows` display rows, up (`rows < 0`) or down from the
    /// pane's current scroll. `None` when the pointer is over no pane.
    ///
    /// The wheel's whole problem, and it is an org one: `Editor::scroll` counts
    /// *buffer* lines and a wrapped paragraph is one of those and eight rows on
    /// screen. So a notch that meant three rows in a code file threw three
    /// paragraphs past you in prose — the one mode that wraps by default — and
    /// the same is true of a scaled heading and of a display equation, which
    /// each own more rows than they have lines.
    ///
    /// Never zero: a notch that moved nothing would make the wheel dead against
    /// a single line taller than the step, which is exactly a big equation.
    ///
    /// The honest fix is a scroll position that is a row rather than a line, and
    /// it is a change to every clamp in core. ponytail: this converts at the one
    /// place a notch enters instead, so `scroll` stays a line everywhere and the
    /// *gesture* is in rows. The ceiling is a line taller than one notch — the
    /// wheel steps over it whole rather than through it. Upgrade path is
    /// `(line, row)` in `Editor::scroll`.
    pub fn scroll_step(
        &self,
        editor: &Editor,
        frame_index: usize,
        x: i32,
        y: i32,
        rows: i32,
    ) -> Option<i32> {
        let area = area_rect(area_of(self.content_area()));
        let status_h = modeline_h(self.line_h, &editor.settings);
        let frame = editor.frames.get(frame_index)?;
        let p = frame.panes(area).into_iter().find(|p| p.rect.contains(x, y))?;
        let win = frame.window(p.window)?;
        let buf = editor.buffer_by_id(win.buffer)?;
        let set = &editor.settings;
        let wrap = zemacs_core::wraps(buf, set);
        // Nothing on this line can own more than one row, so a notch is already
        // its own answer. The same fast path `visible_lines` takes, and for the
        // same reason: this runs per wheel event.
        if !wrap && !buf.overlays().iter().any(reshapes_lines) {
            return Some(rows);
        }
        // The pane's own units, as in `click_target`: a zoomed window has taller
        // rows, so a notch crosses fewer lines in it.
        let zoom = win.zoom.max(100);
        let m = Metrics {
            editor,
            cell_w: scaled(self.cell_w, zoom),
            line_h: scaled(self.line_h, zoom),
            ascent: self.ascent,
        };
        let pane = area_of(p.rect);
        let doc = doc_rect(pane, status_h, measure_px(buf, set, m.cell_w));
        let text_w = doc.w - gutter_w(buf, set, m.cell_w);
        let rows_of = |l| line_rows(m, buf, l, text_w, wrap, set.tab_width);
        Some(scroll_lines_for_rows(rows_of, win.scroll, buf.len_lines(), rows))
    }

    /// The modeline segment under the pointer: which pane's, the template it was
    /// drawn from, and the text it expanded to. `None` when the pointer is not
    /// on a modeline, or is on a bare stretch of one.
    ///
    /// The template is the identity and the text is the payload, which is what
    /// makes this answerable in Lisp at all: `●` and `◈` are two glyphs a config
    /// chose, and the strip is a list of `%`-code templates a config wrote, so
    /// the only stable name for "the unsaved-changes segment" is `" %+"` itself.
    /// Same division of labour as [`Renderer::click_target`] and the scene's hit
    /// test — the gesture is the renderer's, what it *means* is the image's.
    ///
    /// The geometry is [`Renderer::draw_modeline`]'s, spelled a second time, and
    /// the two must not drift: the strip is laid out in cells from `inset`, the
    /// right-hand group is placed from the far edge inwards and dropped whole
    /// when the pane is too narrow to hold it beside the left one. What is
    /// deliberately *not* repeated is the truncation — a segment cut short still
    /// belongs to its template, and clipping it here would make the last
    /// segment on a narrow pane unclickable rather than short.
    ///
    /// `None` while a prompt is open: it replaces the whole strip, so there are
    /// no segments under the pointer to name.
    pub fn modeline_click(
        &self,
        editor: &Editor,
        frame_index: usize,
        x: i32,
        y: i32,
    ) -> Option<(zemacs_core::frame::WindowId, String, String)> {
        let area = area_rect(area_of(self.content_area()));
        let status_h = modeline_h(self.line_h, &editor.settings);
        let frame = editor.frames.get(frame_index)?;
        let p = frame.panes(area).into_iter().find(|p| p.rect.contains(x, y))?;
        let rect = modeline_rect(area_of(p.rect), status_h);
        if y < rect.y || y >= rect.y + rect.h {
            return None;
        }
        let win = frame.window(p.window)?;
        let buf = editor.buffer_by_id(win.buffer)?;
        let active = frame_index == editor.focus_frame && p.window == frame.current;
        if active && editor.prompt.is_some() {
            return None;
        }

        let inset = bevel_width(rect, relief(&editor.settings)) + PAD;
        let cols = ((rect.w - 2 * inset).max(0) / self.cell_w) as usize;
        let (left, right) = zemacs_core::modeline::drawn(editor, buf, active);
        // Which cell of the strip, counting from the first drawable column.
        let col = ((x - rect.x - inset) / self.cell_w.max(1)).max(0) as usize;
        let (template, text) = modeline_segment_at(&left, &right, cols, col)?;
        Some((p.window, template.to_string(), text))
    }

    /// The gutter row under the pointer: which pane's, and which **visual row**
    /// of it. `None` when the pointer is not over a gutter at all.
    ///
    /// Three ways to be over nothing, and the third is the one worth stating:
    /// outside every pane; outside the gutter's own columns; or in a buffer that
    /// draws no gutter at all — a dashboard, a terminal, anything
    /// `set-no-gutter-modes` covers. There is no margin there to hover, so there
    /// is honestly no answer, and a mark could not have been drawn there either.
    /// That last part is the design and not a coincidence: this asks the same
    /// [`gutter_w`] the draw loop asks before it paints an [`Overlay::gutter`],
    /// so "there is a mark here" and "there is something to hover here" cannot
    /// come apart — including in a buffer whose config turns the gutter on when
    /// you did not expect it to.
    ///
    /// **Deliberately not the buffer line**, which is what every caller actually
    /// wants. Finding the line means walking the visible lines through folds,
    /// wraps and image rows — [`offset_at`], which [`Renderer::click_target`]
    /// already does — and this question is asked on *every pixel* of pointer
    /// movement. A row is the unit a gutter mark is drawn in, so a caller caches
    /// its answer against this and pays for the walk once per row crossed rather
    /// than once per pixel. What is left per pixel is finding the pane, one
    /// compare against the gutter's right edge and one division.
    ///
    /// The strip is the gutter's columns plus the [`PAD`] of air immediately left
    /// of them, which in an ordinary pane is everything from its edge. It is
    /// deliberately *not* everything left of the text: a buffer with a
    /// `text-width` is centred, so its left margin can be a third of the window,
    /// and treating all of that as gutter would pop a box for a pointer resting
    /// nowhere near a mark. [`offset_at`] is more generous — it clamps `want_x`
    /// at zero, so a click out there lands on column zero — and that generosity
    /// is right for a gesture you aimed and wrong for one you did not.
    pub fn gutter_row(
        &self,
        editor: &Editor,
        frame_index: usize,
        x: i32,
        y: i32,
    ) -> Option<(zemacs_core::frame::WindowId, usize)> {
        let area = area_rect(area_of(self.content_area()));
        let status_h = modeline_h(self.line_h, &editor.settings);
        let frame = editor.frames.get(frame_index)?;
        let p = frame.panes(area).into_iter().find(|p| p.rect.contains(x, y))?;
        let win = frame.window(p.window)?;
        let buf = editor.buffer_by_id(win.buffer)?;

        // The pane's own units, for `click_target`'s reason: a zoomed window
        // measures its gutter in wider cells and its rows in taller ones, and an
        // answer in the body's units would drift a row further off the further
        // down the pane you point.
        let zoom = win.zoom.max(100);
        let (cell_w, line_h) = (scaled(self.cell_w, zoom), scaled(self.line_h, zoom));
        let pane = area_of(p.rect);
        let doc = doc_rect(pane, status_h, measure_px(buf, &editor.settings, cell_w));
        let gutter = gutter_w(buf, &editor.settings, cell_w);
        if gutter == 0 || x < doc.x - PAD || x >= doc.x + gutter {
            return None;
        }
        let row = ((y - doc.y) / line_h.max(1)) as usize;
        (y >= doc.y && row < doc_lines(pane, status_h, line_h)).then_some((p.window, row))
    }

    /// The grid a terminal pane can actually show, in cells, for a child that
    /// has to be told how big its window is.
    ///
    /// Here for the same reason [`Renderer::click_target`] is: the draw loop
    /// lays the child's rows out inside [`doc_rect`] and stops at the first one
    /// that would cross an edge, so a second opinion about how many fit is not
    /// a rounding difference — it is invisible. The child believes in rows that
    /// are never drawn, and whatever it puts on the last one, which is the
    /// prompt and the line you just typed, is simply not on the screen.
    ///
    /// What this replaces was `pane.h / line_h - 1`: one text row for the
    /// modeline, and nothing for anything else. It was short by two insets that
    /// have always been there — [`modeline_h`] is a row *plus* its padding and
    /// two reliefs, and `doc_rect` insets by `PAD` besides — and both are
    /// settings, so the error grew whenever the modeline did. The same was true
    /// across: columns were measured on the pane's full width while the glyphs
    /// were drawn inside a `PAD` on either side, so the last column went the
    /// same way as the last row.
    pub fn terminal_grid(&self, set: &Settings, pane: zemacs_core::Rect) -> (usize, usize) {
        terminal_grid(self.cell_w, self.line_h, set, area_of(pane))
    }

    /// Which row of the menu is under `(x, y)`, in pixels. `None` for a point
    /// outside the box or in its padding.
    pub fn context_menu_row(&self, editor: &Editor, x: i32, y: i32) -> Option<usize> {
        let menu = editor.context_menu.as_ref()?;
        let area = self.content_area();
        let b = context_menu_box(menu, area.w, area.h, self.cell_w, self.line_h);
        if x < b.x || x >= b.x + b.w || y < b.y + PADV || y >= b.y + b.h - PADV {
            return None;
        }
        let i = ((y - b.y - PADV) / self.line_h.max(1)) as usize;
        (i < menu.items.len()).then_some(i)
    }
}

/// The buffer offset a pixel in `pane` points at.
///
/// The pure half of [`Renderer::click_target`], split out so it can be tested
/// against a real buffer without opening a window — the wrapped, folded and
/// wide-character cases are exactly the ones worth a test and exactly the ones
/// a hand-run of the app is worst at checking.
///
/// The loop is the drawing loop's twin and has to stay one: rows are spent on
/// lines in the same order, a folded line is skipped without spending a row,
/// a wrapped line spends the same number the draw pass gives it, and a line
/// carrying a tall image spends the rows that image claimed. Anything else and
/// the click lands on a character other than the one under the pointer — which
/// is what it did under every display equation in the file, by one row per row
/// the bitmap had grown its line by.
#[allow(clippy::too_many_arguments)]
pub(crate) fn offset_at(
    m: Metrics,
    buf: &Buffer,
    win: &Window,
    set: &Settings,
    pane: Area,
    status_h: i32,
    x: i32,
    y: i32,
) -> usize {
    let (cell_w, line_h) = (m.cell_w, m.line_h);
    let doc = doc_rect(pane, status_h, measure_px(buf, set, cell_w));
    let gutter = gutter_w(buf, set, cell_w);
    let text_w = doc.w - gutter;
    let wrap = zemacs_core::wraps(buf, set);
    let rows = doc_lines(pane, status_h, line_h);

    // Clamped rather than rejected: a click in the gutter means column zero of
    // that row, and one past the right edge means end of line — both are what
    // every other editor does with the same gesture.
    //
    // A *pixel* offset rather than a column, because which column that is now
    // depends on the line: a heading's cells are wider than the body's and its
    // prefix has already eaten some of the front. Divided per line below.
    let want_row = ((y - doc.y).max(0) / line_h.max(1)) as usize;
    let want_x = (x - doc.x - gutter).max(0);

    let (mut row, mut line) = (0usize, win.scroll);
    while row < rows && line < buf.len_lines() {
        let start = buf.line_start(line);
        if fold_hiding(buf.overlays(), start).is_some() {
            line += 1; // spans a line, occupies no row — as in the draw loop
            continue;
        }
        let b = line_box(
            &line_style(buf.overlays(), start, start + buf.line_len(line)),
            text_w,
            cell_w,
        );
        let cells = line_cells(buf, line, set.tab_width);
        let breaks = if wrap {
            wrap_breaks(&cells, b.cols)
        } else {
            vec![0]
        };
        let visual = breaks.len();
        let height = (visual * b.tall).max(image_tall(m, buf, line));
        if want_row < row + height {
            // Clamped at `cols` on the right, and it is the margin outside a
            // centred measure that made it matter: without it, a pointer out in
            // the white space answered whatever character the *untruncated* line
            // has that far along — a character nothing on screen is showing.
            // `cols` and not `cols - 1` so that "one cell past the last
            // character", where the cursor may legitimately sit at end of line,
            // still lands there.
            let want_col = (((want_x - b.indent).max(0) / b.cw.max(1)) as usize).min(b.cols);
            // The cell the pointer is over, then the *source* character that
            // cell was expanded from: a tab is one character across several
            // cells and 漢 is one character across two, so this last step is
            // the whole reason clicking a wide glyph lands on it rather than
            // beside it.
            //
            // Clamped to the visual rows the line's *text* has, which only bites
            // on the rows an image grew the line by: those hold no characters at
            // all — the draw loop stops at `drawn_rows` — so a pointer in the
            // white space beside a display equation belongs on the row the
            // equation's own source is on rather than one line past it.
            let vr = ((want_row - row) / b.tall.max(1)).min(visual - 1);
            // The row's own range, as the draw loop has it, and not `vr * cols`:
            // word wrap moves a word down whole, so a row can end short of the
            // edge, and counting in whole rows put every click on a
            // continuation row late by the slack of the rows above — a word or
            // two into the paragraph.
            let (rs, re) = wrap_row_range(&breaks, vr, cells.len());
            let cell = rs + want_col;
            let src = match cells.get(cell) {
                Some(&(_, i)) if cell < re => i,
                // In the empty end of a row the paragraph continues past: that
                // row's last character, not the next row's cell in the column.
                _ if re < cells.len() && re > rs => cells[re - 1].1,
                // Past the end of the line: the position after the last
                // character, which is where the cursor may sit and no further.
                _ => cells.last().map_or(0, |&(_, i)| i + 1),
            };
            return start + src;
        }
        row += height;
        line += 1;
    }
    // Below the last line. Emacs puts point at the end of the buffer, and so
    // does a click in the empty space under a short file.
    buf.len_chars()
}

/// Buffer lines worth `rows` display rows, up (`rows < 0`) or down from `scroll`.
///
/// The arithmetic half of [`Renderer::scroll_step`], split out because it is the
/// half with the sign in it and the half that needs no window open. `rows_of`
/// answers how many display rows a buffer line occupies — zero for a folded one,
/// which is why the count is of *lines* and [`lines_in_rows`] is where that is
/// written down.
///
/// **Never zero**, and both directions. A notch that moved nothing would make
/// the wheel dead against a single line taller than the step — a display
/// equation, a 1.5× heading, a paragraph wrapped past three rows — which is the
/// failure mode this whole conversion exists to avoid.
pub(crate) fn scroll_lines_for_rows(
    rows_of: impl Fn(usize) -> usize,
    scroll: usize,
    len_lines: usize,
    rows: i32,
) -> i32 {
    let want = rows.unsigned_abs() as usize;
    let n = match rows < 0 {
        true => lines_in_rows((0..scroll).rev().map(rows_of), None, want),
        false => lines_in_rows((scroll..len_lines).map(rows_of), None, want),
    };
    let n = n.max(1) as i32;
    if rows < 0 {
        -n
    } else {
        n
    }
}

/// The segment of an expanded modeline covering cell `col`, as (template, text).
///
/// The picking half of [`Renderer::modeline_click`], split out because it is the
/// half with an off-by-one in it and the half that needs no window open. Its
/// arithmetic is [`Renderer::draw_segments`]' twice over, so the two are read
/// side by side: the left group runs from column zero with whatever the right
/// group left it, the right group is placed from the far edge inwards, and both
/// stop when their budget runs out.
///
/// The right group is dropped **whole** when the pane cannot hold it beside the
/// left one, which is what the draw loop does — half a percentage is worse than
/// none — so on a narrow pane there is nothing over there to click either.
#[allow(clippy::type_complexity)]
pub(crate) fn modeline_segment_at<'a>(
    left: &[(&'a str, modeline::Segment)],
    right: &[(&'a str, modeline::Segment)],
    cols: usize,
    col: usize,
) -> Option<(&'a str, String)> {
    let pick = |group: &[(&'a str, modeline::Segment)], start: usize, budget: usize| {
        let mut at = start;
        let mut room = budget;
        for (template, seg) in group {
            // `min` and not the raw width, because a segment running off the end
            // of its budget is *truncated* on screen and only the part actually
            // drawn is clickable.
            let w = str_cells(&seg.text).min(room);
            if w == 0 {
                continue;
            }
            if (at..at + w).contains(&col) {
                return Some((*template, seg.text.clone()));
            }
            at += w;
            room -= w;
        }
        None
    };
    let right_cols: usize = right.iter().map(|(_, s)| str_cells(&s.text)).sum();
    pick(left, 0, cols.saturating_sub(right_cols + 1)).or_else(|| {
        (right_cols + 1 <= cols)
            .then(|| pick(right, cols - right_cols, right_cols))
            .flatten()
    })
}

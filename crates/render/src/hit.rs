//! Pointing: what a click, a wheel notch, a modeline click, a gutter click or a
//! context-menu click landed on, from the same arithmetic the frame was drawn
//! with, or, in a floating surface, from what the frame itself wrote down.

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
    /// that no rope position corresponds to, and a film has none.
    pub fn click_target(
        &self,
        editor: &Editor,
        frame_index: usize,
        x: i32,
        y: i32,
    ) -> Option<(zemacs_core::frame::WindowId, usize)> {
        let area = area_rect(area_of(self.content_area()));
        let rim = self.rim(&editor.settings);
        let frame = editor.frames.get(frame_index)?;
        let p = frame.pane_at(area, x, y)?;
        let win = frame.window(p.window)?;
        let buf = editor.buffer_by_id(win.buffer)?;
        if matches!(buf.kind, BufferKind::Dashboard | BufferKind::Terminal) || buf.video.is_some() {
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
        if buf.is_sheet() {
            return self.page_hit(editor, frame_index, x, y).map(|hit| (hit.window, hit.at));
        }
        let at = offset_at(m, buf, win, &editor.settings, area_of(p.rect), rim, x, y);
        Some((p.window, at))
    }

    /// Every buffer line of `window` that is on screen, top to bottom, and where:
    /// what the pointer takes hold of, or is over, when it means a whole line and
    /// not a character of it. Nothing for a pane whose rows are no lines.
    pub fn lines_on_screen(
        &self,
        editor: &Editor,
        frame_index: usize,
        window: zemacs_core::frame::WindowId,
    ) -> Vec<LineOnScreen> {
        let seen = || {
            let frame = editor.frames.get(frame_index)?;
            let p = frame.panes(self.content_area()).into_iter().find(|p| p.window == window)?;
            let win = frame.window(window)?;
            let buf = editor.buffer_by_id(win.buffer)?;
            if matches!(buf.kind, BufferKind::Dashboard | BufferKind::Terminal) || buf.scene.is_some() {
                return None;
            }
            let zoom = win.zoom.max(100);
            let m = Metrics {
                editor,
                cell_w: scaled(self.cell_w, zoom),
                line_h: scaled(self.line_h, zoom),
                ascent: self.ascent,
            };
            let rim = self.rim(&editor.settings);
            if buf.is_sheet() {
                let doc = doc_rect(area_of(p.rect), rim, measure_px(buf, &editor.settings, m.cell_w));
                return Some(self.sheet_lines(m, buf, win, doc));
            }
            Some(lines_in(m, buf, win, &editor.settings, area_of(p.rect), rim))
        };
        seen().unwrap_or_default()
    }

    /// Whether the pointer is on a modeline, which is what a window is held by.
    pub fn on_modeline(&self, editor: &Editor, frame_index: usize, x: i32, y: i32) -> bool {
        self.modeline_at(editor, frame_index, x, y).is_some()
    }

    /// The window whose modeline is under the pointer, and the strip.
    fn modeline_at<'a>(
        &self,
        editor: &'a Editor,
        frame_index: usize,
        x: i32,
        y: i32,
    ) -> Option<(&'a zemacs_core::Window, Area)> {
        let area = area_rect(area_of(self.content_area()));
        let frame = editor.frames.get(frame_index)?;
        let p = frame.pane_at(area, x, y)?;
        let rect = modeline_rect(area_of(p.rect), modeline_h(self.line_h, &editor.settings));
        (y >= rect.y && y < rect.y + rect.h).then_some((frame.window(p.window)?, rect))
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
        let (win, rect) = self.modeline_at(editor, frame_index, x, y)?;
        let buf = editor.buffer_by_id(win.buffer)?;
        let active = frame_index == editor.focus_frame && win.id == editor.frames[frame_index].current;
        if active && editor.prompt.is_some() {
            return None;
        }

        let inset = bevel_width(rect, relief(&editor.settings)) + PAD;
        let cols = ((rect.w - 2 * inset).max(0) / self.cell_w) as usize;
        let (left, right) = zemacs_core::modeline::drawn(editor, buf, active);
        // Which cell of the strip, counting from the first drawable column.
        let col = ((x - rect.x - inset) / self.cell_w.max(1)).max(0) as usize;
        let (template, text) = modeline_segment_at(&left, &right, cols, col)?;
        Some((win.id, template.to_string(), text))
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
    /// The strip is the gutter's columns plus the margin of air immediately left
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
        let rim = self.rim(&editor.settings);
        let frame = editor.frames.get(frame_index)?;
        let p = frame.pane_at(area, x, y)?;
        let win = frame.window(p.window)?;
        let buf = editor.buffer_by_id(win.buffer)?;

        // The pane's own units, for `click_target`'s reason: a zoomed window
        // measures its gutter in wider cells and its rows in taller ones, and an
        // answer in the body's units would drift a row further off the further
        // down the pane you point.
        let zoom = win.zoom.max(100);
        let (cell_w, line_h) = (scaled(self.cell_w, zoom), scaled(self.line_h, zoom));
        let pane = area_of(p.rect);
        let doc = doc_rect(pane, rim, measure_px(buf, &editor.settings, cell_w));
        let gutter = gutter_w(buf, &editor.settings, cell_w);
        if gutter == 0 || x < doc.x - rim.side || x >= doc.x + gutter {
            return None;
        }
        let row = ((y - doc.y) / line_h.max(1)) as usize;
        (y >= doc.y && row < doc_lines(pane, rim, line_h)).then_some((p.window, row))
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
    /// two reliefs, and `doc_rect` insets by the page's margin — and both are
    /// settings, so the error grew whenever the modeline did. The same was true
    /// across: columns were measured on the pane's full width while the glyphs
    /// were drawn inside a margin on either side, so the last column went the
    /// same way as the last row.
    pub fn terminal_grid(&self, set: &Settings, pane: zemacs_core::Rect) -> (usize, usize) {
        terminal_grid(self.cell_w, self.line_h, self.rim(set), area_of(pane))
    }

    /// Where in `pane` a terminal's grid starts and how far it can go, for the
    /// cell a click landed on.
    pub fn terminal_area(&self, set: &Settings, pane: zemacs_core::Rect) -> zemacs_core::Rect {
        area_rect(doc_rect(area_of(pane), self.rim(set), 0))
    }

    /// Which row of the menu is under `(x, y)`, in pixels. `None` for a point
    /// outside the box, in its padding or on a line between two groups.
    ///
    /// Asked of the layout and not of what the last frame drew, unlike
    /// [`Renderer::spot_at`]: a menu is pressed in the same moment it opens.
    pub fn context_menu_row(&self, editor: &Editor, x: i32, y: i32) -> Option<usize> {
        let menu = editor.context_menu.as_ref()?;
        let area = self.window_area();
        let (_, rows) = self.menu_layout(menu, area.w, area.h);
        rows.iter().position(|r| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
    }

    /// What of a floating surface is at `(x, y)`, in the frame last drawn: the topmost
    /// thing there. `None` where there is no such surface, and the page is under the
    /// pointer.
    pub fn spot_at(&self, x: i32, y: i32) -> Option<&Spot> {
        let on = |a: &Area| x >= a.x && x < a.x + a.w && y >= a.y && y < a.y + a.h;
        self.spots.iter().rev().find(|(a, _)| on(a)).map(|(_, spot)| spot)
    }

    /// The pointer is at `at` in this window, in pixels, or gone from it. What it is
    /// on lights up in the next frame.
    pub fn point_at(&mut self, at: Option<(i32, i32)>) {
        self.pointer = at;
    }
}

/// A buffer line on screen: see [`Renderer::lines_on_screen`]. Pixels, cut to the
/// text area at the top and the bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineOnScreen {
    pub line: usize,
    /// All of it, as wide as the text area.
    pub band: zemacs_core::Rect,
    /// Where its text ends, the blanks after it left out.
    pub end: i32,
    /// Where the character a page says the cursor belongs on is, which in a list
    /// is the name. See `PageCell::home`.
    pub home: i32,
}

/// One buffer line of a pane, laid out.
pub(crate) struct Drawn<'a> {
    pub line: usize,
    /// Its first row, counted from the top line's own first one, and how many.
    pub row: usize,
    height: usize,
    pub laid: Laid<'a>,
}

/// The text area of a pane, and the lines in it from the top.
///
/// The drawing loop's twin, and it has to stay one: rows are spent on lines in
/// the same order, a folded line is skipped without spending a row, and what a
/// line spends is [`lay_out`]'s to say, here as there. Anything else and a click
/// lands on a character other than the one under the pointer.
pub(crate) struct Walk<'a> {
    m: Metrics<'a>,
    buf: &'a Buffer,
    set: &'a Settings,
    /// Where the text goes, right of any gutter.
    pub text: Area,
    wrap: bool,
    /// Rows of the top line that are above the edge, and the pixels of the next
    /// one that the glide has the pane drawn up by.
    pub hidden: usize,
    pub px: i32,
    /// The first row not to walk to.
    end: usize,
    row: usize,
    line: usize,
}

impl<'a> Walk<'a> {
    pub fn new(m: Metrics<'a>, buf: &'a Buffer, win: &Window, set: &'a Settings, pane: Area, rim: Rim) -> Self {
        let doc = doc_rect(pane, rim, measure_px(buf, set, m.cell_w));
        let gutter = gutter_w(buf, set, m.cell_w);
        let text = Area { x: doc.x + gutter, w: doc.w - gutter, ..doc };
        let wrap = zemacs_core::wraps(buf, set);
        // Counted from the top line's own first row, hidden or not, so everything
        // below is the arithmetic it was before a view could start mid-line.
        let hidden = hidden_rows(m, buf, win.view.scroll, text.w, wrap, set.tab_width, win.view.scroll_row);
        let px = sub_row_px(win.view.scroll, win.view.scroll_row, win.view.scroll_px);
        Self {
            m,
            buf,
            set,
            text,
            wrap,
            hidden,
            px,
            // One more than fits while the glide has a part of one showing.
            end: doc_lines(pane, rim, m.line_h) + usize::from(px > 0) + hidden,
            row: 0,
            line: win.view.scroll,
        }
    }
}

impl<'a> Iterator for Walk<'a> {
    type Item = Drawn<'a>;

    fn next(&mut self) -> Option<Drawn<'a>> {
        while self.row < self.end && self.line < self.buf.len_lines() {
            let (line, buf) = (self.line, self.buf);
            self.line += 1;
            let Some(laid) = lay_out(self.m, buf, line, self.text.w, self.wrap, self.set.tab_width) else {
                continue; // spans a line, occupies no row — as in the draw loop
            };
            let (row, height) = (self.row, laid.rows());
            self.row += height;
            return Some(Drawn { line, row, height, laid });
        }
        None
    }
}

/// The pure half of [`Renderer::lines_on_screen`], as [`offset_at`] is of
/// [`Renderer::click_target`].
pub(crate) fn lines_in(
    m: Metrics,
    buf: &Buffer,
    win: &Window,
    set: &Settings,
    pane: Area,
    rim: Rim,
) -> Vec<LineOnScreen> {
    let walk = Walk::new(m, buf, win, set, pane, rim);
    let (text, hidden, px) = (walk.text, walk.hidden as i32, walk.px);
    walk.filter_map(|d| {
        let y = text.y + (d.row as i32 - hidden) * m.line_h - px;
        let (top, bottom) = (y.max(text.y), (y + d.height as i32 * m.line_h).min(text.y + text.h));
        let home = buf.row_start(d.line) - buf.line_start(d.line);
        let Laid { b, cells, breaks, .. } = &d.laid;
        let at = |cell: usize| text.x + b.indent + d.laid.shift(0) + d.laid.x(0, cell.min(b.cols));
        // Of the longest of its rows, when it is on several.
        let ends = (0..breaks.len()).map(|r| {
            let (from, to) = wrap_row_range(breaks, r, cells.len());
            cells[from..to].iter().rposition(|&(c, _)| c != ' ').map_or(0, |last| last + 1)
        });
        (bottom > top).then(|| LineOnScreen {
            line: d.line,
            band: zemacs_core::Rect::new(text.x, top, text.w, bottom - top),
            end: at(ends.max().unwrap_or(0)),
            home: at(cells.iter().position(|&(_, src)| src >= home).unwrap_or(0)),
        })
    })
    .collect()
}

/// The buffer offset a pixel in `pane` points at.
///
/// The pure half of [`Renderer::click_target`], split out so it can be tested
/// against a real buffer without opening a window — the wrapped, folded and
/// wide-character cases are exactly the ones worth a test and exactly the ones
/// a hand-run of the app is worst at checking. Which rows a line has is
/// [`Walk`]'s to say.
#[allow(clippy::too_many_arguments)]
pub(crate) fn offset_at(
    m: Metrics,
    buf: &Buffer,
    win: &Window,
    set: &Settings,
    pane: Area,
    rim: Rim,
    x: i32,
    y: i32,
) -> usize {
    let mut walk = Walk::new(m, buf, win, set, pane, rim);

    // Clamped rather than rejected: a click in the gutter means column zero of
    // that row, and one past the right edge means end of line — both are what
    // every other editor does with the same gesture.
    //
    // A *pixel* offset rather than a column, because which column that is now
    // depends on the line: a heading's cells are wider than the body's and its
    // prefix has already eaten some of the front. Divided per line below.
    let want_row = ((y - walk.text.y).max(0) + walk.px) as usize / m.line_h.max(1) as usize + walk.hidden;
    let want_x = (x - walk.text.x).max(0);

    let Some(Drawn { line, row, laid, .. }) = walk.find(|d| want_row < d.row + d.height) else {
        // Below the last line. Emacs puts point at the end of the buffer, and so
        // does a click in the empty space under a short file.
        return buf.len_chars();
    };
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
    let Laid { b, cells, breaks, .. } = &laid;
    let vr = ((want_row - row).saturating_sub(laid.head) / b.tall.max(1)).min(breaks.len() - 1);
    // Clamped at `cols` on the right, and it is the margin outside a
    // centred measure that made it matter: without it, a pointer out in
    // the white space answered whatever character the *untruncated* line
    // has that far along — a character nothing on screen is showing.
    // `cols` and not `cols - 1` so that "one cell past the last
    // character", where the cursor may legitimately sit at end of line,
    // still lands there.
    // The row's own range, as the draw loop has it, and not `vr * cols`:
    // word wrap moves a word down whole, so a row can end short of the
    // edge, and counting in whole rows put every click on a
    // continuation row late by the slack of the rows above — a word or
    // two into the paragraph.
    let (rs, re) = wrap_row_range(breaks, vr, cells.len());
    let want_col = laid.col_at(rs, want_x - b.indent - laid.shift(vr)).min(laid.cols(vr));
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
    buf.line_start(line) + src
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
/// What a narrow pane leaves out of the right group is [`right_kept`]'s to say, to
/// the draw loop and here, so nothing that was not drawn can be clicked.
#[allow(clippy::type_complexity)]
pub(crate) fn modeline_segment_at<'a>(
    left: &[(&'a str, modeline::Segment)],
    right: &[(&'a str, modeline::Segment)],
    cols: usize,
    col: usize,
) -> Option<(&'a str, String)> {
    let pick = |group: &[&(&'a str, modeline::Segment)], start: usize, budget: usize| {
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
    let right = right_kept(right, cols, |(_, s)| &s.text);
    let right_cols: usize = right.iter().map(|(_, s)| str_cells(&s.text)).sum();
    let left: Vec<_> = left.iter().collect();
    pick(&left, 0, cols.saturating_sub(right_cols + 1)).or_else(|| pick(&right, cols - right_cols, right_cols))
}

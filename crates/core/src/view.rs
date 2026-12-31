//! What part of the live buffer is on screen, and the cursor kept inside it:
//! visual lines, which `j` moves by where a line is wrapped; the clamp at the
//! end of every `apply`; and how far the view may scroll. Once a frame has been
//! drawn the scrolling is in rows, and `rows.rs` does it.

use super::*;

impl Editor {
    // --- visual lines -----------------------------------------------------
    //
    // A *visual* line is one row of the grid: a buffer line that does not fit
    // across the window occupies several. The config's `j` is
    // `evil-next-visual-line`, so a wrapped paragraph moves the way it reads
    // rather than the way it is stored — press `j` in the middle of a long line
    // and you land on the row below, not four screenfuls of prose later.
    //
    // Everything here is asked of `rows::lay_out`, the *same* function the
    // renderer lays a line out with, because a `j` that computed rows differently
    // would put the cursor where the block is not drawn.

    /// Whether motion counts screen rows. Wrapping off means one row per line
    /// and this whole path is the identity; `wrap_cols == 0` means nothing has
    /// drawn yet, which is every headless test.
    pub(crate) fn visual_lines(&self) -> bool {
        wraps(&self.buffer, &self.settings) && self.view.wrap_cols > 0
    }

    /// The cells of line `line` and where its rows start, exactly as the renderer
    /// lays it out, overlays and pictures and all: which is what makes `j` land in
    /// the column the glyph is really drawn in on a line whose stars became a
    /// bullet, or whose `$x_1$` became a picture of it.
    ///
    /// Always for the overlays as they stand *now*, which is what the frame just
    /// drew. That matters because org-appear changes a line's overlays as the
    /// cursor moves onto it.
    fn line_cells(&self, line: usize) -> (Vec<display::Cell>, Vec<usize>) {
        match self.laid(line) {
            Some(laid) => (laid.cells, laid.breaks),
            None => (Vec::new(), vec![0]),
        }
    }

    /// Cell column the cursor is drawn in, *within its display row* — the thing
    /// a vertical run holds on to. Not a character column: on a line of CJK the
    /// two differ by a factor of two, and holding the wrong one walks the cursor
    /// sideways down the screen.
    pub(crate) fn cursor_vcol(&self) -> usize {
        let (line, col) = self.buffer.cursor_line_col();
        let (cells, breaks) = self.line_cells(line);
        let vc = display::visual_col(&cells, col);
        // The offset into the cursor's *own* row, which used to be `vc % cols`.
        // It is a subtraction now for the reason `wrap_breaks` exists: rows no
        // longer start at multiples of the width, so the modulus was the wrong
        // number the moment a line broke between words instead of at the edge.
        vc - breaks[display::wrap_row_of(&breaks, vc)]
    }

    /// Char offset `n` display rows below (`down`) or above the cursor, landing
    /// in cell column `vcol`.
    ///
    /// Walks row by row rather than computing an index, because a buffer line's
    /// height depends on its own contents and there is no closed form. `n` is a
    /// count and counts are small; the walk touches one line per row crossed.
    pub(crate) fn visual_target(&self, down: bool, n: usize, vcol: usize) -> usize {
        let buf = &self.buffer;
        let (mut line, col) = buf.cursor_line_col();
        let (mut cells, mut breaks) = self.line_cells(line);
        let mut row = display::wrap_row_of(&breaks, display::visual_col(&cells, col));
        for _ in 0..n {
            // Crossing into another buffer line goes through `step_line`, which
            // steps over anything a fold is hiding — the rows of a folded line
            // are not drawn, so they are not rows to move through either.
            match (down, row) {
                (true, r) if r + 1 < breaks.len() => row += 1,
                (false, r) if r > 0 => row -= 1,
                _ => match self.step_line(line, down) {
                    // The first or last visible row: stop, exactly as `j` on the
                    // last line already does.
                    l if l == line => break,
                    l => {
                        line = l;
                        (cells, breaks) = self.line_cells(line);
                        row = match down {
                            true => 0,
                            false => breaks.len() - 1,
                        };
                    }
                },
            }
        }
        // Past the end of a short row is the end of *that row* — not of the
        // line, which is what a raw `cells.len()` clamp gave: with word wrap a
        // row can end well short of the pane's edge, and landing past its end
        // would jump the cursor into the row below.
        let (start, end) = display::wrap_row_range(&breaks, row, cells.len());
        let want = (start + vcol).min(end);
        buf.line_start(line) + display::char_at_cell(&cells, want, buf.line_len(line))
    }

    /// Whether the cursor is in text that is not drawn, where no user's can be.
    pub(crate) fn cursor_in_markup(&self) -> bool {
        let at = self.buffer.cursor;
        (self.buffer.intangible_at(at).is_some() && !self.may_rest_before(at))
            || self.buffer.atom_at(at).is_some_and(|(start, _)| start < at)
            || self.buffer.line_hidden(self.buffer.cursor_line_col().0)
    }

    /// Whether the cursor can be at `at`, where an intangible overlay starts.
    ///
    /// Between two of them it can: an empty cell of a table has padding in front of it
    /// and behind it and nothing else. And behind a letter while typing, or the next
    /// one could not go there.
    fn may_rest_before(&self, at: usize) -> bool {
        self.buffer.between_intangibles(at)
            || (self.mode == Mode::Insert
                && at > self.buffer.line_start(self.buffer.line_of(at))
                && self.buffer.intangible_at(at).is_some_and(|(start, _)| start == at)
                && self.buffer.intangible_at(at - 1).is_none())
    }

    /// Whether [`Editor::settle_point`] has anything to do.
    pub fn is_unsettled(&self) -> bool {
        self.unsettled.is_some()
    }

    /// The program is done: put the cursor somewhere it can be seen, if it is not.
    /// After every form, as Emacs does after every command and for the same reason.
    pub fn settle_point(&mut self) {
        let Some(from) = self.unsettled.take() else { return };
        self.by_program = false;
        self.step_out_of_markup(from);
        self.clamp_cursor();
        self.ensure_cursor_visible();
    }

    /// Take the cursor, which was at `from`, out of markup that is drawn as something
    /// else, on the side it was going. Not off its line: the end of the prefix is the
    /// place to be on a caption with nothing in it yet.
    pub(crate) fn step_out_of_markup(&mut self, from: usize) {
        let line = self.buffer.cursor_line_col().0;
        let (first, last) = (self.buffer.line_start(line), self.buffer.line_end(line));
        // Two in a row are the most there are: a separator and the padding after it.
        for _ in 0..4 {
            let at = self.buffer.cursor;
            // Normal mode has nowhere to be after the last one of a line.
            let back = |start: usize, end: usize| from >= end || (end >= last && self.mode != Mode::Insert && start > first);
            if self.may_rest_before(at) {
                return;
            }
            let to = match (self.buffer.intangible_at(at), self.buffer.atom_at(at)) {
                (Some((start, end)), _) if start > first && back(start, end) => match self.mode {
                    Mode::Insert => start,
                    _ => start - 1,
                },
                (Some((_, end)), _) => end,
                // Past one the cursor was on, and onto one it was not: a search
                // that finds a word in how a reference is spelled finds the
                // reference.
                (_, Some((start, end))) if at > start && (from != start || back(start, end)) => start,
                (_, Some((start, end))) if at > start => end,
                _ => return,
            };
            self.buffer.cursor = to.min(last);
            if self.buffer.cursor == last {
                return;
            }
        }
    }

    /// In Normal mode the cursor sits *on* a character, never past the last one.
    pub(crate) fn clamp_cursor(&mut self) {
        // ...and never on a line a fold is hiding, whatever put it there — a
        // fold made around point, an undo, a Lisp `goto-char`. It comes back to
        // the fold's own first line, which is the one still drawn. This runs at
        // the end of every `apply`, so it is the backstop behind `step_line`
        // rather than a second copy of it.
        let line = self.buffer.cursor_line_col().0;
        let astray = self.by_program && self.buffer.line_hidden(line);
        if let Some(head) = self.buffer.fold_over(line).filter(|_| !astray) {
            self.buffer.cursor = head;
            // A line that is hidden rather than folded has no drawn head to come
            // back to, so it is the next drawn line, or the last one there is.
            let head = self.buffer.cursor_line_col().0;
            if self.buffer.fold_over(head).is_some() {
                let to = match self.step_line(line, true) {
                    l if l == line => self.step_line(line, false),
                    l => l,
                };
                self.buffer.cursor = self.buffer.line_start(to);
            }
        }
        if self.mode == Mode::Insert {
            self.buffer.cursor = self.buffer.cursor.min(self.buffer.len_chars());
            return;
        }
        let (line, col) = self.buffer.cursor_line_col();
        let max = self.buffer.line_len(line).saturating_sub(1);
        if col > max && self.buffer.line_len(line) > 0 {
            self.buffer.cursor = self.buffer.line_start(line) + max;
        }
    }

    /// Move the *view*, dragging the cursor only as far as it takes to keep it
    /// on screen — the vim mouse-wheel feel, where scrolling is not a motion.
    ///
    /// The cursor has to end up inside the viewport, because
    /// `ensure_cursor_visible` runs right after this and would otherwise pull
    /// the view straight back to wherever the cursor was.
    pub(crate) fn scroll_lines(&mut self, delta: i32) {
        // Once a frame has been drawn a "line" here is a row of the screen,
        // which is what the wheel always meant by one.
        if self.rows_known() {
            return self.scroll_rows(delta as i64 * self.rows_in_line() as i64);
        }
        let h = self.view.viewport_lines.max(1);
        let max = self.max_scroll() as i64;
        self.view.scroll = (self.view.scroll as i64 + delta as i64).clamp(0, max.max(0)) as usize;

        let (line, col) = self.buffer.cursor_line_col();
        let bottom = (self.view.scroll + h).saturating_sub(1);
        let target = line.clamp(self.view.scroll, bottom);
        if target != line {
            self.buffer.move_to_line_col(target, col);
        }
    }

    /// Bring the view back to point if an overlay changed since that was last
    /// checked: a heading that grew or a figure that arrived moves rows without
    /// anyone moving the cursor. Runs before the next command and before a frame
    /// is drawn, which is every time the answer could be seen.
    pub(crate) fn settle_view(&mut self) {
        if std::mem::take(&mut self.view_stale) && self.fan.is_none() {
            self.ensure_cursor_visible();
        }
    }

    pub fn ensure_cursor_visible(&mut self) {
        if self.rows_known() {
            return self.ensure_cursor_rows_visible();
        }
        let (line, _) = self.buffer.cursor_line_col();
        let h = self.view.viewport_lines.max(1);
        if line < self.view.scroll {
            self.view.scroll = line;
        } else if line >= self.view.scroll + h {
            self.view.scroll = line + 1 - h;
        }
        // `C-d` and `z t` add to `scroll` unconditionally, so without this a
        // file shorter than the viewport walks straight off the top of the
        // screen. The number is [`Editor::max_scroll`] and is the *only* thing
        // `scroll-past-end` changes.
        self.view.scroll = self.view.scroll.min(self.max_scroll());
    }

    /// The furthest `scroll` may go, in buffer lines — asked by every writer of
    /// a scroll offset, which is `scroll_lines` and the backstop above. `C-d`
    /// and `z t` write one without clamping and are caught by the backstop.
    ///
    /// Off, this is the rule it always was: the last line sits on the *bottom*
    /// row and the pane is full of document. On, the last line may sit on the
    /// *top* row and the rows below it are empty — which is vim's `~` filler
    /// and Emacs' end of buffer, and is why the number is `last_line()` rather
    /// than a count of rows.
    ///
    /// Three things about that spelling are load-bearing:
    ///
    /// - `last_line()` and not `len_lines() - 1`, because a rope counts the
    ///   empty string after a trailing newline and `scroll_lines` *drags point
    ///   to `scroll`*. Naming the phantom line here would put point on a line
    ///   `G` refuses to visit — point leaving the document is the one thing
    ///   this feature must never do, and it is one function call away.
    /// - a *line* and not a row count, so no second row-counting rule enters
    ///   the codebase. The renderer already spends rows on lines exactly once —
    ///   `visible_lines`, which is what parked `viewport_lines` here — and a
    ///   limit expressed in rows would have to agree with it. This one cannot
    ///   disagree with anything: it is the last line, and the draw loop stops
    ///   at `len_lines()` on its own, so the empty rows and the unnumbered
    ///   gutter come out of the renderer unchanged.
    /// - `.max()` and not a plain swap, so the setting can only ever let the
    ///   view go *further*. A one-row pane already reached `len_lines() - 1`
    ///   under the old rule and still does.
    ///
    /// Generated buffers keep the old clamp whatever the setting says. Their
    /// text is a rendering of state rather than a document — there is no "past
    /// the end" of a directory listing or of a terminal's visible grid, and the
    /// wheel over a terminal is intercepted by the app before it ever gets
    /// here. Same instinct as `set-no-gutter-modes`: the chrome a document
    /// wants is noise on a listing.
    ///
    /// ponytail: a *line* and not a drawn line, so a fold covering the end of
    /// the file can be scrolled into and shows an empty pane rather than the
    /// last visible heading. Inherited rather than introduced — the old clamp
    /// walked into the same fold `viewport_lines` earlier — and it closes with
    /// the same upgrade both the fold and the image work named: a scroll
    /// position of (line, row) on `Window`.
    fn max_scroll(&self) -> usize {
        let h = self.view.viewport_lines.max(1);
        let full = self.buffer.len_lines().saturating_sub(h);
        if !self.settings.scroll_past_end || self.buffer.kind.is_generated() {
            return full;
        }
        full.max(self.buffer.last_line())
    }

    /// The first line to show for the one `at` is on to be the last in `w`.
    pub(crate) fn tail_scroll(&self, w: &frame::Window, at: usize) -> usize {
        let Some(buf) = self.buffer_by_id(w.buffer) else { return w.view.scroll };
        let p = w.view.pane;
        if p.cell_w == 0 {
            return w.view.scroll; // never drawn
        }
        let m = rows::Metrics { editor: self, cell_w: p.cell_w, line_h: p.line_h, ascent: p.ascent };
        let wrap = wraps(buf, &self.settings);
        let mut line = buf.line_of(at.min(buf.len_chars()));
        let mut used = 0;
        loop {
            used += rows::line_rows(m, buf, line, p.text_w, wrap, self.settings.tab_width);
            if used > p.rows {
                return line + 1;
            }
            match line {
                0 => return 0,
                _ => line -= 1,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::fresh;

    /// Overlay edits skip the end of `apply`, so the view they push point out of
    /// is put right by the next command, or by the frame that would show it.
    #[test]
    fn a_line_that_grows_above_point_still_scrolls_the_view_to_it() {
        let grown = || {
            let mut ed = Editor::new();
            ed.mode = Mode::Normal;
            ed.buffer = Buffer::from_str(&"a line\n".repeat(40));
            ed.view.pane = rows::Pane { rows: 10, text_w: 400, cell_w: 10, line_h: 20, ascent: 15, ..Default::default() };
            let at = ed.buffer.line_start(9);
            ed.apply(EditorCommand::MoveTo(at));
            assert_eq!(ed.view.scroll, 0, "the last line that fits");
            let first = ed.make_overlay(0, 1);
            ed.apply(EditorCommand::Overlay(OverlayEdit::Scale(first, Some(300))));
            ed
        };
        let mut by_frame = grown();
        by_frame.sync_focused_window();
        assert!(by_frame.view.scroll + by_frame.view.scroll_row > 0, "before a frame is drawn");
        let mut by_command = grown();
        by_command.apply(EditorCommand::Message("anything".into()));
        assert_eq!((by_command.view.scroll, by_command.view.scroll_row), (by_frame.view.scroll, by_frame.view.scroll_row));
    }

    /// The blank-line half of the claim [`Editor::line_cells`] exists for: what
    /// `j`, a click and a wrap point count on an empty line carrying ghost text
    /// is the cells the renderer draws there, not the zero its text has. Core
    /// used to say zero on both counts — `display_subs` dropped the overlay and
    /// `substitute` had no cell to walk — so the two sides agreed only by both
    /// drawing nothing.
    #[test]
    fn an_empty_line_is_laid_out_with_the_display_string_on_it() {
        // "a\n\nb\n": line 1 is blank, chars [2, 2), and the only range an
        // overlay on it can have is the newline that ends it.
        let mut ed = fresh("a\n\nb\n");
        let ghost = ed.make_overlay(2, 3);
        ed.apply(EditorCommand::Overlay(OverlayEdit::Display(
            ghost,
            Some("type here".into()),
        )));
        let text_of = |c: Vec<display::Cell>| c.iter().map(|&(c, _)| c).collect::<String>();
        assert_eq!(text_of(ed.line_cells(1).0), "type here");
        // ...and a blank line nothing was put on is still blank, so this is the
        // overlay's doing and not a newline that grew a column.
        assert!(text_of(ed.line_cells(3).0).is_empty());
    }
}

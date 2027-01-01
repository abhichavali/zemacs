//! One pane's document: [`Renderer::draw_document`], the text grid with its
//! highlights, selection, overlays, images and caret — and a terminal's cell
//! grid, which is drawn instead of the text.

use super::*;

impl Renderer {
    // --- document ---------------------------------------------------------

    /// One pane's buffer. `win` carries the cursor and scroll — the focused
    /// window's are copied onto it before the frame, so this never reads
    /// `editor.buffer.cursor`.
    ///
    /// Two nested loops: buffer lines down the pane, and the display rows each
    /// of them occupies. Truncation is the degenerate case of wrapping — the
    /// first row only, plus a marker — so both modes walk the same code and
    /// there is one place where a cell can be placed outside the pane.
    pub(crate) fn draw_document(
        &mut self,
        editor: &Editor,
        buf: &Buffer,
        win: &Window,
        pane: Area,
        rim: Rim,
        active: bool,
    ) {
        if buf.is_sheet() {
            return self.draw_things(editor, buf, win, pane, rim, active);
        }
        let set = &editor.settings;
        let (bg, fg) = (set.background, set.foreground);
        // This pane's body size — see the note in the pane loop. `scaled` is the
        // identity at 100, which is every window nobody has zoomed, so an
        // unzoomed pane measures in exactly the numbers it always did.
        let zoom = win.zoom.max(100);
        let (cell_w, line_h) = (scaled(self.cell_w, zoom), scaled(self.line_h, zoom));
        // This pane's units plus the image store, in the shape the three
        // counting functions take them — the same values they are handed by
        // `render` and `click_target`, so all four spend rows identically.
        let metrics = Metrics { editor, cell_w, line_h, ascent: self.ascent };
        let doc = doc_rect(pane, rim, measure_px(buf, set, cell_w));
        let (cur_line, cur_col) = line_col(buf, win.cursor);
        // The selection and the highlight spans both describe `editor.buffer`
        // as the focused window sees it, and there is exactly one of each in
        // the editor — so no other pane may borrow them.
        // `selection_ranges`, not `selection`: a block selection is genuinely
        // several disjoint runs, and its bounding span would paint the middle
        // of every line it covers.
        let selection: Vec<(usize, usize)> = if active {
            editor.selection_ranges()
        } else {
            Vec::new()
        };
        // The other cursors, which like the selection are the focused window's.
        let others: Vec<usize> = match active {
            true => editor.other_cursors().collect(),
            false => Vec::new(),
        };
        // Search hits, for this pane's own window into its own buffer — *every*
        // pane, unlike the selection above, because a hit is a fact about the
        // text rather than about where the keyboard is, and a split showing the
        // same file should show the same matches.
        //
        // Asked for the rows this pane has rather than for the file: see
        // `Editor::search_hits`. `+ 1` because a wrapped line spends several
        // rows on one buffer line, so the last row's line is never past
        // `scroll + rows` and asking for one more costs a line and closes the
        // off-by-one at the bottom edge.
        let hits: Vec<(usize, usize)> = editor.search_hits(
            buf,
            win.view.scroll,
            win.view.scroll + doc_lines(pane, rim, line_h) + 1,
        );
        // Every pane draws its own buffer's spans. Handing an empty slice to
        // anything but the live buffer is what used to make a split lose its
        // colours the moment focus moved.
        let spans: &[Span] = &buf.highlights;
        // ...and its own overlays, for the same reason, asked for line by line
        // below. Priority, since two things now claim the same cell:
        //   1. an overlay's `face` / `background` beats the syntax highlight;
        //   2. among overlapping overlays the *most recently made* wins, and per
        //      attribute — one that sets only a background does not wipe an
        //      earlier one's foreground;
        //   3. the selection and the cursor beat both, because they are claims
        //      about the editor rather than about the text and must never be
        //      paintable over.
        //
        // The cursor is not in this list: it is drawn over the text and not under
        // it, by `cursor.rs`, once the page is done. All this says is whether it
        // is *on* a character or in front of one.
        let block_cursor = editor.mode != Mode::Insert;
        let ligatures = set.ligatures && self.body.ligates();

        let digits = gutter_digits(buf);
        // The *same* question `gutter_w` answers, asked once and used twice.
        // Reading `set.line_numbers` here instead is what put an org buffer's
        // numbers on top of its own first three characters: the width came from
        // the buffer's answer and the ink came from the editor's.
        let numbered = gutter_on(buf, set);
        let gutter = gutter_w(buf, set, cell_w);
        let x0 = doc.x + gutter;
        // Pixels rather than columns, and that is the shape of the whole change
        // that let a line be typeset: how many columns a line has depends on how
        // big its type is and how far its prefix pushed it in, so the pane hands
        // down a width and each line divides it — see [`line_box`].
        let text_w = doc.w - gutter;
        let wrap = zemacs_core::wraps(buf, set);

        // Five shades of the ground and the body colour, and five faces that
        // override them. The ratios are what the renderer mixed before any of
        // these faces existed, which is what makes them the right *fallback*
        // and not merely a plausible one: a theme that names none of them draws
        // exactly what it drew before, so eleven ported themes became
        // cursor-themeable without one of them being touched. See `HlKind`'s UI
        // faces for why they are optional and what `load-theme` does about it.
        let sel_bg = rgb(editor.theme.color(HlKind::Region, mix(bg, fg, 0.28)));
        // A shade of the *accent* rather than of the body colour, which is the
        // one fallback here that is not a grey: a search hit is the editor
        // answering a question you asked, and a theme that never named `match`
        // should still let you tell one from the selection at a glance.
        let hit_bg = rgb(editor.theme.color(HlKind::Match, mix(bg, accent(editor), 0.38)));
        let cursor_c = rgb(editor.theme.color(HlKind::Cursor, mix(bg, fg, 0.85)));
        let num_c = editor.theme.color(HlKind::LineNumber, mix(bg, fg, 0.35));
        let num_cur_c = editor.theme.color(HlKind::LineNumberCurrent, mix(bg, fg, 0.7));
        // The truncation marker is chrome, not a character in the file, so it
        // gets the accent hue rather than a shade of the text colour — dimmed,
        // so it does not out-shout the line it is annotating.
        let marker_c = rgb(mix(bg, accent(editor), 0.75));

        // Highlight spans are whole-buffer char offsets and sorted, so one
        // monotonic cursor walks them alongside the lines — no rescan per line.
        let mut si = 0usize;
        // Pixels the whole pane is drawn up by: the wheel's glide, between
        // rows (`Viewport::scroll_px`). One more row then peeks in at the bottom.
        let px = sub_row_px(win.view.scroll, win.view.scroll_row, win.view.scroll_px).clamp(0, line_h - 1);
        let rows = doc_lines(pane, rim, line_h) + usize::from(px > 0);
        // A view that starts partway into a line, by rows or by pixels, draws
        // that line above the text area's top edge; keep it inside the band.
        let cut = px > 0 || win.view.scroll_row > 0;
        if cut {
            self.set_clip(Area { x: pane.x, y: doc.y, w: pane.w, h: doc.h });
        }
        // What is behind the lines because of where you are, worked out for all of
        // them at once: a selection is one shape, and so is a block of code.
        let chosen = self.chosen_rows(metrics, buf, win, set, pane, rim, &selection);
        let guides = self.guides(buf, win.view.scroll, rows, cur_line, set.tab_width);
        if active {
            self.begin_page();
        }
        // The cursor's *line* is all a relative number needs — `cur_line` above
        // — because the count is of buffer lines. Working out which display row
        // the cursor sits on used to be needed here and is not any more; see
        // `gutter_number`. Per window either way: each pane counts from its own
        // cursor, which is what makes an inactive split's gutter describe
        // itself rather than the focused pane.

        // `row` is a display row in the pane, `line` a buffer line: with
        // wrapping the two advance at different rates.
        let (mut row, mut line) = (0usize, win.view.scroll);
        while row < rows && line < buf.len_lines() {
            let start = buf.line_start(line);
            let len = buf.line_len(line);
            let end = start + len;

            // A line that is folded or hidden occupies no row at all — the one
            // thing an overlay could not do before, since every other payload
            // replaces cells and this makes them stop existing. `row` is
            // deliberately not advanced: the pane's rows are spent on lines that
            // are drawn.
            //
            // The highlight cursor is *not* advanced past it either, and must
            // not be: `spans_for_line` only retires a span that ends before the
            // line it is asked about, so skipping here leaves the walk exactly
            // where the next drawn line needs it.
            //
            // Otherwise everything about where things go on it: `Laid`, which the
            // row counts and the click map have from the same function.
            let Some(laid) = lay_out(metrics, buf, line, text_w, wrap, set.tab_width) else {
                line += 1;
                continue;
            };
            let on = buf.overlays_on(start, end);
            let on = || on.iter().copied();

            let (next, runs) = spans_for_line(spans, si, start, end);
            si = next;

            let ov_runs = overlays_for_line(on(), start, end);
            let links = buf.links_on(line);
            // What the overlays say about the *line*. `pct` is the type size; 100
            // is the body, and on a buffer with no typesetting overlays every
            // derived quantity here collapses to what it was before any of this
            // existed.
            let Laid { style, b: lb, cells, breaks, .. } = &laid;
            let pct = style.scale.max(100);
            // What the glyphs are rasterised at: this line's own scale on top of
            // the window's, snapped back onto the closed step set both were
            // drawn from. Snapped rather than exact because the face cache's
            // bound *is* the number of distinct sizes that can exist — see
            // `MAX_FACES` — so a heading inside a zoomed pane is drawn at the
            // nearest step rather than at the exact product. At zoom 100, which
            // is every unzoomed pane, this is `pct` and nothing has moved.
            let draw_pct = scale_step((u32::from(pct) * u32::from(zoom) / 100) as u16);
            let row_h = lb.tall as i32 * line_h;
            // Where the type sits inside the block of rows it claimed: on the
            // bottom, so the slack is *above* the line. That is the right way up
            // for the case this exists for — a heading gets its air before it and
            // its body text tucked under it — and it is also the only placement
            // that cannot spill: the em box is `line_h * pct/100` tall and the
            // block is `ceil(pct/100)` rows of `line_h`.
            let drop = row_h - scaled(line_h, pct);
            // Shapes to draw over their own blanks, as (first char, how many
            // cells they have, which). The text underneath is left alone, so
            // the columns are what they would be without them.
            let icons: Vec<(usize, i32, &std::sync::Arc<str>)> = ov_runs
                .iter()
                .filter_map(|&(s, e, o)| Some((s, (e - s) as i32, o.icon.as_ref()?)))
                .collect();

            // Search hits as display-cell ranges, resolved once per line so the
            // row loop only has to clip. A hit ends where the text it matched
            // ends: unlike a selection it has no newline to swallow.
            let hit_cells: Vec<(usize, usize)> = hits
                .iter()
                .filter(|&&(s, e)| e > start && s < end)
                .map(|&(s, e)| {
                    (
                        visual_col(cells, s.max(start) - start),
                        visual_col(cells, e.min(end) - start),
                    )
                })
                .collect();

            // Rows this line wants: `Laid::rows`. A *visual* row — one pass across
            // the pane — is `lb.tall` display rows, which is how a scaled line is
            // taller without any fractional row heights existing anywhere.
            //
            // A line taller than the rows left in the pane is cut at the bottom
            // edge; scrolling on shows the rest, cut at the top edge instead.
            let text_rows = breaks.len();
            // Rows of the top line above the pane's edge (`hidden_rows`): whole
            // visual rows are skipped, and the rest of them lift the line that
            // many rows higher, clipped at the top edge — half a heading, or the
            // lower half of a figure.
            let hidden = match line == win.view.scroll {
                true => hidden_rows(metrics, buf, line, text_w, wrap, set.tab_width, win.view.scroll_row),
                false => 0,
            };
            let skip = (hidden.saturating_sub(laid.head) / lb.tall).min(text_rows - 1);
            let lift = hidden - skip * lb.tall;
            let need = laid.rows() - hidden;
            let fits = need.min(rows - row);
            // The text's own rows, after the ones the pictures over it take.
            let left = (rows - row + lift).saturating_sub(laid.head);
            let shown_rows = drawn_rows(left.min(laid.body - skip * lb.tall), lb.tall, text_rows - skip);
            // Where display row `r` of this line is, the ones off the top included.
            let y_of = |r: usize| doc.y + (row as i32 - hidden as i32 + r as i32) * line_h - px;

            if let Some((panel, from, to)) = style.panel {
                let bottom = y_of(laid.rows()).min(doc.y + doc.h);
                let area = Area { x: x0, y: y_of(0), w: text_w, h: bottom - y_of(0) };
                self.draw_panel(editor, buf, line, (from, to), panel, area, line_h);
            }

            // The mark on the line the cursor is on, round all of its rows. A band a
            // config asked for by name has the line instead, and so has a selection,
            // which says better where you are.
            if style.background.is_none() && style.panel.is_none() && line == cur_line && set.current_line && !buf.in_page() && selection.is_empty() {
                let from = y_of(laid.head + skip * lb.tall);
                self.draw_line_mark(editor, pane, doc, from, (shown_rows * lb.tall) as i32 * line_h);
            }

            // Only the focused window of the focused frame gets a solid cursor: two
            // blocks on screen at once is two claims about where typing goes. The
            // others show the outline of theirs.
            let cursor_at = (line == cur_line).then(|| {
                cursor_pos(visual_col(cells, cur_col), breaks, cells.len(), lb.cols)
            });
            let others_at: Vec<(usize, usize)> = others
                .iter()
                .filter(|&&at| (start..=end).contains(&at))
                .map(|&at| {
                    cursor_pos(visual_col(cells, at - start), breaks, cells.len(), lb.cols)
                })
                .collect();

            // ponytail: no horizontal scrolling. A truncated line gives up its
            // last column to the marker; the tail is simply not reachable.
            // Upgrade path: an `hscroll` alongside `scroll`.
            let marker = (!wrap)
                .then(|| truncation_marker(cells.len(), lb.cols))
                .flatten();
            // This line is the visible head of a fold, so it says so.
            let folds_here = fold_starts_in(on(), start, end);

            let mut ri = 0usize;
            for (r, (rs, re)) in wrap_rows(breaks, cells.len())
                .skip(skip)
                .take(shown_rows)
                .enumerate()
            {
                let y = y_of(laid.head + (r + skip) * lb.tall);
                let lx0 = x0 + lb.indent + laid.shift(r + skip);
                // Where column `col` of this row is. Everything on it asks this.
                let at = |col: usize| lx0 + laid.x(rs, col);
                // Where this row's *type* goes. Body text sits at the top of its
                // one row, as it always has, because `drop` is zero when nothing
                // scaled the line.
                let ty = y + drop;
                let cursor_col = cursor_at.and_then(|(cr, cc)| (cr == r + skip).then_some(cc));
                // Every column of this row that has a cursor on it. `cursor_col`
                // is still the one that is *point*, which `caret` is about.
                let on_row = others_at.iter().filter(|o| o.0 == r + skip).map(|o| o.1);
                let cursor_cols: Vec<usize> = cursor_col.into_iter().chain(on_row).collect();
                let on_cursor = |col: usize| cursor_cols.contains(&col);
                if active {
                    self.note_row(!cursor_cols.is_empty());
                }
                // The marker replaces the last cell rather than following it:
                // drawn one column further right it would be the overflow it
                // exists to warn about.
                let shown = marker.unwrap_or(re - rs);

                // A band across the whole pane, and the point of it being a band
                // rather than a run of cell backgrounds: a source block drawn the
                // other way is a stripe as ragged as its own text. It replaces
                // the current-line mark rather than sitting under it — both are
                // backgrounds, and the one a config asked for by name wins.
                let band = style
                    .background
                    .filter(|_| style.panel.is_none())
                    .map(|k| crate::git_marks::face_color(&editor.theme, k, fg));
                if let Some(c) = band {
                    self.fill(pane.x, y, pane.w, row_h, rgb(c));
                }
                if style.rule && r + skip == 0 {
                    self.fill(pane.x, y, pane.w, self.pt(1), rgb(divider_shade(editor)));
                }
                if let (Some(g), true) = (&guides, r + skip == 0) {
                    self.draw_guides(g, line, (y, row_h), at, bg, fg);
                }
                // Tabs behind their text, under everything that says where you are.
                for &(s, e, o) in &ov_runs {
                    let Some(k) = o.badge else { continue };
                    if let Some((a, b)) = row_span((visual_col(cells, s), visual_col(cells, e)), rs, re) {
                        let accent = crate::git_marks::face_color(&editor.theme, k, fg);
                        let (x, h) = (at(a), scaled(line_h, pct));
                        let inset = (h / 12).max(1);
                        let w = at(b) - x;
                        // A little past the letters, into the blanks on either side.
                        let (x, w) = (x - lb.cw / 4, w + lb.cw / 4 * 2);
                        let corner = (h / 4).min(self.radius());
                        self.fill_rounded(x, ty + inset, w, h - 2 * inset, corner, rgb(mix(bg, accent, 0.18)));
                    }
                }
                // Overlay backgrounds go under the selection and the cursor: a
                // config painting a range must not be able to hide where the
                // editor thinks you are.
                for (col, &(_, src)) in cells[rs..rs + shown].iter().enumerate() {
                    if let (_, _, Some(c)) = overlay_face(&ov_runs, src, &editor.theme, fg) {
                        self.fill(at(col), y, at(col + 1) - at(col), row_h, rgb(c));
                    }
                }
                // Search hits, under the selection and over an overlay's
                // background. Under the selection because the two mean
                // different things and only one of them is where you are: a
                // visual block over a run of matches has to stay legible as a
                // block. Over the overlay background for the reason the
                // selection is: a config painting a range must not be able to
                // hide what the editor is telling you about your own search.
                //
                // This is the face `HlKind::Match` was reserved for and left
                // undrawn — every shipped theme has named it since before
                // anything painted it.
                for &h in &hit_cells {
                    if let Some((a, b)) = row_span(h, rs, rs + laid.cols(r + skip)) {
                        self.draw_hit(Area { x: at(a), y, w: at(b) - at(a), h: row_h }, lb.cw, hit_bg);
                    }
                }
                self.draw_chosen(&chosen, y, lb.cw, sel_bg);
                // The prefix, in the gap its own width opened. Every row of the
                // line gets it, continuation rows included — a quote bar with a
                // hole in it where a line wrapped is not a quote bar.
                if let Some((p, face)) = style.prefix {
                    let c = match face {
                        Some(k) => rgb(crate::git_marks::face_color(&editor.theme, k, fg)),
                        None => rgb(fg),
                    };
                    self.draw_run(p, x0 + lb.indent - str_cells(p) as i32 * lb.cw, ty, c, Cut::plain(draw_pct));
                }

                // An *absolute* number belongs to the buffer line, not to each
                // of the rows it occupies: repeating it down a wrapped line
                // would read as several lines, so continuation rows get a blank
                // gutter. A *relative* one is a fact about the row — it counts
                // screen lines, which is what `display-line-numbers-type
                // 'visual` means — so every row gets one. After the stripe,
                // which is painted across the gutter too.
                // A mark in the margin — a diagnostic's severity dot, and the
                // reason this is not a `line_prefix`: it takes no columns off the
                // line, so a marked line stays in column with its neighbours.
                //
                // The first cell of the air `gutter_w` keeps between the numbers
                // and the text; git's bar has the other end of it. First row only:
                // the mark is about the buffer line, the way an absolute number is.
                //
                // No gutter means no margin, so nothing is drawn rather than a
                // column of text being taken — see `Overlay::gutter`.
                if let (Some((g, face)), true) = (style.gutter, gutter > 0 && r == 0) {
                    // Brighter than a line number and dimmer than the text: it is
                    // chrome, but chrome you are meant to notice. A face on the
                    // overlay overrides, the way `line_prefix` takes its colour.
                    let c = match face {
                        Some(k) => rgb(crate::git_marks::face_color(&editor.theme, k, fg)),
                        None => rgb(num_cur_c),
                    };
                    // Clamped to the one column there is. A longer mark would
                    // paint over the first characters of the line, which is
                    // precisely the bug this property exists to not have — and
                    // `…` says "it did not fit" rather than corrupting the code.
                    //
                    // Pane-sized like the numbers beside it, not line-sized: the
                    // gutter is chrome, and a mark next to a 1.5× heading is
                    // still a mark in the same column as every other one.
                    // A little off the number, which it would otherwise touch.
                    let x = doc.x + digits as i32 * cell_w + cell_w / 4;
                    self.draw_run(&truncate(g, 1), x, y, c, Cut::plain(scale_step(zoom)));
                }

                if numbered && r == 0 {
                    let c = if line == cur_line { num_cur_c } else { num_c };
                    // A gutter as quiet as a theme's is chosen on its page, and on a band
                    // it can be the band's own colour: two to one, as on the page.
                    let c = rgb(band.map_or(c, |band| legible(c, band, 2.0)));
                    let n = gutter_number(line, cur_line, set.relative_line_numbers);
                    // The *pane's* size, not the line's: the gutter is chrome
                    // and belongs to the window rather than to the heading it
                    // happens to be beside — so it follows a window's zoom and
                    // ignores an overlay's scale.
                    self.draw_run(
                        &format!("{n:>digits$}"),
                        doc.x,
                        y,
                        c,
                        Cut::plain(scale_step(zoom)),
                    );
                }

                // Operators the font may join, drawn a run at a time and apart under
                // any cursor: `ligature.rs`.
                let mut ops = Operators::default();
                for (col, &(ch, src)) in cells[rs..rs + shown].iter().enumerate() {
                    let x = at(col);
                    while ri < runs.len() && runs[ri].1 <= src {
                        ri += 1;
                    }
                    let linked = links.iter().any(|l| (l.start..l.end).contains(&src));
                    let kind = match runs.get(ri) {
                        _ if linked => HlKind::Link,
                        Some(&(s, _, k)) if s <= src => k,
                        _ => HlKind::Default,
                    };
                    // The face in force: an overlay's if one named a face, the
                    // parser's otherwise. Resolved *once* and then asked both
                    // questions, because a face is one thing — one that is
                    // purple and bold cannot take its hue from this entry of the
                    // theme and its weight from that one.
                    let (of, ofg, _) = overlay_face(&ov_runs, src, &editor.theme, fg);
                    let face = of.unwrap_or(kind);
                    let color = rgb(ofg.unwrap_or_else(|| crate::git_marks::face_color(&editor.theme, face, fg)));
                    // Weight and slant are per *cell*, unlike the size: they pick
                    // which face rasterises the glyph and change no metric, so
                    // `*bold*` really can be three bold characters in the middle
                    // of a body line while `scale` cannot.
                    //
                    // The theme's style for that face is the *bottom* of the same
                    // stack the overlays resolve on, rather than something OR'd
                    // in afterwards. So a bold face and a bold overlay agree
                    // instead of cancelling, and an overlay that says `normal`
                    // out loud can still straighten a face the theme bolded —
                    // which is what makes `Some(false)` different from `None`
                    // once there is anything underneath to be different from.
                    let (bold, italic) = overlay_emphasis(&ov_runs, src, editor.theme.style(face));
                    // Mono, and not a choice: this is the cell grid, where the
                    // cursor's column and the glyph's column are the same
                    // arithmetic. A proportional face here would put them in two
                    // different places on every line with a wide letter in it.
                    let cut = Cut { pct: draw_pct, bold, italic, family: Family::Mono };
                    let (under, through) = overlay_rules(&ov_runs, src);
                    if (linked || under) && ch != PICTURE_CELL {
                        self.fill(x, y + row_h - 2, lb.cw, 1, color);
                    }
                    if let Some(k) = overlay_wave(&ov_runs, src).filter(|_| ch != PICTURE_CELL) {
                        let ink = crate::git_marks::face_color(&editor.theme, k, fg);
                        self.draw_wave(x, y + row_h, lb.cw, rgb(ink));
                    }
                    if through && ch != PICTURE_CELL {
                        self.fill(x, ty + scaled(line_h, pct) * 11 / 20, lb.cw, (line_h / 18).max(1), color);
                    }
                    if let Some(&(_, n, path)) = icons.iter().find(|i| i.0 == src) {
                        // As tall as the letters beside it look, and inside the
                        // cells it was given: an icon must not reach the name.
                        let px = (n * lb.cw).min(row_h) * 94 / 100;
                        self.draw_icon(path, x + (n * lb.cw - px) / 2, y + (row_h - px) / 2, px, color);
                    }
                    if ch == PICTURE_CELL {
                        continue;
                    }
                    if ligatures && ops.hold(&cells[rs..rs + shown], col, block_cursor, on_cursor) {
                        ops.gather(ch, x, (color, cut), |run, x, ink| {
                            self.draw_operators(run, x, ty, lb.cw, ink)
                        });
                    } else {
                        self.draw_glyph(ch, x, ty, color, cut);
                    }
                }
                // Images last of the text, over the blanks their substitution
                // reserved. One that started on an earlier display row is
                // skipped rather than clipped — a wrapped line's continuation
                // has no column for it.
                for p in &laid.within {
                    if p.col < rs || p.col >= re {
                        continue;
                    }
                    let x = at(p.col - rs);
                    match (&p.overlay.film, p.overlay.image) {
                        (Some(film), _) => self.draw_film(editor, film, win.id, (x, y), video::screen(pane, rim.foot)),
                        (None, Some(id)) => self.draw_image(editor, id, p, x, y),
                        (None, None) => {}
                    }
                }
                if let Some(mc) = marker {
                    self.draw_glyph(LineOverflow::MARKER, at(mc), ty, marker_c, Cut::plain(draw_pct));
                }
                // The fold indicator, one glyph past the head line's own text on
                // the last row it occupies, in the same accent-tinted shade the
                // truncation marker gets: both are the renderer admitting there
                // is more than it drew. ponytail: on a line that exactly fills
                // the pane it lands on the last column and covers a character,
                // which is the same trade the truncation marker already makes.
                if folds_here && r + 1 == shown_rows && lb.cols > 0 {
                    let col = shown.min(lb.cols - 1);
                    let x = at(col);
                    self.draw_glyph(FOLD_MARKER, x, ty, marker_c, Cut::plain(draw_pct));
                }
                // Who wrote this line, after the last of its rows.
                if active && set.inline_blame && line == cur_line && r + skip + 1 == text_rows {
                    if let Some((_, text)) = buf.git.blame.as_ref().filter(|(at, _)| (start..=end).contains(at)) {
                        let x = at(shown + usize::from(folds_here));
                        self.draw_blame(editor, text, x, y + row_h - line_h, pane.x + pane.w, zoom);
                    }
                }

                for &cc in &cursor_cols {
                    let x = at(cc);
                    // As wide as the character under it: a one-cell block on 漢
                    // covers half of it. A tab's cells are spaces, so this leaves
                    // tabs at one.
                    let w = cells.get(rs + cc).map_or(1, |&(c, _)| char_cells(c).max(1));
                    let here = self.caret_box(x, ty, w as i32 * lb.cw, draw_pct);
                    let point = cursor_col == Some(cc);
                    match active {
                        true => self.note_cursor(here, point),
                        false => self.draw_other_caret(here, cursor_c),
                    }
                    if point && active {
                        self.caret = Some(Caret { x, y, cw: lb.cw, row_h });
                    }
                }
            }
            // The pictures beside the text rather than in it, each in the middle of
            // the rows it has.
            let mut at = 0;
            for (p, under) in laid.above.iter().map(|p| (p, false)).chain(laid.under.iter().map(|p| (p, true))) {
                if under {
                    at = at.max(laid.head + laid.body);
                }
                let tall = laid.picture_rows(p);
                if let Some((id, image)) = p.overlay.image.and_then(|id| Some((id, editor.image(id)?))) {
                    let x = x0 + lb.indent + laid.picture_margin(p);
                    let y = y_of(at) + (tall as i32 * line_h - p.h as i32) / 2;
                    self.blit_image(id, image, x, y, p.w, p.h);
                }
                at += tall;
            }
            let mut at = at.max(laid.head + laid.body);
            for (column, film) in films_under(buf, line) {
                let place = (x0 + column as i32 * cell_w, y_of(at));
                self.draw_film(editor, film, win.id, place, video::screen(pane, rim.foot));
                at += film.size.1.div_ceil(line_h.max(1) as u32) as usize;
            }
            // Once for all of the line's rows, and after them: a band behind one is
            // painted across the margin this is in. All of its
            // rows, the ones off either edge of the pane too: a notch belongs to
            // the last of them, not to the last on screen.
            if set.git_gutter && !buf.git.hunks.is_empty() {
                let at = |row: i32| doc.y + row * line_h - px;
                let top = row as i32 - hidden as i32;
                let ys = (at(top), at(top + (hidden + need) as i32), at(rows as i32));
                self.draw_git_marks(editor, buf, (start, end), (pane.x, x0), ys);
            }
            if let Some(k) = style.bar {
                let (top, bottom) = (y_of(0).max(doc.y), y_of(laid.rows()).min(doc.y + doc.h));
                let c = rgb(crate::git_marks::face_color(&editor.theme, k, fg));
                self.fill(pane.x, top, self.pt(3), (bottom - top).max(0), c);
            }
            row += fits;
            line += 1;
        }
        self.carets.noting = false;
        if cut {
            self.set_clip(Area { h: doc.y + doc.h - pane.y, ..pane });
        }
        if px > 0 {
            // The part row at the top goes under the edge and is not cut off by it.
            let soft = self.pt(7).min(px);
            self.fade_top(pane.x, pane.w, doc.y, doc.y + soft, self.sheet);
        }
    }

    /// The part of a [`Panel`](zemacs_core::Panel) behind one line of it, `area`
    /// being that line's rows. `range` is the overlay the panel is on.
    ///
    /// The first line has the round top corners and the last the round bottom
    /// ones, and where the line beyond is blank the box reaches a little into it:
    /// text against the edge of its box looks cut off, and a row of nothing to
    /// put that right would be a row of nothing in every block.
    #[allow(clippy::too_many_arguments)]
    fn draw_panel(
        &mut self,
        editor: &Editor,
        buf: &Buffer,
        line: usize,
        (from, to): (usize, usize),
        panel: zemacs_core::Panel,
        mut area: Area,
        line_h: i32,
    ) {
        let drawn = |l: &usize| buf.fold_over(*l).is_none();
        let above = (0..line).rev().find(drawn);
        let below = (line + 1..buf.len_lines()).find(drawn);
        let first = above.is_none_or(|l| buf.line_end(l) < from);
        let last = below.is_none_or(|l| buf.line_start(l) >= to);
        let blank = |l: Option<usize>| l.is_none_or(|l| buf.line_len(l) == 0);
        let spill = line_h * 2 / 5;
        if first && blank(above) {
            area = Area { y: area.y - spill, h: area.h + spill, ..area };
        }
        if last && blank(below) {
            area.h += spill;
        }
        let set = &editor.settings;
        let accent = crate::git_marks::face_color(&editor.theme, panel.face, set.foreground);
        // A box with a bar has the bar to be known by; one without has only this.
        let ground = mix(set.background, accent, if panel.bar { 0.09 } else { 0.07 });
        // As round as the theme's own panels, and no rounder than suits a line of text.
        let radius = (line_h / 4).min(self.radius());
        self.fill_round_ends(area.x, area.y, area.w, area.h, radius, rgb(ground), (first, last));
        if panel.bar {
            let w = (line_h / 8).max(2);
            self.fill(area.x, area.y, w, area.h, rgb(mix(set.background, accent, 0.85)));
        }
    }

    /// Draw a terminal's cell grid.
    ///
    /// Deliberately not the text path. A terminal carries a colour per cell and
    /// its own cursor, and both are gone by the time the grid has been
    /// flattened into the buffer's rope — the rope is what the buffer switcher
    /// and `buffer-string` read, this is what the eye reads.
    ///
    /// Rows past the bottom of the pane are dropped rather than scrolled: the
    /// grid is sized to the pane by `Term::sync`, so an overflowing row means a
    /// resize is one frame behind, not that there is anything more to show.
    /// `active` is whether it has the keyboard, and so a solid cursor.
    pub(crate) fn draw_terminal(&mut self, screen: &Screen, doc: Area, bg: Color, cursor: Color, active: bool) {
        for row in 0..screen.rows {
            let y = doc.y + row as i32 * self.line_h;
            if y + self.line_h > doc.y + doc.h {
                break;
            }
            for col in 0..screen.cols {
                let x = doc.x + col as i32 * self.cell_w;
                if x + self.cell_w > doc.x + doc.w {
                    break;
                }
                let Some(cell) = screen.cell(row, col) else {
                    continue;
                };
                let cell_bg = Color::RGB(cell.bg[0], cell.bg[1], cell.bg[2]);
                // Only when it differs from the pane's own background: an 80×24
                // grid is 1920 fills a frame, nearly all of them the same colour
                // the pane was already cleared to.
                if cell_bg != bg {
                    self.fill(x, y, self.cell_w, self.line_h, cell_bg);
                }
                let cell_fg = Color::RGB(cell.fg[0], cell.fg[1], cell.fg[2]);
                let cut = Cut { bold: cell.bold, italic: cell.italic, ..Cut::plain(100) };
                self.draw_glyph(cell.c, x, y, cell_fg, cut);
                // The *foreground*. It was `cell_bg`, which drew every underline
                // in the colour of the thing behind it — and since almost every
                // cell keeps the pane's own background, that is an underline
                // painted in the background over the background. Invisible, on
                // exactly the cells where an underline is most often asked for.
                if cell.underline {
                    self.fill(x, y + self.line_h - 1, self.cell_w, 1, cell_fg);
                }
            }
        }

        // The cursor last, so it sits over the character it is on and that
        // character is redrawn in the background colour to stay legible. In the
        // look's shape and at once: a program that moves its cursor about to draw
        // would have it chase across the window, and one that wants a blink of it
        // does its own.
        if let Some((row, col)) = screen.cursor {
            let (x, y) = (
                doc.x + col as i32 * self.cell_w,
                doc.y + row as i32 * self.line_h,
            );
            if x + self.cell_w <= doc.x + doc.w && y + self.line_h <= doc.y + doc.h {
                let here = self.caret_box(x, y, self.cell_w, 100);
                match active {
                    true => self.draw_caret(self.look.cursor, here, cursor, self.carets.attended, |r| {
                        if let Some(cell) = screen.cell(row, col) {
                            let cut = Cut { bold: cell.bold, italic: cell.italic, ..Cut::plain(100) };
                            r.draw_glyph(cell.c, x, y, bg, cut);
                        }
                    }),
                    false => self.draw_other_caret(here, cursor),
                }
            }
        }
    }
}

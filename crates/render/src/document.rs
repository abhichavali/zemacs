//! One pane's document: [`Renderer::draw_document`], the text grid with its
//! highlights, selection, overlays, images and caret — and a terminal's cell
//! grid, which is drawn instead of the text.

use super::*;
use crate::git_marks::face_color;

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
        status_h: i32,
        active: bool,
    ) {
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
        let doc = doc_rect(pane, status_h, measure_px(buf, set, cell_w));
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
            win.view.scroll + doc_lines(pane, status_h, line_h) + 1,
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
        let cur_bg = rgb(editor.theme.color(HlKind::CurrentLine, mix(bg, fg, 0.05)));
        let cursor_c = rgb(editor.theme.color(HlKind::Cursor, mix(bg, fg, 0.85)));
        let num_c = rgb(editor.theme.color(HlKind::LineNumber, mix(bg, fg, 0.35)));
        let num_cur_c = rgb(editor.theme.color(HlKind::LineNumberCurrent, mix(bg, fg, 0.7)));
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
        let rows = doc_lines(pane, status_h, line_h) + usize::from(px > 0);
        // A view that starts partway into a line, by rows or by pixels, draws
        // that line above the text area's top edge; keep it inside the band.
        let cut = px > 0 || win.view.scroll_row > 0;
        if cut {
            self.set_clip(Area { x: pane.x, y: doc.y, w: pane.w, h: doc.h });
        }
        // The cursor's *line* is all a relative number needs — `cur_line` above
        // — because the count is of buffer lines. Working out which display row
        // the cursor sits on used to be needed here and is not any more; see
        // `gutter_number`. Per window either way: each pane counts from its own
        // cursor, which is what makes an inactive split's gutter describe
        // itself rather than the focused pane.

        // Where the fill column is, for the code whose Enter key goes by it. Down
        // the whole pane first, then again over each row's bands.
        //
        // ponytail: `fill-column` is the live buffer's, so with two projects side
        // by side the other pane's rule is where this one's edge is. The way up is
        // the column on the buffer, as `text_width` is.
        let ruled = matches!(buf.language.as_deref(), Some("python" | "c" | "cpp"));
        let ruler = (set.fill_column_ruler && ruled && set.fill_column < visible_cols(text_w, cell_w))
            .then(|| x0 + set.fill_column as i32 * cell_w);
        let ruler_c = rgb(mix(bg, fg, 0.12));
        if let Some(x) = ruler {
            self.fill(x, doc.y, 1, doc.h, ruler_c);
        }

        // `row` is a display row in the pane, `line` a buffer line: with
        // wrapping the two advance at different rates.
        let (mut row, mut line) = (0usize, win.view.scroll);
        while row < rows && line < buf.len_lines() {
            let start = buf.line_start(line);
            let len = buf.line_len(line);
            let end = start + len;

            // Everything on the line, once, for the four questions below.
            let on = buf.overlays_on(start, end);
            let on = || on.iter().copied();

            // A folded line occupies no row at all — the one thing an overlay
            // could not do before, since every other payload replaces cells and
            // this makes them stop existing. `row` is deliberately not advanced:
            // the pane's rows are spent on lines that are drawn.
            //
            // The highlight cursor is *not* advanced past it either, and must
            // not be: `spans_for_line` only retires a span that ends before the
            // line it is asked about, so skipping here leaves the walk exactly
            // where the next drawn line needs it.
            if fold_hiding(on(), start).is_some() {
                line += 1;
                continue;
            }

            let (next, runs) = spans_for_line(spans, si, start, end);
            si = next;

            let ov_runs = overlays_for_line(on(), start, end);
            let links = buf.links_on(line);
            // What the overlays say about the *line*, resolved before its cells
            // because the cell width it decides is the unit everything below is
            // measured in. `pct` is the type size; 100 is the body, and on a
            // buffer with no typesetting overlays every derived quantity here
            // collapses to what it was before any of this existed.
            let style = line_style(on(), start, end);
            let pct = style.scale.max(100);
            // What the glyphs are rasterised at: this line's own scale on top of
            // the window's, snapped back onto the closed step set both were
            // drawn from. Snapped rather than exact because the face cache's
            // bound *is* the number of distinct sizes that can exist — see
            // `MAX_FACES` — so a heading inside a zoomed pane is drawn at the
            // nearest step rather than at the exact product. At zoom 100, which
            // is every unzoomed pane, this is `pct` and nothing has moved.
            let draw_pct = scale_step((u32::from(pct) * u32::from(zoom) / 100) as u16);
            let lb = line_box(&style, text_w, cell_w);
            let lx0 = x0 + lb.indent;
            let row_h = lb.tall as i32 * line_h;
            // Where the type sits inside the block of rows it claimed: on the
            // bottom, so the slack is *above* the line. That is the right way up
            // for the case this exists for — a heading gets its air before it and
            // its body text tucked under it — and it is also the only placement
            // that cannot spill: the em box is `line_h * pct/100` tall and the
            // block is `ceil(pct/100)` rows of `line_h`.
            let drop = row_h - scaled(line_h, pct);
            let mut cells = expand_line(&buf.slice_string(start, end), set.tab_width);
            // `display` and an image both *replace* the cells they cover, which
            // is what makes wrapping, the cursor and the selection follow the
            // substitution instead of having to be told about it separately.
            //
            // An overlay reaching onto later lines substitutes on the first one
            // and blanks the rest: one image, then the empty rows its own source
            // lines have become.
            let mut images: Vec<(usize, zemacs_core::ImageId)> = Vec::new();
            // Rows this line must own whatever its text says — the one thing in
            // the renderer that makes a row's height variable. See `need` below.
            //
            // Asked of [`image_tall`] rather than accumulated in the loop below,
            // which is where it used to be: `line_rows`, `visible_lines` and
            // `offset_at` had no way to ask, so they counted a line's text rows
            // and the draw pass counted more. One function, four callers, and
            // they can no longer drift apart.
            let tall = image_tall(metrics, buf, line);
            if !ov_runs.is_empty() {
                // Images first, `display` strings after, and the order is the
                // rule rather than a tidy-up: [`substitute`] gives the earliest
                // start the range, and the sort below is stable, so an overlay
                // carrying both draws as an image — while one whose bitmap has
                // not been rasterised yet still falls back to its string.
                let mut subs: Vec<(usize, usize, String)> = Vec::new();
                for &(s, e, o) in &ov_runs {
                    let Some((id, img)) = o.image.and_then(|i| editor.image(i).map(|g| (i, g)))
                    else {
                        continue; // no bitmap: `display_subs` below has the say
                    };
                    if o.start < start {
                        // A continuation row of a multi-line fragment: blank,
                        // and no blit — the bitmap belongs to the first row.
                        subs.push((s, e, String::new()));
                        continue;
                    }
                    images.push((s, id));
                    subs.push((s, e, " ".repeat(image_cells(img.width, lb.cw))));
                }
                // The half core also computes, from the same list, so that the
                // cells `j` counted and the cells drawn here are the same cells.
                subs.extend(display_subs(
                    ov_runs.iter().map(|&(_, _, o)| o),
                    start,
                    end,
                ));
                if !subs.is_empty() {
                    subs.sort_by_key(|&(s, _, _)| s);
                    cells = substitute(&cells, &subs);
                    // The blit needs a *column*, and the substitution is what
                    // decided which one, so this cannot be worked out earlier.
                    for entry in &mut images {
                        entry.0 = visual_col(&cells, entry.0);
                    }
                }
            }

            // Selection as display-cell ranges, resolved once per line so the
            // row loop only has to clip. `end + 1` is the newline, kept as one
            // trailing cell so a linewise selection visibly swallows the break.
            let sel_cells: Vec<(usize, usize)> = selection
                .iter()
                .filter(|&&(s, e)| e > start && s <= end)
                .map(|&(s, e)| {
                    let b = e.min(end + 1) - start;
                    (
                        visual_col(&cells, s.max(start) - start),
                        if b > len { cells.len() + 1 } else { visual_col(&cells, b) },
                    )
                })
                .collect();
            // The same conversion for the search hits, and deliberately not the
            // same *clamp*: a hit ends where the text it matched ends, so there
            // is no newline to swallow and nothing that should reach the margin.
            let hit_cells: Vec<(usize, usize)> = hits
                .iter()
                .filter(|&&(s, e)| e > start && s < end)
                .map(|&(s, e)| {
                    (
                        visual_col(&cells, s.max(start) - start),
                        visual_col(&cells, e.min(end) - start),
                    )
                })
                .collect();

            // Rows this line wants. Three claims, resolved as a `max` on one
            // integer rather than a table: what its text needs at its own type
            // size, and never fewer than what an image on it needs.
            //
            // A *visual* row — one pass across the pane — is `lb.tall` display
            // rows, which is how a scaled line is taller without any fractional
            // row heights existing anywhere. `image_rows` established the shape
            // (a line may own several rows) and this reuses it rather than
            // teaching `doc_lines`, `line_rows`, `cursor_pane_row`, `scroll` and
            // `offset_at` about pixels.
            //
            // A line taller than the rows left in the pane is cut at the bottom
            // edge; scrolling on shows the rest, cut at the top edge instead.
            //
            // `tall` is `image_tall`, which `line_rows` and `offset_at` now ask
            // too — so `need` here, the row count `scroll` clamps against and the
            // row a click lands on are the same arithmetic in three places
            // instead of one place and two approximations of it.
            //
            // ponytail: the *cells* an image reserves are still counted by the
            // renderer alone — `image_cells` above is a pixel width over a cell
            // width, and core's `Editor::line_cells` counts the fragment's source
            // text instead. Ceiling: `j` onto a line carrying an inline `$x_1$`
            // lands off by the difference. Rows were the half that mattered,
            // because rows are what `scroll` and a click are counted in; columns
            // want the cell width parked on the editor beside `wrap_cols`.
            // Where this line breaks, once, for every question below: the row
            // count, the cursor's row and column, and the range each row draws.
            // Truncation is the degenerate list — one row holding everything —
            // so the loop below needs no second shape for it.
            let breaks = if wrap {
                wrap_breaks(&cells, lb.cols)
            } else {
                vec![0]
            };
            let text_rows = breaks.len();
            // Rows of the top line above the pane's edge (`hidden_rows`): whole
            // visual rows are skipped, and the rest of them lift the line that
            // many rows higher, clipped at the top edge — half a heading, or the
            // lower half of a figure.
            let hidden = match line == win.view.scroll {
                true => hidden_rows(metrics, buf, line, text_w, wrap, set.tab_width, win.view.scroll_row),
                false => 0,
            };
            let skip = (hidden / lb.tall).min(text_rows - 1);
            let lift = hidden - skip * lb.tall;
            let need = (text_rows * lb.tall).max(tall) - skip * lb.tall - lift;
            let fits = need.min(rows - row);
            let shown_rows = drawn_rows(fits, lb.tall, text_rows - skip);

            // Only the focused window of the focused frame gets a cursor: two
            // blocks on screen at once is two claims about where typing goes.
            let cursor_at = (active && line == cur_line).then(|| {
                cursor_pos(visual_col(&cells, cur_col), &breaks, cells.len(), lb.cols)
            });
            let others_at: Vec<(usize, usize)> = others
                .iter()
                .filter(|&&at| (start..=end).contains(&at))
                .map(|&at| {
                    cursor_pos(visual_col(&cells, at - start), &breaks, cells.len(), lb.cols)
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
            for (r, (rs, re)) in wrap_rows(&breaks, cells.len())
                .skip(skip)
                .take(shown_rows)
                .enumerate()
            {
                let y = doc.y + ((row + r * lb.tall) as i32 - lift as i32) * line_h - px;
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
                // The marker replaces the last cell rather than following it:
                // drawn one column further right it would be the overflow it
                // exists to warn about.
                let shown = marker.unwrap_or(re - rs);

                // A band across the whole pane, and the point of it being a band
                // rather than a run of cell backgrounds: a source block drawn the
                // other way is a stripe as ragged as its own text. It replaces
                // the current-line stripe rather than sitting under it — both are
                // backgrounds, and the one a config asked for by name wins.
                match style.background {
                    Some(k) => {
                        let c = rgb(editor.theme.color(k, fg));
                        self.fill(pane.x, y, pane.w, row_h, c);
                    }
                    None if line == cur_line && selection.is_empty() => {
                        self.fill(pane.x, y, pane.w, row_h, cur_bg);
                    }
                    None => {}
                }
                if let Some(x) = ruler {
                    self.fill(x, y, 1, row_h, ruler_c);
                }
                // Overlay backgrounds go under the selection and the cursor: a
                // config painting a range must not be able to hide where the
                // editor thinks you are.
                for (col, &(_, src)) in cells[rs..rs + shown].iter().enumerate() {
                    if let (_, _, Some(c)) = overlay_face(&ov_runs, src, &editor.theme, fg) {
                        let x = lx0 + col as i32 * lb.cw;
                        self.fill(x, y, lb.cw, row_h, rgb(c));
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
                    if let Some((a, b)) = row_span(h, rs, rs + lb.cols) {
                        let x = lx0 + a as i32 * lb.cw;
                        self.fill(x, y, (b - a) as i32 * lb.cw, row_h, hit_bg);
                    }
                }
                // Clipped to the pane's edge rather than to `re`, deliberately:
                // a linewise selection runs one cell past the line's last
                // character to swallow the newline, and on a row that word wrap
                // ended early the highlight should still reach the margin — a
                // selected paragraph with ragged right edges reads as several
                // selections.
                for &s in &sel_cells {
                    if let Some((a, b)) = row_span(s, rs, rs + lb.cols) {
                        let x = lx0 + a as i32 * lb.cw;
                        self.fill(x, y, (b - a) as i32 * lb.cw, row_h, sel_bg);
                    }
                }
                // The prefix, in the gap its own width opened. Every row of the
                // line gets it, continuation rows included — a quote bar with a
                // hole in it where a line wrapped is not a quote bar.
                if let Some((p, face)) = style.prefix {
                    let c = match face {
                        Some(k) => rgb(editor.theme.color(k, fg)),
                        None => rgb(fg),
                    };
                    self.draw_run(p, x0, ty, c, Cut::plain(draw_pct));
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
                // The spare column `gutter_w` reserves between the numbers and
                // the text, which is exactly the one cell of air a mark wants and
                // is why nothing had to grow to fit this. First row only: the
                // mark is about the buffer line, the way an absolute number is.
                //
                // No gutter means no margin, so nothing is drawn rather than a
                // column of text being taken — see `Overlay::gutter`.
                if let (Some((g, face)), true) = (style.gutter, gutter > 0 && r == 0) {
                    // Brighter than a line number and dimmer than the text: it is
                    // chrome, but chrome you are meant to notice. A face on the
                    // overlay overrides, the way `line_prefix` takes its colour.
                    let c = match face {
                        Some(k) => rgb(face_color(&editor.theme, k, fg)),
                        None => num_cur_c,
                    };
                    // Clamped to the one column there is. A longer mark would
                    // paint over the first characters of the line, which is
                    // precisely the bug this property exists to not have — and
                    // `…` says "it did not fit" rather than corrupting the code.
                    //
                    // Pane-sized like the numbers beside it, not line-sized: the
                    // gutter is chrome, and a mark next to a 1.5× heading is
                    // still a mark in the same column as every other one.
                    let x = doc.x + digits as i32 * cell_w;
                    self.draw_run(&truncate(g, 1), x, y, c, Cut::plain(scale_step(zoom)));
                }

                if numbered && r == 0 {
                    let c = if line == cur_line { num_cur_c } else { num_c };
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

                if block_cursor {
                    for &cc in &cursor_cols {
                        let x = lx0 + cc as i32 * lb.cw;
                        // As wide as the character under it. A one-cell block on
                        // 漢 covers half a glyph and knocks out the whole of it,
                        // so the character under the cursor would vanish. A
                        // tab's cells are spaces, so this leaves tabs at one.
                        let w = cells.get(rs + cc).map_or(1, |&(c, _)| char_cells(c).max(1));
                        self.draw_cursor(x, y, w as i32 * lb.cw, row_h, pane, cursor_c);
                        if cursor_col == Some(cc) {
                            self.caret = Some(Caret { x, y, cw: lb.cw, row_h });
                        }
                    }
                }

                // Operators the font may join, drawn a run at a time and apart under
                // any cursor: `ligature.rs`.
                let mut ops = Operators::default();
                for (col, &(ch, src)) in cells[rs..rs + shown].iter().enumerate() {
                    let x = lx0 + col as i32 * lb.cw;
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
                    let color = if block_cursor && on_cursor(col) {
                        rgb(bg) // knocked out of the cursor block
                    } else {
                        rgb(ofg.unwrap_or_else(|| editor.theme.color(face, fg)))
                    };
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
                    if linked {
                        self.fill(x, y + row_h - 2, lb.cw, 1, color);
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
                for &(vc, id) in &images {
                    if vc < rs || vc >= re {
                        continue;
                    }
                    let x = lx0 + (vc - rs) as i32 * lb.cw;
                    self.draw_image(editor, id, x, y);
                }
                if let Some(mc) = marker {
                    let c = if block_cursor && on_cursor(mc) {
                        rgb(bg)
                    } else {
                        marker_c
                    };
                    let x = lx0 + mc as i32 * lb.cw;
                    self.draw_glyph(LineOverflow::MARKER, x, ty, c, Cut::plain(draw_pct));
                }
                // The fold indicator, one glyph past the head line's own text on
                // the last row it occupies, in the same accent-tinted shade the
                // truncation marker gets: both are the renderer admitting there
                // is more than it drew. ponytail: on a line that exactly fills
                // the pane it lands on the last column and covers a character,
                // which is the same trade the truncation marker already makes.
                if folds_here && r + 1 == shown_rows && lb.cols > 0 {
                    let col = shown.min(lb.cols - 1);
                    let x = lx0 + col as i32 * lb.cw;
                    self.draw_glyph(FOLD_MARKER, x, ty, marker_c, Cut::plain(draw_pct));
                }
                // The waves, over the text's descenders rather than under the row
                // below: there is no gap between rows to put them in.
                for &(s, e, o) in &ov_runs {
                    let Some(k) = o.underline else { continue };
                    let (a, b) = (visual_col(&cells, s), visual_col(&cells, e));
                    // Something to see where a range covers only the line's end.
                    if let Some((a, b)) = row_span((a, b.max(a + 1)), rs, rs + lb.cols) {
                        let c = rgb(face_color(&editor.theme, k, fg));
                        self.draw_wave(lx0 + a as i32 * lb.cw, y + row_h, (b - a) as i32 * lb.cw, c);
                    }
                }
                // What is said about the line, after the last of its rows: what is
                // wrong with it, or else who wrote it.
                if r + skip + 1 == text_rows {
                    let here = active && line == cur_line;
                    let wrong = |k| matches!(k, Some(HlKind::Error | HlKind::Warning));
                    let note = style.after.filter(|&(_, k)| match set.inline_diagnostics {
                        _ if !wrong(k) => true,
                        // Half a line is always wrong, and saying so moves about
                        // beside the letters as they are typed.
                        _ if here && editor.mode == Mode::Insert => false,
                        InlineDiagnostics::All => true,
                        InlineDiagnostics::Line => here,
                        InlineDiagnostics::Off => false,
                    });
                    let blame = || {
                        let (at, text) = buf.git.blame.as_ref()?;
                        (here && set.inline_blame && (start..=end).contains(at))
                            .then_some((text.as_str(), None))
                    };
                    if let Some((text, k)) = note.or_else(blame) {
                        let x = lx0 + (shown + usize::from(folds_here)) as i32 * lb.cw;
                        let k = k.unwrap_or(HlKind::Comment);
                        self.draw_note(editor, text, k, x, y + row_h - line_h, pane.x + pane.w, zoom);
                    }
                }

                if !block_cursor {
                    for &cc in &cursor_cols {
                        let x = lx0 + cc as i32 * lb.cw;
                        self.draw_cursor(x, y, 2, row_h, pane, cursor_c);
                        // The bar cursor, which is Insert mode, which is the
                        // only mode the completion popup is ever up in — so of
                        // the two this is the one that matters. Both record it
                        // anyway: `caret` is "where point is", and answering
                        // that only in one mode would be a trap for the next
                        // surface that wants it.
                        if cursor_col == Some(cc) {
                            self.caret = Some(Caret { x, y, cw: lb.cw, row_h });
                        }
                    }
                }
            }
            // Once for all of the line's rows, and after them: the current-line
            // stripe of each is painted across the margin this is in. All of its
            // rows, the ones off either edge of the pane too: a notch belongs to
            // the last of them, not to the last on screen.
            if set.git_gutter && !buf.git.hunks.is_empty() {
                let at = |row: i32| doc.y + row * line_h - px;
                let top = row as i32 - hidden as i32;
                let ys = (at(top), at(top + (hidden + need) as i32), at(rows as i32));
                self.draw_git_marks(editor, buf, (start, end), doc.x, ys);
            }
            row += fits;
            line += 1;
        }
        if cut {
            self.set_clip(pane);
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
    pub(crate) fn draw_terminal(&mut self, screen: &Screen, doc: Area, bg: Color, cursor: Color) {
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
                self.draw_char(cell.c, x, y, cell_fg);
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

        // The block cursor last, so it sits over the character it is on and
        // that character is redrawn in the background colour to stay legible.
        if let Some((row, col)) = screen.cursor {
            let (x, y) = (
                doc.x + col as i32 * self.cell_w,
                doc.y + row as i32 * self.line_h,
            );
            if x + self.cell_w <= doc.x + doc.w && y + self.line_h <= doc.y + doc.h {
                self.fill(x, y, self.cell_w, self.line_h, cursor);
                if let Some(cell) = screen.cell(row, col) {
                    self.draw_char(cell.c, x, y, bg);
                }
            }
        }
    }
}

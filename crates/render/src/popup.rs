//! The floating surfaces — the completion popup, which-key, corfu and its doc
//! box, the right-click menu, the hover box and the notice — and the geometry
//! of where each one sits.

use super::*;

/// Most candidate rows a popup will ever ask for. The real count is also capped
/// by what fits above the document — see [`bottom_popup`] / [`center_popup`].
const POPUP_ROWS: usize = 10;

/// Centered popup width as a percentage of the window, then clamped to these
/// column counts so it is neither a slit on a small window nor a full-bleed
/// banner on a 5K one.
pub(crate) const CENTER_PCT: i32 = 66;

const CENTER_MIN_COLS: i32 = 40;

/// Whether the open prompt is drawn in a popup (input line included) rather
/// than on the status strip — which then has no need to repeat it.
///
/// A question with no candidate list — a `read-string`, or the
/// yes-or-no guard in front of a discard — gets the centered box too
/// when that is the style, minus the rows. The complaint it answers is
/// that such a prompt landed on the modeline of whichever pane was
/// focused, one line high, in the corner. `:` and `/` stay on the strip:
/// `/` moves the buffer under it as you type, and a scrim over the match
/// would hide the one thing an incremental search exists to show.
pub(crate) fn popup_draws_input(editor: &Editor) -> bool {
    let Some(p) = editor.prompt.as_ref() else {
        return false;
    };
    let style = editor.settings.completion_style;
    let asking = matches!(p.kind, zemacs_core::PromptKind::Lisp { .. } | zemacs_core::PromptKind::Confirm);
    style != CompletionStyle::Minibuffer
        && (p.completes() || (style == CompletionStyle::Center && asking))
}

/// What the picker's input starts with, where the label used to be repeated:
/// the label is the panel's title now.
const PICKER_GLYPH: &str = "❯ ";

/// The frame of a picker with a preview pane: most of the window, centred. `None`
/// when the window is too small to split into a list and a preview worth
/// reading, which falls back to the single column.
pub(crate) fn picker_box(w: i32, avail: i32, line_h: i32, cell_w: i32) -> Option<Popup> {
    if w < 100 * cell_w || avail < 14 * line_h {
        return None;
    }
    let bw = (w * 9 / 10).min(220 * cell_w);
    let bh = (avail * 85 / 100).min(avail - 2 * line_h);
    Some(Popup { x: (w - bw) / 2, y: (avail - bh) / 2, w: bw, h: bh, rows: 0 })
}

pub(crate) const CENTER_MAX_COLS: i32 = 100;

impl Renderer {
    // --- completion popup -------------------------------------------------

    /// The candidate list for a completing prompt, in whichever of the two
    /// popup styles is configured. A no-op for `Minibuffer`, for `:`/`/` (they
    /// have no candidates) and when no prompt is open — in all three cases the
    /// status strip drawn above is already the whole story.
    ///
    /// One function rather than one per style: the two boxes differ in where
    /// they sit and whether they have a frame, not in how a row is drawn.
    pub(crate) fn draw_completion(&mut self, editor: &Editor, w: i32, h: i32, status_h: i32) {
        let Some(p) = editor.prompt.as_ref() else {
            return;
        };
        if !popup_draws_input(editor) {
            return;
        }
        let listing = p.completes();
        if editor.settings.completion_style == CompletionStyle::Center {
            return self.draw_picker(editor, p, w, h, status_h, listing);
        }

        // One row for "no matches" so the box never collapses to nothing, and
        // none at all for a prompt that has nothing to list.
        let want = if listing { p.matches.len().clamp(1, POPUP_ROWS) } else { 0 };
        let mut b = bottom_popup(w, h, status_h, self.line_h, want);
        if !listing {
            // No candidate rule under the input line, so no room for one.
            b.h -= 2 * PADV + 1;
        }
        // The input wraps rather than running off the right edge, and the box
        // grows down by a line for each extra one — losing candidate rows first
        // when the window is short, never the text being typed.
        let cols = ((b.w - 2 * PAD).max(0) / self.cell_w) as usize;
        let reserve = format!("{}/{}", p.matches.len(), p.items.len()).chars().count() + 2;
        let avail = (h - status_h).max(self.line_h);
        let max_lines = ((avail / 2) / self.line_h).max(1) as usize;
        let (input, caret) = wrap_input(&p.label, &p.text, p.cursor(), cols.saturating_sub(reserve), max_lines);
        let extra = (input.len() - 1) as i32 * self.line_h;
        b.h += extra;
        while b.h > avail && b.rows > 1 {
            b.rows -= 1;
            b.h -= self.line_h;
        }
        b.y = (avail - b.h).max(0);

        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        let accent = accent(editor);
        let panel_c = rgb(popup_bg(editor, 0.0));
        let rule_c = rgb(mix(bg, fg, 0.20));
        let sel_bg = rgb(mix(bg, accent, 0.22));
        let row_c = rgb(mix(bg, fg, 0.78));
        let label_c = rgb(editor.theme.color(HlKind::Keyword, fg));
        let count_c = rgb(mix(bg, fg, 0.45));
        let none_c = rgb(editor.theme.color(HlKind::Comment, fg));
        // `match` is a *background*, which is what the face has always said it
        // was and what it has been waiting for something to draw. A band behind
        // the characters the query hit is the only way to show it that survives
        // a row already painted in syntax colours or in the selection's accent.
        let hit_c = rgb(editor.theme.color(HlKind::Match, mix(bg, fg, 0.30)));

        // Scrim over everything drawn so far, so the popup reads as floating.
        // Tinting *towards the theme background* rather than towards black is
        // what makes this work on a light theme too.
        self.fill(0, 0, w, h, rgba(bg, DIM_ALPHA));

        let x0 = b.x + PAD;
        let bottom = b.y + b.h;
        let count = format!("{}/{}", p.matches.len(), p.items.len());

        let mut y = b.y;
        self.fill(b.x, b.y, b.w, b.h, panel_c);
        self.fill(b.x, b.y, b.w, 1, rule_c); // top edge of the panel
        y += PADV;

        // The input: label and what was typed, wrapped, with the caret where
        // the prompt's cursor is. `reserve` keeps the text from running under
        // the count when there is no title row to put the count on.
        for (i, (label, text)) in input.iter().enumerate() {
            let ly = y + i as i32 * self.line_h;
            let end = self.draw_str(label, x0, ly, label_c);
            self.draw_str(text, end, ly, rgb(fg));
        }
        let cy = y + caret.0 as i32 * self.line_h;
        self.fill(x0 + caret.1 as i32 * self.cell_w, cy, 2, self.line_h, rgb(fg));
        self.draw_right(&count, b.x + b.w - PAD, y, count_c);
        y += self.line_h + extra;
        if !listing {
            return;
        }


        // Candidates. `visible` has already scrolled the window to hold the
        // selection, so row 0 here is whatever it decided row 0 is.
        let rows = p.visible(b.rows);
        if rows.is_empty() {
            if b.rows > 0 && y + self.line_h <= bottom {
                self.draw_str("  (no matches)", x0, y, none_c);
            }
            return;
        }
        let text_cols = cols.saturating_sub(2); // the "▸ " / "  " marker
        for (i, &(item, text, selected)) in rows.iter().enumerate() {
            let ry = y + i as i32 * self.line_h;
            if ry + self.line_h > bottom {
                break;
            }
            let c = if selected {
                self.fill(b.x, ry, b.w, self.line_h, sel_bg);
                self.draw_str("▸", x0, ry, rgb(accent));
                rgb(accent)
            } else {
                row_c
            };
            let shown = truncate(text, text_cols);
            let runs = candidate_runs(editor, p, item, &shown);
            let rx = x0 + 2 * self.cell_w;
            // Behind the glyphs, so a hit is legible without taking a colour
            // away from whatever the row was already saying. Cells rather than
            // measured advances: this is a monospace grid, and the one thing it
            // gets wrong is a double-width glyph before the hit.
            // ponytail: CJK in a candidate shifts the band by a cell per wide
            // glyph. Upgrade path: ask `draw_str` where it got to, once it can
            // answer that for a prefix.
            let visible = shown.chars().count();
            for (s, e) in p.match_spans(text) {
                let (s, e) = (s.min(visible), e.min(visible));
                if e > s {
                    let w = (e - s) as i32 * self.cell_w;
                    self.fill(rx + s as i32 * self.cell_w, ry, w, self.line_h, hit_c);
                }
            }
            match runs.is_empty() {
                true => {
                    self.draw_str(&shown, rx, ry, c);
                }
                false => self.draw_coloured(&shown, &runs, rx, ry, c, editor),
            }
        }
    }

    /// The `center` style, after telescope.nvim: a prompt panel with the title
    /// set into its border, the results under it, and — for a picker whose
    /// candidates are files, buffers or lines — the highlighted one previewed
    /// in a panel of its own to the right.
    ///
    /// The preview's text is read by the app into `Editor::preview`; this only
    /// lays it out. Without a preview (`M-x`, a `read-string`, a window too
    /// small to split) it is one column, sized as [`center_popup`] sizes it.
    fn draw_picker(
        &mut self,
        editor: &Editor,
        p: &zemacs_core::Prompt,
        w: i32,
        h: i32,
        status_h: i32,
        listing: bool,
    ) {
        let (lh, cw) = (self.line_h, self.cell_w.max(1));
        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        let accent = accent(editor);
        let panel_c = rgb(popup_bg(editor, 0.0));
        let border_c = rgb(popup_border(editor, 0.50));
        let pill_c = rgb(mix(bg, accent, 0.28));
        let sel_bg = rgb(mix(bg, accent, 0.16));
        let dim = rgb(mix(bg, fg, 0.45));
        let row_c = rgb(mix(bg, fg, 0.80));
        let avail = (h - status_h).max(lh);

        // Scrim over everything drawn so far, so the panels read as floating.
        self.fill(0, 0, w, h, rgba(bg, DIM_ALPHA));

        // The frame everything sits in, and how wide the left column is.
        let wide = (listing && p.has_preview_pane())
            .then(|| picker_box(w, avail, lh, cw))
            .flatten();
        let want = if listing { p.matches.len().clamp(1, POPUP_ROWS) } else { 0 };
        let small = center_popup(w, h, status_h, lh, cw, want);
        let (bx, bw, left_w) = match wide {
            Some(b) => (b.x, b.w, b.w * 2 / 5),
            None => (small.x, small.w, small.w),
        };

        // The input, wrapped to the prompt panel with room for the count.
        let count = format!("{}/{}", p.matches.len(), p.items.len());
        let reserve = if listing { count.chars().count() + 2 } else { 0 };
        let cols = ((left_w - 2 * PAD - 2) / cw).max(1) as usize;
        let (input, caret) = wrap_input(PICKER_GLYPH, &p.text, p.cursor(), cols.saturating_sub(reserve), 8);
        let prompt_h = 2 + 2 * PADV + input.len() as i32 * lh;

        // Results take what is left of the frame: all of it beside a preview,
        // and what the candidates need (as `center_popup` counted) otherwise.
        let top = |box_y: i32| box_y + lh / 2; // room for the title over the border
        let (by, results_h) = match wide {
            Some(b) => (b.y, b.h - lh / 2 - prompt_h - PADV),
            None => {
                let rows = small.rows.min(((avail - lh - prompt_h - 2 - 3 * PADV) / lh).max(0) as usize);
                let results_h = if listing { 2 + 2 * PADV + rows as i32 * lh } else { 0 };
                let total = lh / 2 + prompt_h + PADV + results_h;
                (((avail - total) / 3).max(0), results_h)
            }
        };

        // The prompt panel.
        let py = top(by);
        self.drop_shadow(bx, py, left_w, prompt_h);
        self.panel(bx, py, left_w, prompt_h, panel_c, border_c);
        self.border_title(title_of(&p.label), bx, py, left_w, pill_c, rgb(accent));
        let tx = bx + 1 + PAD;
        for (i, (glyph, text)) in input.iter().enumerate() {
            let ly = py + 1 + PADV + i as i32 * lh;
            let end = self.draw_weighted(glyph, tx, ly, rgb(accent), true);
            self.draw_str(text, end, ly, rgb(fg));
        }
        let cy = py + 1 + PADV + caret.0 as i32 * lh;
        self.fill(tx + caret.1 as i32 * cw, cy, 2, lh, rgb(accent));
        if listing {
            self.draw_right(&count, bx + left_w - 1 - PAD, py + 1 + PADV, dim);
        }

        if listing && results_h > 2 + 2 * PADV {
            let ry0 = py + prompt_h + PADV;
            self.drop_shadow(bx, ry0, left_w, results_h);
            self.panel(bx, ry0, left_w, results_h, panel_c, border_c);
            let rows = ((results_h - 2 - 2 * PADV) / lh).max(0) as usize;
            let shown = p.visible(rows);
            if shown.is_empty() {
                self.draw_str("no matches", tx + 2 * cw, ry0 + 1 + PADV, dim);
            }
            let text_cols = cols.saturating_sub(2);
            let skip = p.shared_dir();
            for (i, &(item, text, selected)) in shown.iter().enumerate() {
                let ry = ry0 + 1 + PADV + i as i32 * lh;
                let base = if selected { rgb(fg) } else { row_c };
                if selected {
                    self.fill_rounded(bx + 4, ry, left_w - 8, lh, 4, sel_bg);
                    self.fill_rounded(bx + 4, ry + 3, 3, lh - 6, 1, rgb(accent));
                }
                // The shared directory left off, and the hits shifted with it.
                let rest: String = text.chars().skip(skip).collect();
                let shown_text = truncate(&rest, text_cols);
                let runs = candidate_runs(editor, p, item, &shown_text);
                // With no colours of its own, a row's annotation — an `M-x`
                // docstring, a buffer's mode — is dimmed after its name.
                let name_n = match runs.is_empty() {
                    true => p.name_of(text).chars().count().saturating_sub(skip),
                    false => usize::MAX,
                };
                let hits: Vec<(usize, usize)> = p
                    .match_spans(text)
                    .into_iter()
                    .map(|(s, e)| (s.saturating_sub(skip), e.saturating_sub(skip)))
                    .collect();
                let style = |i: usize| {
                    if hits.iter().any(|&(s, e)| i >= s && i < e) {
                        return (rgb(accent), true);
                    }
                    let c = runs
                        .iter()
                        .rev()
                        .find(|&&(s, e, _)| i >= s && i < e)
                        .map(|&(_, _, k)| rgb(editor.theme.color(k, fg)));
                    (c.unwrap_or(if i >= name_n { dim } else { base }), false)
                };
                self.draw_styled(&shown_text, tx + 2 * cw, ry, style);
            }
        }

        // The preview panel, beside the other two.
        let Some(b) = wide else { return };
        let (vx, vw) = (bx + left_w + PAD, bw - left_w - PAD);
        let (vy, vh) = (top(by), b.h - lh / 2);
        self.drop_shadow(vx, vy, vw, vh);
        self.panel(vx, vy, vw, vh, panel_c, border_c);
        let Some(pv) = editor.preview.as_ref().filter(|pv| !pv.lines.is_empty()) else {
            self.draw_str("no preview", vx + 1 + PAD, vy + 1 + PADV, dim);
            return;
        };
        self.border_title(&pv.title, vx, vy, vw, pill_c, rgb(accent));
        let rows = ((vh - 2 - 2 * PADV) / lh).max(0) as usize;
        let start = pv.focus.map_or(pv.first, |f| f.saturating_sub(rows / 3)).max(pv.first);
        let digits = (pv.first + pv.lines.len()).to_string().len();
        let text_x = vx + 1 + PAD + (digits as i32 + 2) * cw;
        let text_cols = ((vx + vw - 1 - PAD - text_x) / cw).max(0) as usize;
        for r in 0..rows {
            let l = start + r;
            let Some(line) = pv.lines.get(l - pv.first) else { break };
            let ly = vy + 1 + PADV + r as i32 * lh;
            let focus = pv.focus == Some(l);
            if focus {
                self.fill(vx + 1, ly, vw - 2, lh, sel_bg);
            }
            let num_c = if focus { rgb(accent) } else { dim };
            self.draw_str(&format!("{:>digits$}", l + 1), vx + 1 + PAD, ly, num_c);
            let runs = pv.runs.get(l - pv.first).map(Vec::as_slice).unwrap_or(&[]);
            let style = |i: usize| {
                let c = runs.iter().rev().find(|&&(s, e, _)| i >= s && i < e);
                (c.map_or(rgb(fg), |&(_, _, k)| rgb(editor.theme.color(k, fg))), false)
            };
            self.draw_styled(&truncate(line, text_cols), text_x, ly, style);
        }
    }

    /// A panel's title, in a pill set into its top border.
    fn border_title(&mut self, title: &str, x: i32, y: i32, w: i32, pill: Color, color: Color) {
        let cols = ((w - 6 * PAD) / self.cell_w.max(1)).max(0) as usize;
        if title.is_empty() || cols == 0 {
            return;
        }
        let s = truncate(title, cols);
        let tw = str_cells(&s) as i32 * self.cell_w;
        let (px, py) = (x + 2 * PAD, y - self.line_h / 2);
        self.fill_rounded(px - PAD, py, tw + 2 * PAD, self.line_h, self.line_h / 2, pill);
        self.draw_weighted(&s, px, py, color, true);
    }

    /// `text` with each character's colour and weight from `style(index)`,
    /// drawn as runs of equal style so a row is a few blits, not one per glyph.
    fn draw_styled(&mut self, text: &str, x: i32, y: i32, style: impl Fn(usize) -> (Color, bool)) {
        let chars: Vec<char> = text.chars().collect();
        let (mut x, mut at) = (x, 0);
        while at < chars.len() {
            let s = style(at);
            let end = (at + 1..chars.len()).find(|&i| style(i) != s).unwrap_or(chars.len());
            let piece: String = chars[at..end].iter().collect();
            x = self.draw_weighted(&piece, x, y, s.0, s.1);
            at = end;
        }
    }

    /// One candidate row, painted in runs. Anything no run claims keeps `base`,
    /// so a partly-understood row degrades to the plain one rather than to a
    /// half-coloured mess.
    ///
    /// Segments rather than characters because a run is usually the whole of a
    /// token: `draw_str` already advances by cells and handles wide glyphs, and
    /// walking it per character would rasterise the same string a piece at a
    /// time for no gain.
    fn draw_coloured(
        &mut self,
        text: &str,
        runs: &[(usize, usize, HlKind)],
        x: i32,
        y: i32,
        base: Color,
        editor: &Editor,
    ) {
        let fg = editor.settings.foreground;
        let chars: Vec<char> = text.chars().collect();
        let mut x = x;
        let mut at = 0usize;
        let piece = |r: &mut Self, from: usize, to: usize, c: Color, x: &mut i32| {
            if to > from {
                let s: String = chars[from.min(chars.len())..to.min(chars.len())].iter().collect();
                *x = r.draw_str(&s, *x, y, c);
            }
        };
        for &(s, e, kind) in runs {
            let (s, e) = (s.max(at), e.min(chars.len()));
            if e <= s {
                continue;
            }
            piece(self, at, s, base, &mut x); // the gap before this run
            piece(self, s, e, rgb(editor.theme.color(kind, fg)), &mut x);
            at = e;
        }
        piece(self, at, chars.len(), base, &mut x);
    }

    // --- which-key ---------------------------------------------------------

    /// What continues the half-typed key sequence, in a grid above the status
    /// line.
    ///
    /// A sibling of [`Renderer::draw_completion`] and not a reuse of it: the two
    /// share a *shape* — full width, bottom edge on the status strip, one rule
    /// along the top — and nothing else. A completion box has an input line, a
    /// selection and a count; this has none of those, because it is not a
    /// question. It is a hint about a keystroke the keymap is still going to
    /// receive.
    ///
    /// Which is the whole reason it is drawn here rather than assembled in Lisp
    /// out of things Lisp can already draw with. `message` is one line, and a
    /// prompt — the only other multi-row surface — would *swallow* the next key.
    /// Overlays are the other tempting answer and are also wrong: an overlay is
    /// anchored to a range of buffer text and moves when you type in front of
    /// it, and none of this describes the document.
    ///
    /// Yields to an open prompt rather than stacking under it: `M-x` puts a box
    /// in the same place, and two panels arguing over the bottom of the window
    /// is worse than either.
    pub(crate) fn draw_which_key(&mut self, editor: &Editor, w: i32, h: i32, status_h: i32) {
        let items = &editor.which_key;
        if items.is_empty() || editor.prompt.is_some() {
            return;
        }
        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        let panel_c = rgb(popup_bg(editor, 0.0));
        let rule_c = rgb(mix(bg, fg, 0.20));
        let key_c = rgb(editor.theme.color(HlKind::Keyword, fg));
        let label_c = rgb(mix(bg, fg, 0.78));

        // One document line kept visible above the panel, as the completion box
        // does, so it can never eat the whole window.
        let avail = (h - status_h).max(self.line_h);
        let room = ((avail - self.line_h - 2 * PADV) / self.line_h).max(0) as usize;
        if room == 0 {
            return;
        }
        let widest = items.iter().map(|s| str_cells(s)).max().unwrap_or(0);
        let cols = ((w - 2 * PAD).max(0) / self.cell_w.max(1)) as usize;
        let rows = which_key_rows(widest, items.len(), cols, room);
        let col_w = (widest + WHICH_KEY_GUTTER) as i32 * self.cell_w;

        let box_h = 2 * PADV + rows as i32 * self.line_h;
        let (bx, by) = (0, avail - box_h);
        self.fill(bx, by, w, box_h, panel_c);
        self.fill(bx, by, w, 1, rule_c);

        for (i, item) in items.iter().enumerate() {
            // Column-major: reading a which-key is scanning a column for the key
            // you want, so the alphabet has to run *down* rather than across.
            let (col, row) = (i / rows, i % rows);
            let x = bx + PAD + col as i32 * col_w;
            // Once a column starts past the right edge every later one does too,
            // so this is a `break`. ponytail: the entries in it are simply not
            // drawn — Lisp has already capped the list at `*which-key-limit*`
            // and said in the status line how many it left out.
            if x + col_w > w - PAD && col > 0 {
                break;
            }
            let y = by + PADV + row as i32 * self.line_h;
            let (k, label) = item.split_once(' ').unwrap_or((item, ""));
            let end = self.draw_str(k, x, y, key_c);
            let left = ((w - PAD - end).max(0) / self.cell_w.max(1)) as usize;
            self.draw_str(&truncate(label, left), end + self.cell_w, y, label_c);
        }
    }

    // --- corfu: completion at point -----------------------------------------

    /// Candidates for the word being typed, in a box hanging off the caret.
    ///
    /// The third sibling of [`Renderer::draw_completion`] and [`Renderer::
    /// draw_which_key`], and a third body rather than a shared one — which is
    /// worth stating, because "the minibuffer already draws a candidate list"
    /// is the obvious objection and the shared part is six lines. What
    /// `draw_completion` has that this must not: an *input line*, because there
    /// the query is typed into the box and here it is typed into the document;
    /// a `matches/items` count, which answers a question ("how much did I
    /// narrow it") nobody asks mid-word; `candidate_runs`, which colours a row
    /// out of the prompt's own kind; and a full-window scrim, which is the one
    /// that decides it. Dimming the frame is right for a modal picker and wrong
    /// here — the code around point is what you are choosing *against*, and a
    /// popup that greys it out has hidden the reason you opened it.
    ///
    /// What is genuinely shared is [`Popup`], [`truncate`] and `draw_str`, and
    /// all three are shared.
    ///
    /// Yields to an open prompt for [`Renderer::draw_which_key`]'s reason, and
    /// draws nothing without a caret: no caret means no point on screen, and
    /// this box is only ever about where point is.
    pub(crate) fn draw_completion_at_point(&mut self, editor: &Editor, w: i32, h: i32, status_h: i32) {
        let (Some(c), Some(caret)) = (editor.completion(), self.caret) else {
            return;
        };
        if c.rows.is_empty() || editor.prompt.is_some() {
            return;
        }
        let parsed: Vec<Row<'_>> = c.rows.iter().map(|s| Row::parse(s)).collect();
        // Every column is sized against the *whole* list rather than against the
        // rows on screen, so scrolling with `C-n` does not shuffle the layout
        // under the selection.
        let name_w = parsed.iter().map(|r| str_cells(r.label)).max().unwrap_or(0);
        let detail_w = parsed.iter().map(|r| str_cells(r.detail)).max().unwrap_or(0);
        let widest = KIND_COLS + name_w + if detail_w > 0 { detail_w + 2 } else { 0 };
        let b = point_popup(caret, w, h, status_h, self.line_h, widest, c.rows.len());
        if b.rows == 0 {
            return;
        }

        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        let accent = accent(editor);
        // A shade lighter than the which-key panel: that one sits against the
        // status strip and this one floats over live code, so it has to be told
        // apart from the text under it rather than from the chrome beside it.
        // The border does the rest. An *elevation* off the shared `popup` face
        // rather than its own ratio, so a theme that recolours panels moves this
        // one with the others and keeps the gap between them.
        let panel_c = rgb(popup_bg(editor, 0.04));
        let border_c = rgb(popup_border(editor, 0.45));
        // Deeper than the old 0.22 and no longer the only mark of the selection:
        // the accent bar down the left edge is what your eye actually lands on,
        // and it survives a theme whose function colour is close to the panel.
        let sel_bg = rgb(mix(bg, accent, 0.30));
        let row_c = rgb(mix(bg, fg, 0.78));
        let dim_c = rgb(mix(bg, fg, 0.45));

        self.drop_shadow(b.x, b.y, b.w, b.h);
        self.panel(b.x, b.y, b.w, b.h, panel_c, border_c);

        let x0 = b.x + PAD;
        let cols = ((b.w - 2 * PAD).max(0) / self.cell_w.max(1)) as usize;
        let (first, rows) = c.visible(b.rows);
        for (i, row) in rows.iter().enumerate() {
            let ry = b.y + PADV + i as i32 * self.line_h;
            let row = Row::parse(row);
            let selected = first + i == c.selected;
            if selected {
                // Inset by the border rather than over it: the frame is what
                // separates the box from the code, and a selection that painted
                // across it would put a hole in that on one row.
                self.fill(b.x + 1, ry, b.w - 2, self.line_h, sel_bg);
                self.fill(b.x + 1, ry, SEL_BAR, self.line_h, rgb(accent));
            }
            // The kind badge: a tinted chip with a letter in it, which is the
            // one part of a candidate you read without reading. Colour comes
            // from the *theme's* face for that kind, so `function` in the list
            // is the same hue as a function call in the buffer behind it — and a
            // theme change recolours the popup for free.
            let kind_c = editor.theme.color(row.kind, fg);
            self.fill(
                x0,
                ry + 1,
                KIND_COLS as i32 * self.cell_w - self.cell_w / 2,
                self.line_h - 2,
                rgb(mix(bg, kind_c, 0.28)),
            );
            self.draw_str(row.badge(), x0 + self.cell_w / 4, ry, rgb(kind_c));

            // Name, then detail — and the detail is cut first when the box is
            // narrow, because a truncated identifier is not a candidate you can
            // recognise and a truncated type still is.
            let nx = x0 + KIND_COLS as i32 * self.cell_w;
            let room = cols.saturating_sub(KIND_COLS);
            let name = truncate(row.label, room);
            let end = self.draw_weighted(
                &name,
                nx,
                ry,
                if selected { rgb(fg) } else { row_c },
                selected,
            );
            let left = room.saturating_sub(str_cells(&name) + 2);
            if left > 0 && !row.detail.is_empty() {
                self.draw_str(&truncate(row.detail, left), end + 2 * self.cell_w, ry, dim_c);
            }
        }
        // A thumb, only when the list is longer than the box — otherwise the
        // popup would grow a permanent stripe that means nothing.
        self.scrollbar(&b, first, rows.len(), c.rows.len(), rgb(mix(bg, fg, 0.35)));
        self.draw_completion_doc(editor, c, &b, w, h, status_h);
    }

    /// The documentation for the highlighted candidate, in a second box beside
    /// the first — vscode's shape, and the only surface in this editor that
    /// answers "what *is* this thing" without leaving the word you are typing.
    ///
    /// To the right of the list when there is room and to its left otherwise,
    /// which is the same rule [`point_popup`] uses vertically and for the same
    /// reason: near the end of a long line the right side is where there is no
    /// room at all. Never above or below — the two boxes have to read as one
    /// object, and a stack of three would be taller than the pane.
    ///
    /// Its own height, and *not* the list's: two candidates with a paragraph of
    /// documentation between them is the ordinary case, and clipping the
    /// paragraph to two lines to keep the boxes level would throw away the
    /// thing this panel exists to show. It shares the list's top edge and grows
    /// down from there until it runs out of window.
    ///
    /// Syntax-highlighted through `doc_spans`, which the *app* fills in: see
    /// [`Completion::doc_spans`]. No spans yet draws as plain text, which is
    /// what the first frame after a selection move gets.
    fn draw_completion_doc(
        &mut self,
        editor: &Editor,
        c: &Completion,
        list: &Popup,
        w: i32,
        h: i32,
        status_h: i32,
    ) {
        if c.doc.is_empty() {
            return;
        }
        let fg = editor.settings.foreground;
        let widest = c.doc.iter().map(|s| str_cells(s)).max().unwrap_or(0);
        let cols = widest.clamp(1, DOC_POPUP_COLS);
        let box_w = cols as i32 * self.cell_w + 2 * PAD;
        let right = list.x + list.w + DOC_GAP;
        let x = if right + box_w <= w {
            right
        } else {
            (list.x - DOC_GAP - box_w).max(0)
        };
        // Down to the status strip and no further, so the box never covers the
        // modeline or the minibuffer — `POPUP_ROWS` is the taste and this is
        // the hard limit.
        let room = (((h - status_h) - list.y - 2 * PADV) / self.line_h.max(1)).max(0) as usize;
        let rows = c.doc.len().min(POPUP_ROWS).min(room);
        if rows == 0 {
            return;
        }
        let box_h = 2 * PADV + rows as i32 * self.line_h;

        self.drop_shadow(x, list.y, box_w, box_h);
        // Sunk a touch below the list it hangs off, which is what says "this is
        // about that" rather than "this is a second menu".
        self.panel(
            x,
            list.y,
            box_w,
            box_h,
            rgb(popup_bg(editor, 0.02)),
            rgb(popup_border(editor, 0.30)),
        );

        // `doc_spans` are offsets into the doc joined by newlines, which is the
        // form the parser was handed — so the running total is what turns a
        // span back into a column on a row.
        let mut at = 0usize;
        let mut si = 0usize;
        let spans = c.doc_spans.as_deref().unwrap_or(&[]);
        for (i, line) in c.doc.iter().take(rows).enumerate() {
            let ry = list.y + PADV + i as i32 * self.line_h;
            let n = line.chars().count();
            let (next, runs) = spans_for_line(spans, si, at, at + n);
            si = next;
            let lx = x + PAD;
            for (col, ch) in truncate(line, cols).chars().enumerate() {
                let kind = runs
                    .iter()
                    .find(|&&(s, e, _)| (s..e).contains(&col))
                    .map_or(HlKind::Comment, |&(_, _, k)| k);
                self.draw_char(
                    ch,
                    lx + col as i32 * self.cell_w,
                    ry,
                    rgb(editor.theme.color(kind, fg)),
                );
            }
            at += n + 1; // the newline the parser saw
        }
    }

    // --- the right-click menu -----------------------------------------------

    /// The menu under the pointer, and the box [`Renderer::context_menu_row`]
    /// hit-tests against.
    ///
    /// The two share [`Renderer::context_menu_box`] rather than each doing the
    /// arithmetic, which is the whole reason the hit test lives on the renderer
    /// at all: a menu you can see one row of and click a different one is the
    /// bug this design rules out rather than tests for.
    pub(crate) fn draw_context_menu(&mut self, editor: &Editor, w: i32, h: i32) {
        let Some(menu) = &editor.context_menu else {
            return;
        };
        let b = context_menu_box(menu, w, h, self.cell_w, self.line_h);
        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        let accent = accent(editor);

        self.drop_shadow(b.x, b.y, b.w, b.h);
        self.panel(
            b.x,
            b.y,
            b.w,
            b.h,
            rgb(popup_bg(editor, 0.06)),
            rgb(popup_border(editor, 0.45)),
        );

        for (i, (label, _)) in menu.items.iter().enumerate() {
            let ry = b.y + PADV + i as i32 * self.line_h;
            let hot = menu.hover == Some(i);
            if hot {
                self.fill(b.x + 1, ry, b.w - 2, self.line_h, rgb(mix(bg, accent, 0.30)));
                self.fill(b.x + 1, ry, SEL_BAR, self.line_h, rgb(accent));
            }
            let colour = if hot { rgb(fg) } else { rgb(mix(bg, fg, 0.78)) };
            self.draw_str(label, b.x + PAD, ry, colour);
        }
    }

    // --- the hover box --------------------------------------------------------

    /// What the pointer is resting on, in a box beside it — a diagnostic's
    /// message when you hover the mark in the gutter.
    ///
    /// The fourth body of this shape, after [`Renderer::draw_completion`],
    /// [`Renderer::draw_which_key`] and [`Renderer::draw_completion_at_point`],
    /// and by far the smallest, because it is the only one with **nothing to
    /// select**: no rows, no highlight, no scrollbar, no input line. That is not
    /// a coincidence — a hover box you can navigate is a box that has taken the
    /// keyboard, and the keyboard already has [`Renderer::draw_completion`] for
    /// that. What it shares is [`Popup`], [`wrap_text`] and `draw_str`.
    ///
    /// No border accent and a flatter panel than the completion popup: this
    /// appears without being asked for, and a box that arrives under your hand
    /// uninvited should read as an annotation rather than as a dialog.
    pub(crate) fn draw_tooltip(&mut self, editor: &Editor, frame_index: usize, w: i32, h: i32) {
        let Some(tip) = editor.tooltip.as_ref().filter(|t| t.frame == frame_index) else {
            return;
        };
        let cols = (((w - 2 * PAD) / self.cell_w.max(1)).max(1) as usize).min(TOOLTIP_COLS);
        let rows = wrap_text(tip.text.trim(), cols);
        if rows.is_empty() {
            return;
        }
        let b = tooltip_box(&rows, (tip.x, tip.y), w, h, self.cell_w, self.line_h);
        if b.rows == 0 {
            return;
        }

        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        self.drop_shadow(b.x, b.y, b.w, b.h);
        // No accent in this border, unlike every other panel — see above. Not
        // `popup-border`, either, for the same reason: the face is the colour a
        // theme picked to say "this box is the thing you are looking at", and
        // this box is not.
        self.panel(
            b.x,
            b.y,
            b.w,
            b.h,
            rgb(popup_bg(editor, 0.06)),
            rgb(mix(bg, fg, 0.30)),
        );
        for (i, row) in rows.iter().take(b.rows).enumerate() {
            let ry = b.y + PADV + i as i32 * self.line_h;
            self.draw_str(row, b.x + PAD, ry, rgb(mix(bg, fg, 0.88)));
        }
    }

    // --- the image's notice ---------------------------------------------------

    /// The [`Notice`](zemacs_core::Notice): prose from the image in a box at the
    /// bottom-right of the frame, above the modeline.
    ///
    /// The tooltip's body with two differences. It shows the **tail** when the
    /// text is taller than the box, because the caller is a stream and the
    /// newest words are the ones being waited for — a thumb says there is more
    /// above. And it has the completion popup's border rather than the tooltip's
    /// plain one, because this box was put up on purpose to be read.
    ///
    /// Re-wrapped every frame rather than cached: a reply is a few kilobytes and
    /// a frame is drawn only when something changed, so a cache would be a
    /// second copy of the text to keep in step for no measurable saving.
    ///
    /// ponytail: [`wrap_text`] keeps a line's indentation and collapses the
    /// runs of spaces after it, so aligned columns in a code block close up.
    /// Upgrade path: wrap a line that starts with whitespace by cutting at
    /// `cols` instead of at words.
    pub(crate) fn draw_notice(&mut self, editor: &Editor, w: i32, h: i32, status_h: i32) {
        let Some(n) = editor.notice.as_ref() else {
            return;
        };
        let cols = (((w - 2 * NOTICE_MARGIN - 2 * PAD) / self.cell_w.max(1)).max(1) as usize)
            .min(NOTICE_COLS);
        let rows = wrap_text(n.text.trim_end(), cols);
        let title = truncate(n.title.trim(), cols);
        let head = usize::from(!title.is_empty());
        let widest = rows.iter().map(|r| str_cells(r)).chain([str_cells(&title)]).max();
        let want = head + rows.len();
        let (cw, lh) = (self.cell_w, self.line_h);
        let b = notice_box(widest.unwrap_or(0), want, w, h, status_h, cw, lh);
        if b.rows <= head {
            return;
        }

        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        self.drop_shadow(b.x, b.y, b.w, b.h);
        let (fill, border) = (popup_bg(editor, 0.04), popup_border(editor, 0.45));
        self.panel(b.x, b.y, b.w, b.h, rgb(fill), rgb(border));
        let x = b.x + PAD;
        if head == 1 {
            self.draw_weighted(&title, x, b.y + PADV, rgb(accent(editor)), true);
        }
        let shown = b.rows - head;
        let first = rows.len() - shown;
        for (i, row) in rows[first..].iter().enumerate() {
            let ry = b.y + PADV + (head + i) as i32 * self.line_h;
            self.draw_str(row, x, ry, rgb(mix(bg, fg, 0.88)));
        }
        self.scrollbar(&b, first, shown, rows.len(), rgb(mix(bg, fg, 0.35)));
    }

    /// A translucent smear under a floating box, so it reads as being *over* the
    /// code rather than cut into it.
    ///
    /// Three rings rather than a blur: the canvas is in [`BlendMode::Blend`], so
    /// stacking three cheap rectangles at a low alpha gives a falloff for the
    /// price of three fills, and a real blur would mean a texture.
    ///
    /// Rounded to the same radius as the panel that will land on top. Square
    /// ones were fine when the panels were square; under a rounded panel the
    /// four corners of the shadow stick out past the curve as three little
    /// grey steps, which is more visible than the shadow itself.
    pub(crate) fn drop_shadow(&mut self, x: i32, y: i32, w: i32, h: i32) {
        for (i, a) in [(1, 40u8), (2, 26), (3, 14)] {
            self.fill_rounded(x + i, y + i, w, h, PANEL_RADIUS, Color::RGBA(0, 0, 0, a));
        }
    }

    /// The thumb down the inside of a popup's right edge. Nothing at all when
    /// every row is on screen.
    fn scrollbar(&mut self, b: &Popup, first: usize, shown: usize, total: usize, color: Color) {
        if shown == 0 || total <= shown {
            return;
        }
        let track = b.h - 2 * PADV;
        let thumb = (track * shown as i32 / total as i32).max(self.line_h / 2);
        let top = b.y + PADV + (track - thumb) * first as i32 / (total - shown) as i32;
        self.fill(b.x + b.w - 1 - SCROLLBAR_W, top, SCROLLBAR_W, thumb, color);
    }
}

/// Colour runs for one candidate row, as `(start, end, kind)` in **char**
/// offsets into the row as drawn. Empty means "nothing to say about this one",
/// and the row is drawn flat.
///
/// The interesting case is `consult-line`, and it is interesting because it
/// costs nothing: those candidates are lines of a buffer that is *already*
/// highlighted, so a row is one of that buffer's lines shifted right by the
/// width of the number in front of it. No parser runs, no grammar is loaded,
/// and the colours in the popup are by construction the same ones the text has
/// behind it — which is the point. Re-highlighting each visible row per
/// keystroke would have been a tree-sitter parse per row per frame, and it
/// would have got single lines torn out of context wrong besides.
///
/// A grep hit comes from a file nobody has opened, so there are no spans to
/// borrow and this colours the structure instead — path, line number, text —
/// which is what `consult-ripgrep` itself shows and most of what the eye is
/// using to scan the list anyway.
///
/// ponytail: a grep hit's *code* stays the row colour. Highlighting it would
/// mean this crate depending on tree-sitter, which the layering deliberately
/// avoids (see the note on [`Span`] in core). The upgrade path, if it ever
/// matters, is for the app — which already links the highlighter — to attach
/// spans to the candidates it pushes.
pub(crate) fn candidate_runs(
    editor: &Editor,
    p: &zemacs_core::Prompt,
    item: usize,
    shown: &str,
) -> Vec<(usize, usize, HlKind)> {
    match p.kind {
        zemacs_core::PromptKind::Line => {
            let buf = &editor.buffer;
            if item >= buf.len_lines() {
                return Vec::new();
            }
            let (start, end) = (buf.line_start(item), buf.line_end(item));
            // The number in front is chrome, not content — dimmed, the same
            // way the document's own gutter is.
            let mut runs = vec![(0, p.prefix, HlKind::Comment)];
            runs.extend(
                buf.highlights
                    .iter()
                    .filter(|s| s.end > start && s.start < end)
                    .map(|s| {
                        (
                            s.start.max(start) - start + p.prefix,
                            s.end.min(end) - start + p.prefix,
                            s.kind,
                        )
                    }),
            );
            runs
        }
        // `path:line:text`, split from the left twice — the same two colons
        // the app splits on to open the hit, so what reads as a path is what
        // will be opened as one.
        zemacs_core::PromptKind::Grep => {
            let mut colons = shown
                .chars()
                .enumerate()
                .filter(|&(_, c)| c == ':')
                .map(|(i, _)| i);
            match (colons.next(), colons.next()) {
                (Some(a), Some(b)) => vec![
                    (0, a, HlKind::Function),
                    (a, a + 1, HlKind::Punctuation),
                    (a + 1, b, HlKind::Number),
                    (b, b + 1, HlKind::Punctuation),
                ],
                _ => Vec::new(),
            }
        }
        // The mode after the name is chrome, the same way the `Line` prompt's
        // numbers are — dimmed, so the eye reads a column of buffer names and
        // only glances right. The gap is the last run of spaces, which is where
        // the padding core added ends; a truncated row simply loses the tail and
        // falls back to one colour.
        zemacs_core::PromptKind::Buffer => match shown.rfind("  ") {
            Some(i) => vec![(
                shown[..i].chars().count(),
                shown.chars().count(),
                HlKind::Comment,
            )],
            None => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// Everything in a bottom panel that is not a candidate row: padding above and
/// below, and the input line.
pub(crate) fn bottom_chrome_h(line_h: i32) -> i32 {
    2 * PADV + line_h
}

/// Everything in a centered box that is not a candidate row: the title line,
/// the input line, two 1px rules and the padding around all of it.
pub(crate) fn center_chrome_h(line_h: i32) -> i32 {
    6 * PADV + 2 * line_h + 2
}

/// A full-width panel whose bottom edge is the top of the status strip and
/// which grows upward — `consult`/`vertico`.
///
/// One document line is deliberately kept visible above it, so the panel never
/// eats the whole window; when even that does not fit, `rows` clamps to 0 and
/// the panel degenerates to its input line rather than producing a negative
/// height.
pub(crate) fn bottom_popup(w: i32, h: i32, status_h: i32, line_h: i32, want: usize) -> Popup {
    let avail = (h - status_h).max(line_h);
    let chrome = bottom_chrome_h(line_h);
    let room = ((avail - line_h - chrome) / line_h).max(0) as usize;
    let rows = want.min(room);
    let box_h = (chrome + rows as i32 * line_h).min(avail);
    Popup {
        x: 0,
        y: avail - box_h,
        w,
        h: box_h,
        rows,
    }
}

/// The prompt's input wrapped at `cols` columns, at spaces where it can be, as
/// the document wraps: per line, the part of the label and the part of the
/// typed text on it, and the caret as (line, column). At most `max_lines`
/// lines, the ones up to the caret's, so a pasted page cannot push the box off
/// the window.
///
/// ponytail: one column per character, so a line of CJK text wraps late by its
/// wide characters. Upgrade path: cells from `line_cells`, as the document has.
pub(crate) fn wrap_input(
    label: &str,
    text: &str,
    cursor: usize,
    cols: usize,
    max_lines: usize,
) -> (Vec<(String, String)>, (usize, usize)) {
    let w = cols.max(1);
    let label_n = label.chars().count();
    let cells: Vec<(char, usize)> = label.chars().chain(text.chars()).zip(0..).collect();
    let caret = label_n + cursor.min(cells.len() - label_n);
    let mut breaks = wrap_breaks(&cells, w);
    let mut row = wrap_row_of(&breaks, caret);
    // A caret just past a full last line has no cell there: it starts a line.
    if caret - breaks[row] >= w {
        breaks.push(caret);
        row += 1;
    }
    let first = (row + 1).saturating_sub(max_lines.max(1));
    let shown = (first..breaks.len().min(first + max_lines.max(1)))
        .map(|r| {
            let (a, b) = wrap_row_range(&breaks, r, cells.len());
            let split = label_n.clamp(a, b);
            let chars = |x: usize, y: usize| cells[x..y].iter().map(|c| c.0).collect::<String>();
            (chars(a, split), chars(split, b))
        })
        .collect();
    (shown, (row - first, caret - breaks[row]))
}

/// A floating box, horizontally centered and sitting a third of the free space
/// down rather than half — `telescope.nvim`. Same clamping story as
/// [`bottom_popup`], with two document lines kept visible instead of one
/// because a box that touches both edges is not floating.
pub(crate) fn center_popup(w: i32, h: i32, status_h: i32, line_h: i32, cell_w: i32, want: usize) -> Popup {
    let box_w = (w * CENTER_PCT / 100)
        .clamp(CENTER_MIN_COLS * cell_w, CENTER_MAX_COLS * cell_w)
        .min(w - 2 * PAD)
        .max(cell_w);
    let avail = (h - status_h).max(line_h);
    let chrome = center_chrome_h(line_h);
    let room = ((avail - 2 * line_h - chrome) / line_h).max(0) as usize;
    let rows = want.min(room);
    let box_h = (chrome + rows as i32 * line_h).min(avail);
    Popup {
        x: ((w - box_w) / 2).max(0),
        y: (avail - box_h) / 3,
        w: box_w,
        h: box_h,
        rows,
    }
}

/// A box hanging off the caret, for the in-buffer completion popup.
///
/// Below the caret when the rows fit there and above it otherwise, which is the
/// only placement rule that survives a cursor on the last line of the pane —
/// the case a popup is most wanted in, since that is where you cannot see what
/// comes next. Never off the right edge, and never off the left: `x` is clamped
/// rather than the box narrowed, because a popup that changes width as you move
/// across a line reads as broken.
///
/// `rows` may come back smaller than `want` and may come back `0`, which the
/// caller draws as nothing at all. A one-row box shoved into a pane with no room
/// would cover the line being typed on.
pub(crate) fn point_popup(
    caret: Caret,
    w: i32,
    h: i32,
    status_h: i32,
    line_h: i32,
    widest: usize,
    want: usize,
) -> Popup {
    let cols = widest.clamp(1, POINT_POPUP_COLS);
    let box_w = (cols as i32 * caret.cw + 2 * PAD).min(w.max(1));
    let x = caret.x.min(w - box_w).max(0);

    let chrome = 2 * PADV;
    let bottom = (h - status_h).max(0);
    // Below: from the row after the caret's down to the status strip.
    let below_y = caret.y + caret.row_h;
    let below = ((bottom - below_y - chrome) / line_h).max(0) as usize;
    // Above: from the top of the pane's area up to the caret's own row, which
    // the box must not cover — you are reading the line you are typing on.
    let above = ((caret.y - chrome) / line_h).max(0) as usize;

    let rows = want.min(POPUP_ROWS).min(below.max(above));
    let box_h = chrome + rows as i32 * line_h;
    let y = if rows <= below {
        below_y
    } else {
        (caret.y - box_h).max(0)
    };
    Popup { x, y, w: box_w, h: box_h, rows }
}

/// Where a box hung off the pointer sits, clamped into the window.
///
/// Flipped rather than shoved when it would run off the bottom or the right: a
/// box whose top-left corner is the pointer is the convention, and near an edge
/// every platform hangs it the other way rather than sliding it out from under
/// your hand.
///
/// Shared by the two surfaces anchored to the pointer instead of to the
/// document — the right-click menu and the hover box — so the two cannot come to
/// disagree about what an edge does. A free function, like [`point_popup`], so
/// the geometry can be tested with no window open.
fn pointer_origin(at: (i32, i32), box_w: i32, box_h: i32, w: i32, h: i32) -> (i32, i32) {
    let (px, py) = at;
    (
        if px + box_w <= w { px } else { (px - box_w).max(0) },
        if py + box_h <= h { py } else { (py - box_h).max(0) },
    )
}

/// Where the right-click menu sits.
///
/// Shared by the drawing and the hit test rather than each doing the
/// arithmetic, which is the bug ("I clicked New Window and got a split") worth
/// designing out.
pub(crate) fn context_menu_box(menu: &ContextMenu, w: i32, h: i32, cell_w: i32, line_h: i32) -> Popup {
    let cols = menu.items.iter().map(|(l, _)| str_cells(l)).max().unwrap_or(0);
    let box_w = cols as i32 * cell_w + 2 * PAD;
    let box_h = 2 * PADV + menu.items.len() as i32 * line_h;
    let (x, y) = pointer_origin((menu.x, menu.y), box_w, box_h, w, h);
    Popup { x, y, w: box_w, h: box_h, rows: menu.items.len() }
}

/// Where the hover box sits, and how many of `rows` it was sized for.
///
/// Offset from the pointer by [`TOOLTIP_GAP`] rather than hung off it exactly,
/// which is the one place this differs from [`context_menu_box`] and is the
/// difference between the two gestures: you *aimed* at a menu, so its first row
/// belongs under your hand, and you did not aim at this — so it must not appear
/// beneath the cursor arrow that summoned it, where the arrow would sit on the
/// first word.
///
/// `rows` can come back short, and can come back `0`, which the caller draws as
/// nothing at all — a message longer than the window is clipped rather than
/// allowed to grow a box taller than what it is annotating.
fn tooltip_box(
    rows: &[String],
    at: (i32, i32),
    w: i32,
    h: i32,
    cell_w: i32,
    line_h: i32,
) -> Popup {
    let cols = rows.iter().map(|r| str_cells(r)).max().unwrap_or(0).max(1);
    let box_w = (cols as i32 * cell_w + 2 * PAD).min(w.max(1));
    let fits = ((h - 2 * PADV) / line_h.max(1)).max(0) as usize;
    let rows = rows.len().min(POPUP_ROWS).min(fits);
    let box_h = 2 * PADV + rows as i32 * line_h;
    let (x, y) = pointer_origin(
        (at.0 + TOOLTIP_GAP, at.1 + TOOLTIP_GAP),
        box_w,
        box_h,
        w,
        h,
    );
    Popup { x, y, w: box_w, h: box_h, rows }
}

/// Where the notice sits: its bottom-right corner [`NOTICE_MARGIN`] in from the
/// window's right edge and from the top of the bottom modeline, which it never
/// covers. `want` rows are asked for and at most [`NOTICE_ROWS`] are given —
/// fewer when the window is short, `0` when not even padding fits.
pub(crate) fn notice_box(
    widest: usize,
    want: usize,
    w: i32,
    h: i32,
    status_h: i32,
    cell_w: i32,
    line_h: i32,
) -> Popup {
    let box_w = (widest.clamp(1, NOTICE_COLS) as i32 * cell_w + 2 * PAD)
        .min((w - 2 * NOTICE_MARGIN).max(1));
    let bottom = h - status_h - NOTICE_MARGIN;
    let fits = ((bottom - NOTICE_MARGIN - 2 * PADV) / line_h.max(1)).max(0) as usize;
    let rows = want.min(NOTICE_ROWS).min(fits);
    let box_h = 2 * PADV + rows as i32 * line_h;
    Popup { x: (w - NOTICE_MARGIN - box_w).max(0), y: bottom - box_h, w: box_w, h: box_h, rows }
}

/// Widest the notice gets, in cells — [`TOOLTIP_COLS`]' argument about prose,
/// a little wider because an answer is paragraphs rather than a sentence.
pub(crate) const NOTICE_COLS: usize = 64;

/// Tallest it gets. A third of a laptop screen at the default size: enough to
/// read an answer in, short enough that the code you asked about stays visible.
pub(crate) const NOTICE_ROWS: usize = 14;

/// Gap between the notice and the window edge and modeline it sits against.
const NOTICE_MARGIN: i32 = 10;

/// `text` broken into rows of at most `cols` cells: on its own newlines first —
/// a server that sent two paragraphs meant two — and then on spaces.
///
/// A word longer than the box is **cut**, not allowed to widen it. That is most
/// of what a compiler puts in a diagnostic (a path, a mangled type), and a box
/// wider than the window has stopped floating over the code and started
/// replacing it — [`POINT_POPUP_COLS`]' argument, one surface along.
///
/// A line's own indentation is kept, on every row it wraps to: the notice shows
/// code as well as prose, and code with its left edge flattened is a different
/// shape. Up to half the box, past which there is nowhere to put the words.
pub(crate) fn wrap_text(text: &str, cols: usize) -> Vec<String> {
    let full = cols.max(1);
    let mut out = Vec::new();
    for para in text.split('\n') {
        let indent: usize = para
            .chars()
            .take_while(|c| c.is_whitespace())
            .map(|c| if c == '\t' { 4 } else { 1 })
            .sum();
        let indent = if para.trim().is_empty() { 0 } else { indent.min(full / 2) };
        let (cols, first) = (full - indent, out.len());
        let mut row = String::new();
        for word in para.split_whitespace() {
            let word = truncate(word, cols);
            if !row.is_empty() && str_cells(&row) + 1 + str_cells(&word) > cols {
                out.push(std::mem::take(&mut row));
            }
            if !row.is_empty() {
                row.push(' ');
            }
            row.push_str(&word);
        }
        // Pushed even when empty, so a blank line between paragraphs survives as
        // one — the only vertical punctuation a box with no headings has.
        out.push(row);
        out[first..].iter_mut().for_each(|row| row.insert_str(0, &" ".repeat(indent)));
    }
    out
}

/// Widest a completion popup gets, in cells. A candidate is an identifier;
/// past this it is a signature, and a box wider than the code behind it has
/// stopped floating over the buffer and started replacing it.
pub(crate) const POINT_POPUP_COLS: usize = 48;

/// Cells the kind badge claims at the front of a candidate row: a letter and
/// the gap after it.
const KIND_COLS: usize = 3;

/// Width of the accent bar down the left of the selected row.
const SEL_BAR: i32 = 2;

/// Width of a popup's scroll thumb.
const SCROLLBAR_W: i32 = 2;

/// Widest the documentation box gets, in cells, and the gap between it and the
/// candidate list. Wider than the list on purpose — a docstring is prose and a
/// candidate is a word.
const DOC_POPUP_COLS: usize = 56;

const DOC_GAP: i32 = 6;

/// Widest the hover box gets, in cells. Wider than a candidate and narrower than
/// a docstring: a diagnostic is one sentence of prose, and a line of prose past
/// about this is measurably harder to read than the same words wrapped.
const TOOLTIP_COLS: usize = 60;

/// How far down and right of the pointer the hover box starts — clear of the
/// cursor arrow, which is roughly this tall and would otherwise sit on the first
/// word of the message it just asked for.
const TOOLTIP_GAP: i32 = 14;

impl<'a> Row<'a> {
    pub(crate) fn parse(s: &'a str) -> Row<'a> {
        let mut f = s.split('\t');
        let (a, b, c) = (f.next().unwrap_or(""), f.next(), f.next());
        match b {
            // Three fields: the first is the kind, a face, and after a slash what
            // to write in the badge when the kind's own letter is not it.
            Some(label) => {
                let (face, mark) = a.split_once('/').map_or((a, None), |(f, m)| (f, Some(m)));
                let kind = HlKind::from_name(face).unwrap_or(HlKind::Default);
                Row { kind, mark, label, detail: c.unwrap_or("") }
            }
            // One field: all label, no claim about what it is.
            None => Row { kind: HlKind::Default, mark: None, label: a, detail: "" },
        }
    }

    /// The letter in the badge. Deliberately a letter and not an icon glyph: an
    /// icon font is not something this editor ships or can assume, and a
    /// missing glyph draws as a box, which is worse than dull.
    pub(crate) fn badge(&self) -> &'a str {
        match self.kind {
            _ if self.mark.is_some() => self.mark.unwrap_or_default(),
            HlKind::Function => "ƒ",
            HlKind::Type => "T",
            HlKind::Keyword => "k",
            HlKind::Constant => "c",
            HlKind::Variable => "v",
            HlKind::String => "\"",
            HlKind::Number => "#",
            HlKind::Comment => "-",
            _ => "·",
        }
    }
}

/// Cells between one which-key column and the next.
const WHICH_KEY_GUTTER: usize = 2;

/// Rows a which-key panel wants for `n` entries of at most `widest` cells, in a
/// panel `cols` cells across and with room for `max_rows`.
///
/// As *few* rows as the width allows, filled column-major when drawn. Entries
/// are short — `f +file` — so a which-key that is taller than it is wide has
/// stopped being a hint and become a menu, which is the thing the status line
/// was already failing to be.
pub(crate) fn which_key_rows(widest: usize, n: usize, cols: usize, max_rows: usize) -> usize {
    let columns = (cols / (widest + WHICH_KEY_GUTTER).max(1)).max(1);
    n.div_ceil(columns).clamp(1, max_rows.max(1))
}

/// `s` cut to `cols` characters, ellipsised when anything was lost.
///
/// Counts *characters*: candidates are file paths and Lisp symbol names, so a
/// byte-wise cut would both mis-measure a non-ASCII row and panic on a split
/// codepoint.
pub(crate) fn truncate(s: &str, cols: usize) -> String {
    if str_cells(s) <= cols {
        return s.to_string();
    }
    match cols {
        0 => String::new(),
        1 => "…".to_string(),
        // ponytail: truncates the tail, so two long paths sharing a prefix look
        // identical. Ceiling: deep directory trees. Upgrade path: elide the
        // middle, keeping the basename.
        //
        // Cells, not characters: a wide character that would only half fit is
        // dropped rather than cut, since half a glyph is what pushes everything
        // after it one column right.
        n => {
            let mut out = String::new();
            let mut used = 0;
            for c in s.chars() {
                let w = char_cells(c);
                if used + w > n - 1 {
                    break;
                }
                used += w;
                out.push(c);
            }
            out.push('…');
            out
        }
    }
}

/// A prompt label as a box title: `"Find file: "` -> `"Find file"`.
pub(crate) fn title_of(label: &str) -> &str {
    label.trim().trim_end_matches(':').trim_end()
}

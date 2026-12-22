//! The dashboard: banner, menu and footer, and what is dropped first when the
//! window is too short for all of it.

use super::*;
use zemacs_core::dashboard::{Art, ART_SIZE};

impl Renderer {
    // --- dashboard --------------------------------------------------------

    /// The startup screen, centred in whichever pane holds the dashboard
    /// buffer — `doc` is that pane's text rectangle, not the window's.
    pub(crate) fn draw_dashboard(&mut self, editor: &Editor, doc: Area) {
        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        let accent = accent(editor);
        let banner_c = rgb(mix(bg, fg, 0.72));
        let head_c = rgb(editor.theme.color(HlKind::Keyword, fg));
        // Full foreground for a label, not a shade of it. The rows *are* the
        // interface, and a dimmed menu reads as a disabled one. Everything that
        // is dimmed here is dimmed because it is genuinely secondary: the key
        // hint you do not need yet, the footer you read once.
        let row_c = rgb(fg);
        let hint_c = rgb(mix(bg, fg, 0.40));
        let foot_c = rgb(mix(bg, fg, 0.45));
        let sel_bg = rgb(mix(bg, accent, 0.18));

        // The theme's own picture stands where the logo would, or behind the
        // whole screen.
        let cols = visible_cols(doc.w, self.cell_w);
        let fit = (doc.h / self.line_h.max(1)).max(0) as usize;
        let art = editor.dashboard.art.as_ref().filter(|_| editor.settings.theme_animation);
        let mark = editor.dashboard.logo.and_then(|id| Some((id, editor.image(id)?)));
        let logo = mark.filter(|_| art.is_none());
        let mark = mark.filter(|_| art.is_some());
        let logo_rows = logo.map_or(0, |(_, im)| {
            (im.height as usize).div_ceil(self.line_h.max(1) as usize)
        });
        let rows = editor.dashboard.rows();
        let stage = art.filter(|a| a.full).and_then(|_| Stage::new(&rows, cols, fit));
        let (rows, logo_rows) = match (art, &stage) {
            (_, Some((rows, _, _))) => (rows.clone(), 0),
            // A pane too small to be a stage has the menu and no scene.
            (Some(art), None) if art.full => dashboard_fit(rows, 0, fit),
            (Some(_), None) => dashboard_fit_art(rows, ART_SIZE.1, fit),
            (None, None) => dashboard_fit(rows, logo_rows, fit),
        };
        self.stage = stage.as_ref().map(|&(_, stage, _)| stage);
        if let (Some(art), Some((_, stage, _))) = (art, &stage) {
            // Centred, which is nowhere but the corner unless the window has
            // just changed size and the scene for the new one is still coming.
            let x0 = doc.x + (cols as i32 - art.size.0 as i32) / 2 * self.cell_w;
            self.draw_art(editor, art, x0, doc.y, |row, col| {
                !stage.menu.contains(row, col + (cols.saturating_sub(art.size.0)) / 2)
            });
        }
        let art = art.filter(|_| logo_rows > 0);
        let logo = logo.filter(|_| logo_rows > 0);
        let logo_rows = logo_rows as i32;

        // The menu is laid out as a *block*: one left edge for every heading,
        // key and label, with the hints flush against one right edge. Centring
        // each row on its own width instead — which is what this used to do —
        // is what made the old screen look like a poem rather than a menu.
        let (key_w, body_w, hint_w) = menu_widths(&rows);
        let block_cols = body_w + hint_w;
        let x0 = doc.x + (cols.saturating_sub(block_cols) / 2) as i32 * self.cell_w;
        let label_x = x0 + key_w as i32 * self.cell_w;

        // The logo claims whole rows, so the block below it stays on the text
        // grid and the whole arrangement is still centred as one thing rather
        // than as a picture with a list under it.
        //
        // One blank row between the picture and the text, when there is one.
        let gap = if logo_rows > 0 { 1 } else { 0 };
        let total = (rows.len() as i32 + logo_rows + gap) * self.line_h;
        let y0 = match &stage {
            Some((_, _, top)) => doc.y + *top as i32 * self.line_h,
            None => doc.y + ((doc.h - total) / 2).max(0),
        };

        if let Some((id, im)) = logo {
            let x = doc.x + (doc.w - im.width as i32) / 2;
            self.draw_image_at(id, im, x, y0);
        }
        if let Some(art) = art {
            // Centred as a block: it is a picture, and its lines hold each
            // other's places.
            let x0 = doc.x + (cols.saturating_sub(ART_SIZE.0) / 2) as i32 * self.cell_w;
            self.draw_art(editor, art, x0, y0, |_, _| true);
        }
        let y0 = y0 + (logo_rows + gap) * self.line_h;

        // With the theme's picture in its place the logo is a small one, at the
        // far end of the first heading's line. Nothing is written there, and a
        // scene keeps clear of it already, so it costs neither of them a row.
        let head = rows.iter().position(|r| matches!(r, Dash::Heading(_)));
        if let (Some((id, im)), Some(head)) = (mark, head) {
            let blank = head > 0 && matches!(rows[head - 1], Dash::Blank);
            let h = self.line_h * if blank { 2 } else { 1 };
            let w = im.width as i32 * h / im.height.max(1) as i32;
            let x = x0 + block_cols as i32 * self.cell_w - w;
            let y = y0 + (head as i32 + 1) * self.line_h - h;
            self.blit_image(id, im, x, y, w as u32, h as u32);
        }

        for (i, row) in rows.iter().enumerate() {
            let y = y0 + i as i32 * self.line_h;
            if y + self.line_h > doc.y + doc.h {
                break;
            }
            match row {
                Dash::Blank => {}
                // Prose, centred on its own width — the one thing here that
                // should be ragged, because that is what centred prose is.
                Dash::Banner(text) => {
                    let x = doc.x + center_col(text, cols) as i32 * self.cell_w;
                    self.draw_str(text, x, y, banner_c);
                }
                Dash::Tagline(text) => {
                    let x = doc.x + center_col(text, cols) as i32 * self.cell_w;
                    self.draw_run(text, x, y, rgb(accent), Cut { italic: true, ..Cut::plain(100) });
                }
                Dash::Footer(text) => {
                    let x = doc.x + center_col(text, cols) as i32 * self.cell_w;
                    self.draw_str(text, x, y, foot_c);
                }
                // Bold, which is the whole job of a section title: it has to be
                // skippable, and a heading you have to read to identify as one
                // is not.
                Dash::Heading(text) => {
                    self.draw_weighted(text, x0, y, head_c, true);
                }
                Dash::Item {
                    key,
                    label,
                    hint,
                    selected,
                } => {
                    if *selected {
                        // A full-width bar across the block, not a box hugging
                        // the text: rows of different lengths otherwise give
                        // the selection a different shape on every row.
                        self.fill(
                            x0 - self.cell_w,
                            y,
                            (block_cols + 2) as i32 * self.cell_w,
                            self.line_h,
                            sel_bg,
                        );
                    }
                    // The key is the accent even unselected. It is the one part
                    // of the row that is an *instruction* rather than a name,
                    // and colouring it is what makes the column scannable.
                    let mut buf = [0u8; 4];
                    self.draw_str(key.encode_utf8(&mut buf), x0, y, rgb(accent));
                    let label_c = if *selected { rgb(accent) } else { row_c };
                    self.draw_weighted(label, label_x, y, label_c, *selected);
                    // Flush against the block's right edge, so the hints line
                    // up as a column whatever their individual lengths.
                    if !hint.is_empty() {
                        let x = x0
                            + (block_cols.saturating_sub(str_cells(hint))) as i32 * self.cell_w;
                        self.draw_str(hint, x, y, hint_c);
                    }
                }
            }
        }
    }

    /// The cells a full-screen scene has to play with, as of the last draw.
    pub fn stage(&self) -> Option<Stage> {
        self.stage
    }

    /// The theme's picture, its top left cell at `x0`, `y0`, wherever `shows`
    /// says a cell may be drawn.
    fn draw_art(&mut self, editor: &Editor, art: &Art, x0: i32, y0: i32, shows: impl Fn(usize, usize) -> bool) {
        let fg = editor.settings.foreground;
        // The cells are sorted by character, so the colour is looked up a dozen
        // times rather than once each, and the blits batch.
        let mut last = (0, ' ', rgb(fg));
        for &(c, row, col) in art.now() {
            if !shows(row as usize, col as usize) {
                continue;
            }
            if c != last.0 {
                let (glyph, face) = art.glyph(c);
                last = (c, glyph, rgb(editor.theme.color(face, fg)));
            }
            let (x, y) = (x0 + col as i32 * self.cell_w, y0 + row as i32 * self.line_h);
            self.draw_char(last.1, x, y, last.2);
        }
    }

    /// A picture at an exact rectangle, for chrome rather than for a line of a
    /// document.
    ///
    /// [`Renderer::draw_image`] places by the *text baseline* — ascent, depth,
    /// the rows the line claimed — because an inline figure has to sit on the
    /// line it belongs to. The dashboard has no line to sit on, and passing it
    /// through that arithmetic would put the logo wherever a baseline would
    /// have been. Same cache, same texture lifetime; only the placement differs.
    fn draw_image_at(&mut self, id: ImageId, image: &Image, x: i32, y: i32) {
        self.blit_image(id, image, x, y, image.width, image.height);
    }
}

/// What of the dashboard fits in `fit` rows: the rows to draw, and how many
/// rows the logo keeps (`0` when it was dropped).
///
/// Least important first: the logo, then every blank gap (a blank banner line
/// is one), then the banner,
/// then the footer — so the menu, which is the part you act on, is the last
/// thing a short window loses. Since `line_spacing` made rows taller a 760px
/// window was already losing the bottom of START and the footer. When even the
/// menu does not fit, it is windowed to keep the selection on screen, because
/// a dashboard whose highlighted row is below the edge picks a file you cannot
/// see.
pub(crate) fn dashboard_fit(mut rows: Vec<Dash>, logo_rows: usize, fit: usize) -> (Vec<Dash>, usize) {
    // The logo's rows plus the blank one under it.
    if rows.len() + logo_rows + usize::from(logo_rows > 0) <= fit {
        return (rows, logo_rows);
    }
    let shed: [fn(&Dash) -> bool; 3] = [
        // A banner's own empty lines are gaps too: a config spaces its
        // epigraph out with them, and they should go before its words do.
        |r| matches!(r, Dash::Blank) || matches!(r, Dash::Banner(s) if s.trim().is_empty()),
        |r| matches!(r, Dash::Banner(_) | Dash::Tagline(_)),
        |r| matches!(r, Dash::Footer(_)),
    ];
    for drop in shed {
        if rows.len() <= fit {
            break;
        }
        rows.retain(|r| !drop(r));
    }
    if rows.len() > fit {
        let sel = rows
            .iter()
            .position(|r| matches!(r, Dash::Item { selected: true, .. }))
            .unwrap_or(0);
        let first = sel.saturating_sub(fit.saturating_sub(1));
        rows = rows.into_iter().skip(first).take(fit).collect();
    }
    (rows, 0)
}

/// A rectangle of cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cells {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl Cells {
    fn contains(&self, row: usize, col: usize) -> bool {
        (self.x..self.x + self.w).contains(&col) && (self.y..self.y + self.h).contains(&row)
    }
}

/// The dashboard as a full-screen scene has it: how many cells there are, and
/// the ones the menu keeps. The scene is drawn *for* this, so that something in
/// it can stand on the menu; the app asks Lisp for a new one when it changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stage {
    pub cols: usize,
    pub rows: usize,
    pub menu: Cells,
}

impl Stage {
    /// Smaller than this and there is no room for a scene *and* a menu.
    const LEAST: (usize, usize) = (60, 20);

    /// What of `rows` to draw, the stage, and the row the text starts on. `None`
    /// for a pane too small to be one.
    ///
    /// The banner and the footer go: the scene is the banner. The menu sits
    /// below the middle, because what happens in a scene happens above it.
    pub(crate) fn new(rows: &[Dash], cols: usize, fit: usize) -> Option<(Vec<Dash>, Stage, usize)> {
        if cols < Self::LEAST.0 || fit < Self::LEAST.1 {
            return None;
        }
        let kept = rows.iter().filter(|r| !matches!(r, Dash::Banner(_) | Dash::Footer(_))).cloned();
        let (kept, _) = dashboard_fit(kept.collect(), 0, fit - 2);
        let spare = fit - kept.len();
        // At least twelve rows above it where there are twelve to have, and two
        // thirds of what is spare in a tall window; always one row below.
        let top = (spare * 2 / 3).max(12).min(spare - 1);
        let (_, body, hint) = menu_widths(&kept);
        let widest = kept.iter().fold(body + hint, |w, r| match r {
            Dash::Tagline(t) => w.max(str_cells(t)),
            _ => w,
        });
        // Two clear columns either side and a clear row above and below.
        let w = (widest + 4).min(cols);
        let menu = Cells {
            x: (cols - w) / 2,
            y: top - 1,
            w,
            h: (kept.len() + 2).min(fit + 1 - top),
        };
        Some((kept, Stage { cols, rows: fit, menu }, top))
    }
}

/// [`dashboard_fit`] for a screen whose picture is the theme's.
///
/// The logo is the first thing a short window drops; this is nearly the last.
/// The standard banner, the footer and the gaps go before it, because they say
/// the same thing every day, and the default window is short enough that
/// anything else would mean most people never saw their theme's picture.
pub(crate) fn dashboard_fit_art(rows: Vec<Dash>, art_rows: usize, fit: usize) -> (Vec<Dash>, usize) {
    let mut short = rows.clone();
    let shed: [fn(&Dash) -> bool; 4] = [
        |_| false,
        |r| matches!(r, Dash::Banner(_)),
        |r| matches!(r, Dash::Footer(_)),
        |r| matches!(r, Dash::Blank),
    ];
    for drop in shed {
        short.retain(|r| !drop(r));
        // The blank row under the picture counts, as the logo's does.
        if short.len() + art_rows + 1 <= fit {
            return (short, art_rows);
        }
    }
    dashboard_fit(rows, art_rows, fit)
}

/// Column at which to start drawing `s` so it lands centered in `cols` columns.
/// Counts *cells* — the dashboard banner is box-drawing art, so a byte count
/// would push it a third of the way off screen and a character count would
/// mis-centre any row with an emoji in it.
pub(crate) fn center_col(s: &str, cols: usize) -> usize {
    cols.saturating_sub(str_cells(s)) / 2
}

/// Cells between the key and the label it names.
const KEY_PAD: usize = 3;

/// Least gap between the longest label and the hint column. Four rather than
/// one or two: with a single space the hint reads as part of the label, and the
/// whole point of setting it flush right is that it is a different kind of
/// thing.
pub(crate) const HINT_PAD: usize = 4;

/// How wide the dashboard's menu block is, in cells: `(key column, everything
/// left of the hints, hint column)`. Every item shares them, which is what makes
/// the block a block — one left edge for the keys, one for the labels, one right
/// edge for the hints.
///
/// Headings are measured from the block's left edge rather than from the label
/// column, because that is where they are drawn. A section title longer than
/// every row under it would otherwise hang out of the block it is titling.
pub(crate) fn menu_widths(rows: &[Dash]) -> (usize, usize, usize) {
    let key_w = 1 + KEY_PAD;
    let (mut body, mut hint) = (0, 0);
    for row in rows {
        match row {
            Dash::Item { label, hint: h, .. } => {
                body = body.max(key_w + str_cells(label));
                if !h.is_empty() {
                    hint = hint.max(str_cells(h) + HINT_PAD);
                }
            }
            Dash::Heading(h) => body = body.max(str_cells(h)),
            _ => {}
        }
    }
    (key_w, body, hint)
}

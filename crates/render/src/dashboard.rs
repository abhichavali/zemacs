//! The dashboard: banner, menu and footer, and what is dropped first when the
//! window is too short for all of it.

use super::*;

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

        let logo = editor.dashboard.logo.and_then(|id| Some((id, editor.image(id)?)));
        let logo_rows = logo.map_or(0, |(_, im)| {
            (im.height as usize).div_ceil(self.line_h.max(1) as usize)
        });
        let fit = (doc.h / self.line_h.max(1)).max(0) as usize;
        let (rows, logo_rows) = dashboard_fit(editor.dashboard.rows(), logo_rows, fit);
        let logo = logo.filter(|_| logo_rows > 0);
        let logo_rows = logo_rows as i32;

        // The menu is laid out as a *block*: one left edge for every heading,
        // key and label, with the hints flush against one right edge. Centring
        // each row on its own width instead — which is what this used to do —
        // is what made the old screen look like a poem rather than a menu.
        let (key_w, body_w, hint_w) = menu_widths(&rows);
        let block_cols = body_w + hint_w;
        let x0 = doc.x + (visible_cols(doc.w, self.cell_w).saturating_sub(block_cols) / 2) as i32
            * self.cell_w;
        let label_x = x0 + key_w as i32 * self.cell_w;

        // The logo claims whole rows, so the block below it stays on the text
        // grid and the whole arrangement is still centred as one thing rather
        // than as a picture with a list under it.
        //
        // One blank row between the picture and the text, when there is one.
        let gap = if logo_rows > 0 { 1 } else { 0 };
        let total = (rows.len() as i32 + logo_rows + gap) * self.line_h;
        let y0 = doc.y + ((doc.h - total) / 2).max(0);

        if let Some((id, im)) = logo {
            let x = doc.x + (doc.w - im.width as i32) / 2;
            self.draw_image_at(id, im, x, y0);
        }
        let y0 = y0 + (logo_rows + gap) * self.line_h;
        let cols = visible_cols(doc.w, self.cell_w);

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
        |r| matches!(r, Dash::Banner(_)),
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

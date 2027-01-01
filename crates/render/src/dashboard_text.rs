//! The dashboard as Emacs would have it: everything a character of the coding font in
//! its cell, the rules too, and nothing that is not but the bar across the row that is
//! chosen. No panel and no corners, whatever the theme's are, and the bar does not glide:
//! it is there and then it is here. The colours are the theme's own ([`Tones`]).
//!
//! What is on it, what a short pane goes without and what a click finds are
//! `dashboard.rs`'s, which has the card. This is how wide it is and how it is drawn.

use super::dashboard::{foot_that_fits, is_picture, path_that_fits, set_rows, Fit, Menu};
use super::popup::{truncate, wrap_by, HOVER};
use super::*;
use zemacs_core::dashboard::ART_SIZE;
use zemacs_core::frame::WindowId;

/// From the start of a row to its label: the key, and three clear cells.
const KEY: usize = 4;

/// Clear cells between the longest label and the column at the far end, and between two
/// sections beside each other. Four: with a single one the far end reads as part of the
/// label, and the point of setting it over there is that it is another kind of thing.
pub(crate) const GAP: usize = 4;

/// The narrowest a section is worth setting beside another.
pub(crate) const LEAST: usize = 34;

/// As much of a file's directory as is worth a wider menu. It gets more where a longer
/// label has made the room.
const PATH: usize = 20;

impl Renderer {
    /// The menu, its first row at the top of `at` and its middle at the middle of it,
    /// which is the pane: a picture is centred on that too, and half a cell the other
    /// way would put the edges of one a column off the other's.
    pub(crate) fn draw_text_menu(&mut self, editor: &Editor, window: WindowId, menu: Menu, at: Area) {
        let bg = editor.settings.background;
        let page = Tones::on(editor, bg);
        let (cw, lh) = (self.cell_w, self.line_h);
        let cols = at.w / cw;
        let block = (menu.columns * menu.column + (menu.columns - 1) * GAP as i32 * cw) / cw;
        // Prose is centred line by line: the one thing here that should be ragged,
        // because that is what centred prose is.
        let mid = |cells: i32| at.x + (cols - cells).div_euclid(2) * cw;
        let centre = |s: &str| mid(str_cells(s) as i32);
        for (row, c, y) in &menu.set {
            let (x, y) = (mid(block) + c * (menu.column + GAP as i32 * cw), at.y + y);
            match row {
                Dash::Blank => {}
                Dash::Banner(text) => {
                    self.draw_str(text, centre(text), y, page.second);
                }
                // What a theme says of itself is a comment on the picture, and is set
                // as the theme sets one.
                Dash::Tagline(text) => {
                    self.draw_run(text, centre(text), y, page.second, Cut { italic: true, ..Cut::plain(100) });
                }
                Dash::Footer(text) => {
                    let text = foot_that_fits(text, |s| str_cells(s) as i32 <= menu.w / cw);
                    self.draw_str(text, centre(text), y, page.third);
                }
                Dash::Heading(text) => self.draw_section(editor, text, x, y, menu.column),
                Dash::Item { key, label, hint, file, nth, selected } => {
                    // The whole width of the menu and not the width of the words, or it
                    // would be another shape on every row.
                    let bar = Area { x: x - cw, y, w: menu.column + 2 * cw, h: lh };
                    self.dash_rows.push((window, bar, *nth));
                    let under = match selected {
                        true => chosen_ground(editor, bg),
                        false if editor.dashboard.hover == Some(*nth) => mix(bg, editor.settings.foreground, HOVER),
                        false => bg,
                    };
                    let tones = match under == bg {
                        true => page,
                        false => Tones::on(editor, under),
                    };
                    if under != bg {
                        self.fill(bar.x, bar.y, bar.w, bar.h, tones.ground);
                    }
                    let mut buf = [0u8; 4];
                    self.draw_weighted(key.encode_utf8(&mut buf), x, y, tones.key, true);
                    let column = (menu.column / cw) as usize;
                    let end = far_end(label, hint, *file, column);
                    self.draw_weighted(&truncate(label, column.saturating_sub(KEY)), x + KEY as i32 * cw, y, tones.text, *selected);
                    self.draw_right(&end, x + menu.column, y, tones.third);
                }
            }
        }
    }

    /// The name of a section, and a rule from it to the end of its column. The rule is
    /// what makes two lists of words two lists, and says how wide the bar will be before
    /// it is on a row of them. It is a character like the rest: `boxes.rs` draws that one
    /// to the cell, so it has no gaps in any font.
    fn draw_section(&mut self, editor: &Editor, name: &str, x: i32, y: i32, column: i32) {
        let bg = editor.settings.background;
        let ink = legible(editor.theme.color(HlKind::Heading2, accent(editor)), bg, 3.0);
        let after = self.draw_weighted(&name.to_uppercase(), x, y, rgb(ink), true) + self.cell_w;
        // A theme's divider is as wide as a window is tall, and may be all but the
        // colour of the page. One line of it has to be a little more than that.
        let rule = legible(divider_shade(editor), bg, 1.5);
        for i in 0..(x + column - after) / self.cell_w {
            self.draw_char('\u{2500}', after + i * self.cell_w, y, rgb(rule));
        }
    }
}

/// The prose of `rows` in a pane of `cols`: what is too long for it goes on on another
/// line, and a banner drawn with characters, which cannot, is not there.
pub(crate) fn prose_in(rows: Vec<Dash>, cols: usize) -> Vec<Dash> {
    let room = cols.saturating_sub(2).max(1);
    let drawn = |r: &Dash| matches!(r, Dash::Banner(s) if is_picture(s));
    let whole = rows.iter().filter(|r| drawn(r)).all(|r| matches!(r, Dash::Banner(s) if str_cells(s) <= cols));
    let wrapped = |s: &str, w: usize| wrap_by(s, w as i32, |s| str_cells(s) as i32);
    // Into lines of about one length, and not into a full one and a word.
    let wrap = |s: &str| match wrapped(s, room) {
        lines if lines.len() < 2 => lines,
        lines => {
            let even = (str_cells(s) / lines.len()).max(1)..room;
            even.map(|w| wrapped(s, w)).find(|even| even.len() == lines.len()).unwrap_or(lines)
        }
    };
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        match &row {
            _ if drawn(&row) && !whole => {}
            _ if drawn(&row) => out.push(row),
            Dash::Banner(s) => out.extend(wrap(s).into_iter().map(Dash::Banner)),
            Dash::Tagline(s) => out.extend(wrap(s).into_iter().map(Dash::Tagline)),
            // Over the first section with nothing above it, a gap is only a menu that
            // is not in the middle.
            Dash::Blank if out.is_empty() => {}
            _ => out.push(row),
        }
    }
    out
}

/// What goes at the far end of a row in a column this many cells wide: the keys that do
/// the same anywhere, or the directory of a file, if there is the room for it.
pub(crate) fn far_end(label: &str, hint: &str, file: bool, column: usize) -> String {
    let room = column.saturating_sub(KEY + str_cells(label) + 2);
    match file {
        true => path_that_fits(hint, |s| str_cells(s) <= room),
        false if str_cells(hint) <= room => hint.to_string(),
        // Half a key sequence is another one.
        false => String::new(),
    }
}

/// How many cells a column of the menu wants: as its widest row does.
fn column_cells(rows: &[Dash]) -> usize {
    let cells = rows.iter().filter_map(|r| match r {
        Dash::Item { label, hint, .. } if hint.is_empty() => Some(KEY + str_cells(label)),
        Dash::Item { label, hint, .. } => {
            let hint = path_that_fits(hint, |s| str_cells(s) <= PATH);
            Some(KEY + str_cells(label) + GAP + str_cells(&hint))
        }
        Dash::Heading(text) => Some(str_cells(text)),
        _ => None,
    });
    cells.max().unwrap_or(0)
}

/// What fits, in whole cells of `cell` and at most `wide` pixels. The prose is measured
/// too: a scene is kept clear of all of it, and not only of the rows.
///
/// Under a picture, one section over the other is as wide as the picture, so that the
/// bar across it ends where that does and the page has two edges instead of four.
/// `round` is for the menu that a scene goes round: there every column it does not take
/// is one more of the scene.
pub(crate) fn text_menu(fit: Fit, round: bool, wide: i32, cell: (i32, i32)) -> Menu {
    let wide = visible_cols(wide, cell.0);
    let columns = if fit.beside { 2 } else { 1 };
    let between = (columns - 1) * GAP;
    let least = if round || fit.beside { 0 } else { ART_SIZE.0 - 2 };
    let column = column_cells(&fit.rows).max(least).min(wide.saturating_sub(between) / columns);
    let widest = fit.rows.iter().map(|r| match r {
        Dash::Tagline(s) | Dash::Banner(s) => str_cells(s),
        Dash::Footer(s) => str_cells(foot_that_fits(s, |s| str_cells(s) <= wide)),
        _ => 0,
    });
    let w = widest.max().unwrap_or(0).max(columns * column + between).min(wide);
    let (set, h) = set_rows(fit.rows, fit.beside, |_| cell.1);
    Menu { set, column: column as i32 * cell.0, columns: columns as i32, w: w as i32 * cell.0, h }
}

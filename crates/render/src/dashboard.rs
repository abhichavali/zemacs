//! The dashboard: the theme's picture, and over it or under it the menu. What is
//! dropped first when the window is too short for all of it is here too.
//!
//! The menu has two styles, which are a setting a theme may choose. As a *card* it is
//! set like a panel of an application, and that is here; as *text* it is on the grid of
//! the coding font, and how wide that is and how it is drawn are `dashboard_text.rs`.
//! The rest is one and the same: what is on it, what a short pane loses, two sections
//! beside each other, the picture, and the rows a click finds.
//!
//! The picture is characters and stays on the grid of the coding font. A scene that
//! fills the pane is drawn *round* the menu, and its people stand on it, so the menu
//! is measured first, in pixels, and the scene is told the cells that covers.

use super::dashboard_text::{prose_in, text_menu, GAP, LEAST};
use super::*;
use zemacs_core::dashboard::{Art, ART_SIZE};
use zemacs_core::frame::WindowId;
use zemacs_core::look::DashboardStyle;

/// The words over the menu, when it has a picture to share the pane with: the mark,
/// the name and the theme's line, at the left like the title of a window.
const NAME: &str = "zemacs";

/// Where each row of the menu goes: the row, which column it is in, and how far down.
pub(crate) type Set = Vec<(Dash, i32, i32)>;

/// The menu, laid out: its rows, how wide a column of it is and how many there are,
/// and the size of the whole.
pub(crate) struct Menu {
    pub set: Set,
    pub column: i32,
    pub columns: i32,
    pub w: i32,
    pub h: i32,
}

impl Renderer {
    // --- dashboard --------------------------------------------------------

    /// The startup screen, in whichever pane holds the dashboard buffer: `doc` is
    /// that pane's text rectangle, not the window's.
    pub(crate) fn draw_dashboard(&mut self, editor: &Editor, window: WindowId, doc: Area) {
        let dash = &editor.dashboard;
        // The theme's own picture stands where the logo would, or behind the
        // whole screen.
        let cols = visible_cols(doc.w, self.cell_w);
        let rows_of_pane = (doc.h / self.line_h.max(1)).max(0) as usize;
        let art = dash.art.as_ref().filter(|_| editor.settings.theme_animation);
        let mark = dash.logo.and_then(|id| Some((id, editor.image(id)?)));
        let mut rows = dash.rows();
        let text = self.text_dashboard();
        if text {
            rows = prose_in(rows, cols);
        } else if art.is_some() && !matches!(rows.first(), Some(Dash::Tagline(_))) {
            // The head of the menu is drawn in the tagline's place, with or
            // without one.
            rows.insert(0, Dash::Tagline(String::new()));
        }
        if art.is_some_and(|a| a.full) && Stage::fits(cols, rows_of_pane) {
            rows.retain(|r| !matches!(r, Dash::Banner(_) | Dash::Footer(_)));
            while matches!(rows.last(), Some(Dash::Blank)) {
                rows.pop();
            }
            // What is clear round the menu: in text there is no edge to keep the scene
            // off the words, so it is two columns and a row.
            let (pad, over) = if text { (2 * self.cell_w, self.line_h) } else { (self.air(10), self.air(10)) };
            // As tall as leaves the scene its twelve rows, or if it cannot, as leaves
            // a clear one at either end.
            let left = |rows: usize| rows_of_pane.saturating_sub(rows) as i32 * self.line_h - 2 * over;
            let wide = doc.w * 9 / 10 - 2 * pad;
            let beside = self.room_for_two(&rows, wide);
            let tall = |r: &Dash| self.tall(r, true);
            let fit = whole_fit(&rows, left(Stage::OVER), beside, tall)
                // Short of those, the way of setting it that leaves the scene more.
                .or_else(|| (beside && side_by_side(&rows, left(2), tall)).then_some(true))
                .or_else(|| whole_fit(&rows, left(2), false, tall))
                .map(|beside| Fit { rows: rows.clone(), over: 0, beside })
                .unwrap_or_else(|| fit_menu(rows, 0, true, text, left(2), beside, tall));
            let menu = self.menu(fit, true, wide, true);
            let cells = |px: i32, cell: i32| (px + cell - 1).div_euclid(cell.max(1)) as usize;
            let (w, h) = (cells(menu.w + 2 * pad, self.cell_w), cells(menu.h + 2 * over, self.line_h));
            let stage = Stage::new(cols, rows_of_pane, (w, h));
            self.stage.get_or_insert(stage);
            if let Some(art) = art {
                // Centred, which is nowhere but the corner unless the window has
                // just changed size and the scene for the new one is still coming.
                let off = cols as i32 - art.size.0 as i32;
                self.draw_art(editor, art, doc.x + off / 2 * self.cell_w, doc.y, |row, col| {
                    !stage.menu.contains(row, col + (cols.saturating_sub(art.size.0)) / 2)
                });
            }
            // The card is those cells to the pixel, or what stands on it would hang
            // over it or be up to its ankles.
            let m = stage.menu;
            let card = Area {
                x: doc.x + m.x as i32 * self.cell_w,
                y: doc.y + m.y as i32 * self.line_h,
                w: m.w as i32 * self.cell_w,
                h: m.h as i32 * self.line_h,
            };
            let ground = if text { editor.settings.background } else { popup_bg(editor, 0.0) };
            if !text {
                self.surface(card, rgb(ground), rgb(popup_border(editor, 0.18)), 8);
            }
            let at = Area { x: card.x + pad, y: card.y + (card.h - menu.h) / 2, w: card.w - 2 * pad, h: menu.h };
            let at = if text { Area { x: doc.x, w: doc.w, ..at } } else { at };
            return self.draw_menu(editor, window, menu, at, ground, mark, true);
        }

        // Over the menu and not behind it: the picture, or the logo a config chose.
        // A pane too small to be a stage has the menu and no scene.
        // In text the logo is not there beside a picture either: it is the one thing
        // that would not be made of letters, and the picture is the theme's own mark.
        let headed = art.is_some();
        let margin = (self.rim(&editor.settings).side / self.cell_w.max(1)) as usize;
        let art = art.filter(|a| !a.full).and_then(|a| Some((a, picture_col(a.span, cols, margin)?)));
        let gap = if text { self.line_h } else { self.air(16) };
        let over = match (art, mark) {
            (Some(_), _) => ART_SIZE.1 as i32 * self.line_h + gap,
            // Whole rows of it, so that what is under it is on the grid still.
            (None, Some((_, im))) if !headed && text => (im.height as i32 + self.line_h - 1) / self.line_h * self.line_h + gap,
            (None, Some((_, im))) if !headed => im.height as i32 + gap,
            _ => 0,
        };
        let wide = doc.w - 2 * if text { self.cell_w } else { self.air(16) };
        let beside = self.room_for_two(&rows, wide);
        let fit = fit_menu(rows, over, art.is_some(), text, doc.h, beside, |r| self.tall(r, headed));
        let over = fit.over;
        let menu = self.menu(fit, false, wide, headed);
        // On the grid in text: two panes side by side are then one page.
        let row = if text { self.line_h } else { 1 };
        let y = doc.y + (doc.h - menu.h - over).max(0) / 2 / row * row;
        if over > 0 {
            if let Some((art, col)) = art {
                self.draw_art(editor, art, doc.x + col * self.cell_w, y, |_, _| true);
            } else if let Some((id, im)) = mark {
                self.draw_image_at(id, im, doc.x + (doc.w - im.width as i32) / 2, y);
            }
        }
        let at = Area { x: doc.x + (doc.w - menu.w) / 2, y: y + over, w: menu.w, h: menu.h };
        let at = if text { Area { x: doc.x, w: doc.w, ..at } } else { at };
        self.draw_menu(editor, window, menu, at, editor.settings.background, mark, headed);
    }

    fn text_dashboard(&self) -> bool {
        self.look.dashboard == DashboardStyle::Text
    }

    /// What fits, laid out in at most `wide` pixels; `round` when a scene goes round it.
    fn menu(&self, fit: Fit, round: bool, wide: i32, headed: bool) -> Menu {
        if self.text_dashboard() {
            return text_menu(fit, round, wide, (self.cell_w, self.line_h));
        }
        let gap = self.air(20);
        let columns = if fit.beside { 2 } else { 1 };
        let column = self.column_w(&fit.rows, (wide - (columns - 1) * gap) / columns);
        let (set, h) = set_rows(fit.rows, fit.beside, |r| self.tall(r, headed));
        let head = set.iter().find_map(|(r, ..)| match r {
            Dash::Tagline(t) if headed => Some(self.mark_side() + self.air(28) + self.ui_w(t, Ui::small().italic())),
            _ => None,
        });
        let w = (columns * column + (columns - 1) * gap).max(head.unwrap_or(0)).min(wide);
        Menu { set, column: (w - (columns - 1) * gap) / columns, columns, w, h }
    }

    /// Whether the menu has two sections, and they can be beside each other in `wide`
    /// pixels without either being cut to a stub.
    fn room_for_two(&self, rows: &[Dash], wide: i32) -> bool {
        let (gap, least) = if self.text_dashboard() {
            (GAP as i32 * self.cell_w, LEAST as i32 * self.cell_w)
        } else {
            (self.air(20), self.pt(230))
        };
        two_columns(rows) && (wide - gap) / 2 >= least
    }

    /// The side of the small logo at the head of the menu.
    fn mark_side(&self) -> i32 {
        self.ui_h(Ui::title().bold()) + self.ui_h(Ui::small())
    }

    /// How tall a row of the menu is.
    fn tall(&self, row: &Dash, headed: bool) -> i32 {
        match row {
            _ if self.text_dashboard() => self.line_h,
            Dash::Item { .. } => self.ui_h(Ui::body()) + self.air(8),
            Dash::Heading(_) => self.ui_h(Ui::small()) + self.air(8),
            Dash::Blank => self.air(12),
            Dash::Tagline(_) if headed => self.mark_side() + self.air(6),
            Dash::Tagline(_) => self.ui_h(Ui::small()) + self.air(12),
            Dash::Banner(s) if is_picture(s) => self.line_h,
            Dash::Banner(s) if s.trim().is_empty() => self.air(8),
            Dash::Banner(_) => self.ui_h(Ui::body()) + self.air(2),
            Dash::Footer(_) => self.ui_h(Ui::small()) + self.air(4),
        }
    }

    /// How wide a column of the menu wants to be, and no more than `most`: every row
    /// shares it, which is what makes the block a block, with one left edge for the
    /// keys, one for the labels and one right edge for the hints.
    fn column_w(&self, rows: &[Dash], most: i32) -> i32 {
        let widest = rows.iter().filter_map(|r| match r {
            Dash::Item { label, hint, file, .. } => {
                let hint = match (hint.is_empty(), file) {
                    (true, _) => 0,
                    // A long path is no reason for a wide menu. Its end is shown.
                    (false, true) => self.ui_w(hint, Ui::small()).min(self.pt(170)) + self.air(24),
                    (false, false) => self.keys_w(hint) + self.air(24),
                };
                Some(self.label_x() + self.ui_w(label, Ui::body()) + hint + self.air(8))
            }
            _ => None,
        });
        // Not so narrow that a menu of short words is a stick in the middle of a wide
        // window.
        widest.max().unwrap_or(0).max(self.pt(330)).min(most).max(0)
    }

    /// From the left of a row to its label: its inset, its key, and the gap after.
    fn label_x(&self) -> i32 {
        self.air(8) + self.cap_h() + self.air(10)
    }

    /// The menu, its top left corner at `at`'s, on `ground`.
    #[allow(clippy::too_many_arguments)]
    fn draw_menu(
        &mut self,
        editor: &Editor,
        window: WindowId,
        menu: Menu,
        at: Area,
        ground: [f32; 3],
        mark: Option<(ImageId, &Image)>,
        headed: bool,
    ) {
        if self.text_dashboard() {
            return self.draw_text_menu(editor, window, menu, at);
        }
        let fg = editor.settings.foreground;
        let ink = |t: f32| rgb(mix(ground, fg, t));
        let item_h = self.tall(&Dash::Item { key: ' ', label: String::new(), hint: String::new(), file: false, nth: 0, selected: false }, headed);
        // What the card has more than the menu asked for goes to its columns.
        let gap = if menu.columns > 1 { (menu.w - menu.columns * menu.column) / (menu.columns - 1) } else { 0 };
        let column = menu.column + (at.w - menu.w) / menu.columns;
        let left = |c: i32| at.x + c * (column + gap);
        let r = (self.radius() * 3 / 4).min(item_h / 2);

        let chosen = menu.set.iter().find(|(r, ..)| matches!(r, Dash::Item { selected: true, .. }));
        let lit = |r: &Dash| matches!(r, Dash::Item { nth, selected: false, .. } if Some(*nth) == editor.dashboard.hover);
        if let Some(&(_, c, y)) = menu.set.iter().find(|(r, ..)| lit(r)) {
            self.fill_rounded(left(c), at.y + y, column, item_h, r, ink(0.06));
        }
        if let Some(&(_, c, y)) = chosen {
            // From where the menu is and not from the window's corner, so that a
            // window being dragged larger takes its highlight along.
            let x = self.toward(Moving::Chosen(window, true), (left(c) - at.x) as f32).round() as i32;
            let y = self.toward(Moving::Chosen(window, false), y as f32).round() as i32;
            let fill = rgb(mix(ground, accent(editor), 0.17));
            self.fill_rounded(at.x + x, at.y + y, column, item_h, r, fill);
        }

        for (row, c, y) in &menu.set {
            let (x, y) = (left(*c), at.y + y);
            let inset = self.air(8);
            // Centred on the pane: prose, whose lines are ragged because that is
            // what centred prose is.
            let mid = |w: i32| at.x + (at.w - w) / 2;
            match row {
                Dash::Blank => {}
                Dash::Banner(text) if is_picture(text) => {
                    let w = str_cells(text) as i32 * self.cell_w;
                    self.draw_str(text, mid(w), y, ink(0.72));
                }
                Dash::Banner(text) => {
                    self.ui_text(text, mid(self.ui_w(text, Ui::body())), y, ink(0.72), Ui::body());
                }
                Dash::Tagline(text) if headed => self.draw_head(text, mark, (x + inset, y), at.x + at.w - inset, ink(1.0), ink(0.62)),
                Dash::Tagline(text) => {
                    let ui = Ui::small().italic();
                    self.ui_text(text, mid(self.ui_w(text, ui)), y, ink(0.62), ui);
                }
                Dash::Footer(text) => {
                    let text = foot_that_fits(text, |s| self.ui_w(s, Ui::small()) <= at.w);
                    self.ui_text(text, mid(self.ui_w(text, Ui::small())), y + self.air(4), ink(0.42), Ui::small());
                }
                // Small and faint, which is the whole job of a section's title: it
                // has to be skippable, and one you have to read to know it for a
                // title is not.
                Dash::Heading(text) => {
                    let ui = Ui::small().bold();
                    let y = y + self.air(4);
                    self.ui_text(text, x + inset, y, ink(0.52), ui);
                }
                Dash::Item { key, label, hint, file, nth, selected } => {
                    self.dash_rows.push((window, Area { x, y, w: column, h: item_h }, *nth));
                    let under = if *selected { mix(ground, accent(editor), 0.17) } else { ground };
                    let (middle, tones) = (y + item_h / 2, Tones::on(editor, under));
                    let mut buf = [0u8; 4];
                    let key = key.encode_utf8(&mut buf);
                    // In the middle of the room every key has, wide or narrow.
                    let kx = x + inset + (self.cap_h() - self.keys_w(key)) / 2;
                    self.draw_keys(key, kx, y, item_h, rgb(mix(under, fg, 0.85)), &tones);
                    let end = x + column - inset;
                    let mut edge = end;
                    if !hint.is_empty() && *file {
                        let room = end - x - self.label_x() - self.ui_w(label, Ui::body()) - self.air(16);
                        let hint = path_that_fits(hint, |s| self.ui_w(s, Ui::small()) <= room.min(column / 2));
                        let y = middle - self.ui_h(Ui::small()) / 2;
                        edge = self.ui_right(&hint, end, y, ink(0.52), Ui::small()) - self.air(12);
                    } else if !hint.is_empty() {
                        // The way there from anywhere else, set as what it is: keys,
                        // but not the one to press here.
                        edge = end - self.keys_w(hint);
                        self.draw_keys(hint, edge, y, item_h, rgb(mix(under, fg, 0.56)), &tones);
                        edge -= self.air(12);
                    }
                    let lx = x + self.label_x();
                    let label = self.ui_fit(label, edge - lx, Ui::body());
                    let y = middle - self.ui_h(Ui::body()) / 2;
                    self.ui_text(&label, lx, y, rgb(mix(under, fg, if *selected { 1.0 } else { 0.92 })), Ui::body());
                }
            }
        }
    }

    /// The mark, the name, and what the theme says of itself as far as `end`.
    fn draw_head(&mut self, tagline: &str, mark: Option<(ImageId, &Image)>, at: (i32, i32), end: i32, strong: Color, quiet: Color) {
        let (mut x, y) = at;
        let side = self.mark_side();
        if let Some((id, im)) = mark {
            x += self.draw_logo(id, im, x, y, side) + self.air(12);
        }
        let (name, line) = (Ui::title().bold(), Ui::small().italic());
        let y = if tagline.is_empty() { y + (side - self.ui_h(name)) / 2 } else { y };
        self.ui_text(NAME, x, y, strong, name);
        let tagline = self.ui_fit(tagline, end - x, line);
        self.ui_text(&tagline, x, y + self.ui_h(name), quiet, line);
    }

    /// The cells a full-screen scene has to play with, as of the last draw: in the
    /// first pane there is that has room for one.
    pub fn stage(&self) -> Option<Stage> {
        self.stage
    }

    /// Whether the theme's picture is anywhere on the last frame. A pane can be too
    /// narrow for it, and then there is nothing to play.
    pub fn pictured(&self) -> bool {
        self.pictured
    }

    /// The entry of a dashboard at a point of the window, counted as
    /// [`Dashboard::selected`] is: what a click opens and the pointer lights. Not one
    /// that a window floats over.
    ///
    /// [`Dashboard::selected`]: zemacs_core::dashboard::Dashboard::selected
    pub fn dashboard_row_at(&self, editor: &Editor, frame_index: usize, x: i32, y: i32) -> Option<usize> {
        let over = |a: &Area| (a.x..a.x + a.w).contains(&x) && (a.y..a.y + a.h).contains(&y);
        let &(window, _, nth) = self.dash_rows.iter().find(|(_, a, _)| over(a))?;
        // By what is on top there, since the rows of two windows may be in one place.
        let top = editor.frames.get(frame_index)?.pane_at(self.content_area(), x, y)?.window;
        if top == window {
            return Some(nth);
        }
        self.dash_rows.iter().find(|(w, a, _)| *w == top && over(a)).map(|&(_, _, nth)| nth)
    }

    /// The theme's picture, its top left cell at `x0`, `y0`, wherever `shows`
    /// says a cell may be drawn.
    fn draw_art(&mut self, editor: &Editor, art: &Art, x0: i32, y0: i32, shows: impl Fn(usize, usize) -> bool) {
        self.pictured = true;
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

/// The column that a picture's own first one goes in, which may be some to the left of
/// the text: centred as a block, since its lines hold each other's places. `None` when
/// the pane is too narrow for it, because a picture with its side cut off is not one.
/// It may hang over the `margin` columns either side of the text, which is what margins
/// are for, and one that goes from edge to edge of its canvas may lose a few more: that
/// is ground, or sky, and runs off it anyway.
pub(crate) fn picture_col(span: Option<(usize, usize)>, cols: usize, margin: usize) -> Option<i32> {
    let cols = cols as i32;
    let canvas = ART_SIZE.0 as i32;
    if cols >= canvas {
        return Some((cols - canvas) / 2);
    }
    let (from, to) = span.map_or((0, canvas), |(from, to)| (from as i32, to as i32));
    let over = if to - from >= canvas - 2 { canvas / 8 } else { 0 };
    (to - from <= cols + 2 * margin as i32 + over).then(|| (cols - (to - from)).div_euclid(2) - from)
}

/// The end of a path that fits, since what tells two of them apart is nearly always
/// there. It starts at a name, and in the middle of one only when not even the last
/// fits, unless that would leave a few letters: then it is better not said.
pub(crate) fn path_that_fits(path: &str, fits: impl Fn(&str) -> bool) -> String {
    if fits(path) {
        return path.to_string();
    }
    let from = |(i, _): (usize, _)| format!("…{}", path[i..].trim_start_matches('…'));
    let names = path.match_indices('/').map(|(i, _)| (i, ' ')).map(from);
    let letters = path.char_indices().skip(1).map(from).filter(|s| s.chars().count() > 5);
    names.chain(letters).find(|s| fits(s)).unwrap_or_default()
}

/// Whether a line of a banner is drawn with characters, and has to keep to the grid
/// of the font it was drawn in, or is only words.
pub(crate) fn is_picture(line: &str) -> bool {
    let line = line.trim();
    let odd = line.chars().filter(|c| !c.is_alphanumeric() && !c.is_whitespace()).count();
    line.contains("   ") || line.chars().any(|c| matches!(c, '\u{2500}'..='\u{259f}')) || (odd > 2 && odd * 3 > line.chars().count())
}

/// Whether there are two sections to put beside each other.
fn two_columns(rows: &[Dash]) -> bool {
    rows.iter().filter(|r| matches!(r, Dash::Heading(_))).count() == 2
}

/// The rows, each with its column and how far down it is, and how tall that makes
/// the whole. `beside` puts the second section next to the first.
pub(crate) fn set_rows(rows: Vec<Dash>, beside: bool, tall: impl Fn(&Dash) -> i32) -> (Set, i32) {
    let (mut y, mut column, mut heads) = (0, 0, 0);
    // Where the columns start, and how far down the first of them came.
    let (mut top, mut low) = (0, 0);
    let mut set = Vec::with_capacity(rows.len());
    for row in rows {
        match &row {
            Dash::Heading(_) if beside => {
                heads += 1;
                if heads == 1 {
                    top = y;
                } else {
                    (y, column) = (top, 1);
                }
            }
            // The gap after a section: under the longer of the two, if both are done.
            Dash::Blank if beside && heads == 1 => low = y,
            Dash::Blank if beside && heads == 2 => (y, column) = (y.max(low), 0),
            _ => {}
        }
        let h = tall(&row);
        set.push((row, column, y));
        y += h;
    }
    (set, y.max(low))
}

/// What of the dashboard fits, and how it is to be set.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Fit {
    pub rows: Vec<Dash>,
    /// What the picture over it and the gap under that keep: 0 when it was dropped.
    pub over: i32,
    /// The two sections next to each other.
    pub beside: bool,
}

/// Whether all of `rows` fits in `room`, and if so whether it takes both columns.
fn whole_fit(rows: &[Dash], room: i32, beside: bool, tall: impl Fn(&Dash) -> i32) -> Option<bool> {
    if rows.iter().map(&tall).sum::<i32>() <= room {
        return Some(false);
    }
    (beside && side_by_side(rows, room, tall)).then_some(true)
}

/// Whether all of `rows` fits in `room` with its two sections next to each other.
fn side_by_side(rows: &[Dash], room: i32, tall: impl Fn(&Dash) -> i32) -> bool {
    two_columns(rows) && set_rows(rows.to_vec(), true, tall).1 <= room
}

/// What of the dashboard fits in `room`, with `over` pixels of picture on top of it and
/// each row as tall as `tall` says. `beside` allows two columns, which are tried before
/// anything is dropped.
///
/// Least important first. The logo, which is always the same, is the first thing a
/// short window loses; a theme's own picture (`art`) is nearly the last, because the
/// default window is short enough that anything else would mean most people never saw
/// it. Without it, every blank gap goes (a blank banner line is one), then the banner,
/// then the footer, so the menu, which is the part you act on, is what is left. When
/// even the menu does not fit it is windowed to keep the selection on screen, because
/// a dashboard whose highlighted row is below the edge picks a file you cannot see.
///
/// In `text` the gaps of the menu are the last to go and not the first. Each is a whole
/// row, and without them a picture, a line of prose and two lists are one heap, which is
/// what made this screen look crowded; the picture and the prose go before that. Only the
/// gap under the picture is cheap, as a line under one reads as its caption.
#[allow(clippy::too_many_arguments)]
pub(crate) fn fit_menu(
    rows: Vec<Dash>,
    over: i32,
    art: bool,
    text: bool,
    room: i32,
    beside: bool,
    tall: impl Fn(&Dash) -> i32,
) -> Fit {
    type Drop = fn(&Dash) -> bool;
    let none: Drop = |_| false;
    let banner: Drop = |r| matches!(r, Dash::Banner(_));
    let head: Drop = |r| matches!(r, Dash::Banner(_) | Dash::Tagline(_));
    let foot: Drop = |r| matches!(r, Dash::Footer(_));
    // A banner's own empty lines are gaps too: a config spaces its epigraph out with
    // them, and they should go before its words do.
    let gaps: Drop = |r| matches!(r, Dash::Blank) || matches!(r, Dash::Banner(s) if s.trim().is_empty());
    let tight = over - tall(&Dash::Blank);
    // What to go without next, and what the picture has when it is gone.
    let under: Vec<(Drop, i32)> = match (over > 0, art, text) {
        (false, ..) => vec![],
        (true, false, _) => vec![(none, over)],
        (true, true, true) => vec![(none, over), (banner, over), (foot, over), (none, tight), (head, tight)],
        (true, true, false) => vec![(none, over), (banner, over), (foot, over), (gaps, over), (head, over)],
    };
    let bare: Vec<(Drop, i32)> = match text {
        true => vec![(none, 0), (banner, 0), (foot, 0), (head, 0), (gaps, 0)],
        false => vec![(none, 0), (gaps, 0), (head, 0), (foot, 0)],
    };
    let mut left = Vec::new();
    for steps in [under, bare] {
        left.clone_from(&rows);
        for (drop, over) in steps {
            left.retain(|r| !drop(r));
            // The gap over a footer that is gone is only a menu out of the middle.
            while matches!(left.last(), Some(Dash::Blank)) {
                left.pop();
            }
            // And so is one over the first section with nothing above it.
            if over == 0 && matches!(left.first(), Some(Dash::Blank)) {
                left.remove(0);
            }
            if let Some(beside) = whole_fit(&left, room - over, beside, &tall) {
                return Fit { rows: left, over, beside };
            }
        }
    }
    let whole = |rows: &[Dash]| rows.iter().map(&tall).sum::<i32>();
    let sel = left.iter().position(|r| matches!(r, Dash::Item { selected: true, .. })).unwrap_or(0);
    // From the end first, down to the selection, and then from the start.
    while left.len() > sel + 1 && whole(&left) > room {
        left.pop();
    }
    let first = (0..sel).find(|&i| whole(&left[i..]) <= room).unwrap_or(sel.min(left.len()));
    Fit { rows: left.split_off(first), over: 0, beside: false }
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

    /// The rows a scene would have over the menu, what happens in one being there,
    /// and the clear one under it.
    const OVER: usize = 12;

    pub(crate) fn fits(cols: usize, rows: usize) -> bool {
        cols >= Self::LEAST.0 && rows >= Self::LEAST.1
    }

    /// The stage round a menu of `menu` cells across and down.
    ///
    /// The menu sits below the middle, because what happens in a scene happens above
    /// it: at least eleven rows of it where there are eleven to have, and two thirds
    /// of what is spare in a tall window. There is always one under it.
    pub(crate) fn new(cols: usize, rows: usize, menu: (usize, usize)) -> Stage {
        let (w, h) = (menu.0.min(cols), menu.1.min(rows - 1));
        let spare = rows - h;
        let y = (spare * 2 / 3).max(Self::OVER - 1).min(spare - 1);
        Stage { cols, rows, menu: Cells { x: (cols - w) / 2, y, w, h } }
    }
}

/// As much of the last line as fits. It says a few things with a dot between them, and
/// the last is the one to act on, so the first go, whole: half a hint is no hint.
pub(crate) fn foot_that_fits(line: &str, fits: impl Fn(&str) -> bool) -> &str {
    let mut rest = line;
    while !fits(rest) {
        let Some((_, after)) = rest.split_once(" · ") else { return "" };
        rest = after;
    }
    rest
}

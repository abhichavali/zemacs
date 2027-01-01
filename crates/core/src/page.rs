//! A whole page written in one go: text, faces, icons, and what each line *is*.
//!
//! A mode that draws a page (dired's listing, a panel, a results list) used to
//! write its text and then make an overlay per coloured run of it, each one a
//! crossing from Lisp and a lock taken. That is fine for thirty lines and is
//! not for a directory of five thousand. So a page arrives whole: rows of
//! cells, each a piece of text and how it looks. It lands under one lock, so no
//! frame can show half of it.
//!
//! **A row has a key**, an integer that is the mode's own name for what the line
//! shows. It is what makes a page more than coloured text: `(row-key)` says what
//! the cursor is on without anyone parsing the line back, and a redraw keeps the
//! cursor on the same *thing*, wherever a sort or a new file has moved it.
//!
//! A cell that only names a face becomes a highlight span, which costs three
//! words. Anything more is an overlay, as it would be if a config had made one.
//!
//! **A page may also be a sheet**, which is what makes a list of commits look
//! like an application's and not like a listing. It is one as soon as any of its
//! rows says something about itself in a [`RowLook`]: how tall it is, how much air
//! it has, which card it is a part of. The text, the keys and every motion stay
//! what they were. What changes is who draws it (`crates/render/src/page.rs`) and
//! what a *row* of the view is: a pixel, because the lines of a sheet are not all
//! as tall as each other. See [`Buffer::is_sheet`] and [`unit`].

use super::*;
use std::sync::Arc;

/// One line of a page.
#[derive(Clone, Debug, Default)]
pub struct PageRow {
    /// What the line is about, in the mode's own numbering. 0 is nothing: a
    /// heading, a blank, a rule. A negative one is somewhere to be that is not
    /// one of the things the page lists, as dired's `..` is, so a page opens
    /// there only when it lists nothing.
    pub key: i64,
    pub cells: Vec<PageCell>,
    /// How the line is drawn. Anything but the default makes the page a sheet.
    pub look: RowLook,
}

/// How a line of a sheet is drawn. Heights are in percent of a line of the text,
/// so that they follow the font, the window's zoom and the look's density, and so
/// that core can count them without asking a font.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowLook {
    /// The height of the row itself: what the highlight covers. 0 is 100.
    pub tall: u16,
    /// Air over it and under it. Above the first line of a card, and under the
    /// last, it is outside of the card.
    pub above: u16,
    pub below: u16,
    /// Lines next to each other with the same number, other than 0, are on one
    /// card: a raised ground, with the look's line round it.
    pub card: u32,
    /// The same of a part of a card, such as a hunk: all of the part the cursor is
    /// in is marked at the card's edge, since that is what a key will act on.
    pub part: u32,
    /// A ground of its own, from edge to edge of the window or of the card: a line
    /// that was added.
    pub ground: Option<HlKind>,
    /// The line's numbers in the file before and after, 0 for none, in a gutter
    /// that is no part of the text. [`RowLook::digits`] is how many digits each of
    /// the two columns has room for, 0 being no column, and a line with digits and
    /// no numbers has the gutter all the same.
    pub numbers: (u32, u32),
    pub digits: (u8, u8),
    /// Columns the row starts in from the left, for something that is in the
    /// thing above it.
    pub inset: u8,
    /// Whether a line too long for the page goes on under itself, which only one
    /// that is all in the coding font can. The others are cut with an ellipsis.
    // ponytail: core counts a wrapped line's rows by its characters, and only the
    // renderer knows how wide a word in the editor's face is. It could measure the
    // words of a page as it measures them for a scene, if a page wants a paragraph.
    pub wrap: bool,
    /// A line over it, in the theme's colour for one.
    pub rule: bool,
    /// On the ground of the bars, as the name over what is on a card.
    pub head: bool,
    /// The colour of the line round the card, said by its rows: a rebase that has
    /// stopped is a box in the theme's warning colour.
    pub tone: Option<HlKind>,
    /// `j` and `k` go past it: a gap, a title, a row of buttons. There is nothing to
    /// do with one, and a highlight that goes out for a key press looks broken.
    pub skip: bool,
}

impl RowLook {
    /// The air above, the row and the air below, in pixels, where a line of the
    /// text is `line_h` high.
    pub fn px(&self, line_h: i32) -> (usize, usize, usize) {
        let of = |pct: u16| (line_h * i32::from(pct) / 100).max(0) as usize;
        (of(self.above), of(if self.tall == 0 { 100 } else { self.tall }).max(1), of(self.below))
    }

    /// Cells its numbers take: each with a blank after it.
    pub fn gutter(&self) -> usize {
        [self.digits.0, self.digits.1].iter().filter(|&&n| n > 0).map(|&n| usize::from(n) + 1).sum()
    }
}

/// How the text of a cell of a sheet is set. On an overlay, as every other look of
/// a run is; a page drawn as text ignores it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CellLook {
    /// Percent of `ui-size`, in the editor's own face; 0 is the coding font, a cell
    /// to a character. What follows it on the line starts where it ends.
    pub ui: u16,
    /// How loud it is, when it has no colour of its own.
    pub ink: Ink,
    pub shape: Shape,
    /// The colour of the shape's ground: the text's own, when there is none.
    pub tint: Option<HlKind>,
    /// Cells it takes whatever it says, so that a column is one. 0 is its own width.
    pub wide: u8,
    /// Where in those it is.
    pub place: Option<Align>,
    /// Against the right edge, and how much it matters: on a page too narrow for
    /// all of a row the cells with the least go first. 0 follows the text.
    pub right: u8,
    /// Which end of it is cut when the row is too long. The cells that say so are
    /// cut before the others, the ones cut at the front first of all.
    pub cut: Option<Trim>,
    /// What a click does: the name of a command, or a form. The pointer is a hand
    /// over it, and neighbours that do the same thing light up as one.
    pub click: Option<Arc<str>>,
}

/// The strengths of words that have no colour of their own. The quiet two are made of
/// the theme's colour for a comment and not of its text and page, so that they have the
/// theme's hue. A page made of boxes has them by the same names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ink {
    #[default]
    Full,
    /// What is said about a name.
    Quiet,
    /// What is only looked for.
    Faint,
}

/// What is drawn behind a cell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shape {
    #[default]
    None,
    /// A solid block of its colour, the letters knocked out of it.
    Chip,
    /// Emacs' `:box', for the mouse: nothing until the pointer is on its row.
    Button,
    /// A line of a graph: `●`, `│`, `╱`, `╲` and `─` as one curve down the rows.
    Graph,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trim {
    /// A directory: its end is the part that says which.
    Front,
    Back,
}

/// One thing said of a [`CellLook`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CellEdit {
    Ui(u16),
    Ink(Ink),
    Shape(Shape),
    Tint(Option<HlKind>),
    Wide(u8),
    Place(Option<Align>),
    Right(u8),
    Cut(Option<Trim>),
    Click(Option<Arc<str>>),
}

impl CellLook {
    pub fn put(&mut self, edit: CellEdit) {
        match edit {
            CellEdit::Ui(n) => self.ui = n,
            CellEdit::Ink(ink) => self.ink = ink,
            CellEdit::Shape(s) => self.shape = s,
            CellEdit::Tint(k) => self.tint = k,
            CellEdit::Wide(n) => self.wide = n,
            CellEdit::Place(a) => self.place = a,
            CellEdit::Right(n) => self.right = n,
            CellEdit::Cut(c) => self.cut = c,
            CellEdit::Click(c) => self.click = c,
        }
    }
}

/// Pixels in a row of a view on `buf`: a line of the text, whose rows are all that
/// high, or one, on a sheet, where a line has as many as it is tall.
pub fn unit(buf: &Buffer, line_h: i32) -> i32 {
    if buf.is_sheet() { 1 } else { line_h.max(1) }
}

/// A piece of a line, and how it looks.
#[derive(Clone, Debug, Default)]
pub struct PageCell {
    pub text: String,
    pub face: Option<HlKind>,
    /// Everything a span cannot say, each as the edit `overlay-put` would have
    /// sent. The handle in it is ignored: the overlay does not exist yet.
    pub looks: Vec<OverlayEdit>,
    /// Where the cursor belongs on this line. The first cell of a row that says
    /// so wins; a row where none does has its first character that is not a blank.
    pub home: bool,
}

/// What a cell of a sheet is, said one after the other:
/// `PageCell::new("da2a7c1").ink(Ink::Faint).right(1)`.
impl PageCell {
    pub fn new(text: impl Into<String>) -> PageCell {
        PageCell { text: text.into(), ..Default::default() }
    }

    fn put(mut self, edit: CellEdit) -> PageCell {
        self.looks.push(OverlayEdit::Cell(0, edit));
        self
    }

    pub fn face(mut self, kind: Option<HlKind>) -> PageCell {
        self.face = kind;
        self
    }

    pub fn bold(mut self) -> PageCell {
        self.looks.push(OverlayEdit::Bold(0, Some(true)));
        self
    }

    /// In the editor's own face, at `pct` percent of `ui-size`.
    pub fn ui(self, pct: u16) -> PageCell {
        self.put(CellEdit::Ui(pct))
    }

    /// As loud as `ink`.
    pub fn ink(self, ink: Ink) -> PageCell {
        self.put(CellEdit::Ink(ink))
    }

    /// As a block, a button, or a line of a graph.
    pub fn shape(self, shape: Shape) -> PageCell {
        self.put(CellEdit::Shape(shape))
    }

    /// `cells` wide whatever it says, starting at the left of that.
    pub fn wide(self, cells: usize) -> PageCell {
        self.put(CellEdit::Wide(cells.min(255) as u8))
    }

    /// In the middle of those cells, or at the right of them.
    pub fn place(self, at: Align) -> PageCell {
        self.put(CellEdit::Place(Some(at)))
    }

    /// Against the right edge, going first of the ones there when `rank` is lowest.
    pub fn right(self, rank: u8) -> PageCell {
        self.put(CellEdit::Right(rank))
    }

    pub fn cut(self, end: Trim) -> PageCell {
        self.put(CellEdit::Cut(Some(end)))
    }

    /// What a click on it does: a command's name, or a form.
    pub fn click(self, what: impl Into<Arc<str>>) -> PageCell {
        self.put(CellEdit::Click(Some(what.into())))
    }

    /// `shown` in place of its text, which stays what is copied and searched.
    pub fn shown(mut self, shown: impl Into<String>) -> PageCell {
        self.looks.push(OverlayEdit::Display(0, Some(shown.into())));
        self
    }

    /// The icon in the file at `path`, when there is one.
    pub fn icon(mut self, path: Option<Arc<str>>) -> PageCell {
        self.looks.extend(path.map(|p| OverlayEdit::Icon(0, Some(p))));
        self
    }

    /// Where the cursor belongs on the line.
    pub fn home(mut self) -> PageCell {
        self.home = true;
        self
    }
}

/// What a page says about one of its lines, kept on the buffer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageLine {
    pub key: i64,
    /// The column [`PageCell::home`] landed on.
    pub home: usize,
    pub look: RowLook,
}

/// Where the cursor goes when a page has been drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageCursor {
    /// On the row it was on, by key; or on the same line, when that is gone.
    #[default]
    Keep,
    /// On the first thing it lists: a page that has just been opened.
    First,
    /// On the row with this key, and on the first when there is none.
    On(i64),
}

impl Buffer {
    /// Whether this is a page whose lines say how they are drawn.
    pub fn is_sheet(&self) -> bool {
        self.sheet
    }

    /// How line `line` of a sheet is drawn, and `None` of every other buffer.
    pub fn row_look(&self, line: usize) -> Option<RowLook> {
        self.sheet.then(|| self.page.get(line).map(|l| l.look).unwrap_or_default())
    }

    /// An edit is about to replace `removed` characters at `start` with `text`.
    ///
    /// What a page says is by line, and this may make lines or take them. The looks
    /// go with their lines, or a list being edited would lose its shape at the first
    /// key; a new line looks like the one it came out of. Of a page that is not a
    /// sheet nothing is kept: what its lines are about is what the text said.
    pub(crate) fn splice_page(&mut self, start: usize, removed: usize, text: &str) {
        if !self.sheet {
            return self.page.clear();
        }
        let first = self.text.char_to_line(start);
        let gone = self.text.char_to_line(start + removed) - first;
        let new = Rope::from_str(text).len_lines() - 1;
        let len = self.page.len();
        let (from, to) = ((first + 1).min(len), (first + 1 + gone).min(len));
        let like = PageLine { key: 0, ..self.page.get(first).copied().unwrap_or_default() };
        self.page.splice(from..to, std::iter::repeat_n(like, new));
    }

    /// The key of line `line` (0-based), or 0 when it has none.
    pub fn row_key(&self, line: usize) -> i64 {
        self.page.get(line).map_or(0, |l| l.key)
    }

    /// The line `key` is on, if it is on this page.
    pub fn row_of(&self, key: i64) -> Option<usize> {
        (key != 0).then(|| self.page.iter().position(|l| l.key == key)).flatten()
    }

    /// The key of the line the character at `at` is on.
    pub fn row_key_at(&self, at: usize) -> i64 {
        self.row_key(self.text.char_to_line(at.min(self.len_chars())))
    }

    /// Every line's key, top to bottom.
    pub fn row_keys(&self) -> impl Iterator<Item = i64> + '_ {
        self.page.iter().map(|l| l.key)
    }

    /// Where on line `line` the cursor belongs, as an offset into the text.
    pub fn row_start(&self, line: usize) -> usize {
        self.line_start(line) + self.page.get(line).map_or(0, |l| l.home)
    }

    /// The place a redraw should put the cursor, given that it was at `old`.
    fn page_target(&self, old: &[PageLine], at: (usize, usize), cursor: PageCursor) -> (usize, usize) {
        let home = |line: usize| (line, self.page.get(line).map_or(0, |l| l.home));
        let first = || {
            let one = |is: fn(i64) -> bool| self.page.iter().position(|l| is(l.key));
            one(|key| key > 0).or_else(|| one(|key| key != 0)).unwrap_or(0)
        };
        match cursor {
            PageCursor::Keep => {}
            PageCursor::First => return home(first()),
            PageCursor::On(key) => return home(self.row_of(key).unwrap_or_else(first)),
        }
        let was = old.get(at.0).copied().unwrap_or_default();
        if let Some(line) = self.row_of(was.key) {
            // Along the line only when somebody had moved along it.
            return if at.1 == was.home { home(line) } else { (line, at.1) };
        }
        let last = self.page.len().saturating_sub(1);
        if was.key == 0 {
            return (at.0.min(last), at.1);
        }
        // What it was on has gone. The next thing down is now on that line,
        // which is where a deleted file leaves you; past the end, the last one.
        let line = (at.0.min(last)..=last)
            .chain((0..at.0.min(last)).rev())
            .find(|&l| self.row_key(l) != 0) // of a page that may have no lines
            .unwrap_or_else(|| at.0.min(last));
        home(line)
    }
}

impl Editor {
    /// Draw the text of buffer `id` as a sheet and leave it what it is: a message
    /// being written, a list being edited. `rows` say of its lines what
    /// [`Editor::draw_page`] would be told, each with the line's own text cut into
    /// cells; one whose cells are not the line's text gives it its height and its
    /// card and nothing else. What was laid over it the last time is taken off.
    pub fn dress_page(&mut self, id: BufferId, mut rows: Vec<PageRow>) -> bool {
        crate::page_style::settle(&mut rows);
        let mut next = self.next_overlay_id;
        let Some(buf) = self.buffer_by_id_mut(id) else { return false };
        for old in std::mem::take(&mut buf.dressing) {
            buf.overlays.edit(OverlayEdit::Delete(old));
        }
        buf.page.clear();
        for (line, row) in rows.into_iter().take(buf.len_lines()).enumerate() {
            let mut at = buf.line_start(line);
            let said: String = row.cells.iter().map(|c| c.text.as_str()).collect();
            let cells = if said == buf.slice_string(at, at + buf.line_len(line)) { row.cells } else { Vec::new() };
            let mut home = 0;
            for mut cell in cells {
                let end = at + cell.text.chars().count();
                if cell.home {
                    home = at - buf.line_start(line);
                }
                cell.looks.extend(cell.face.map(|kind| OverlayEdit::Face(0, Some(kind))));
                if at < end && !cell.looks.is_empty() {
                    buf.overlays.add_with(next, at, end, |o| cell.looks.into_iter().for_each(|look| o.put(look)));
                    buf.dressing.push(next);
                    next += 1;
                }
                at = end;
            }
            buf.page.push(PageLine { key: row.key, home, look: row.look });
        }
        buf.sheet = buf.page.iter().any(|l| l.look != RowLook::default());
        self.next_overlay_id = next;
        self.touch();
        true
    }

    /// Replace everything in buffer `id` with `rows`. `false`, and nothing
    /// done, when there is no such buffer or it holds a file: a page is
    /// something a mode can draw again, and a file is not.
    pub fn draw_page(&mut self, id: BufferId, mut rows: Vec<PageRow>, cursor: PageCursor) -> bool {
        crate::page_style::settle(&mut rows);
        let mut next = self.next_overlay_id;
        let Some(buf) = self.buffer_by_id_mut(id) else {
            return false;
        };
        if !buf.kind.is_generated() && buf.path.is_some() {
            return false;
        }

        let generated = buf.kind.is_generated();
        let mut text = String::new();
        let mut page = Vec::with_capacity(rows.len());
        let mut spans: Vec<Span> = Vec::new();
        let mut looks: Vec<(usize, usize, PageCell)> = Vec::new();
        // In characters, which is what every offset here is; `text.len()` is not.
        let mut at = 0;
        for (n, row) in rows.into_iter().enumerate() {
            if n > 0 {
                text.push('\n');
                at += 1;
            }
            let (start, mut home) = (at, None);
            for mut cell in row.cells {
                let cell_at = at;
                for c in cell.text.chars() {
                    // A page has one line per row or its keys are lies, and a
                    // file name may hold a newline: the control characters, and
                    // the two others the rope breaks a line at.
                    let breaks = matches!(c, '\u{2028}' | '\u{2029}');
                    text.push(if breaks || c.is_control() && c != '\t' { '\u{fffd}' } else { c });
                    at += 1;
                }
                if cell.home && home.is_none() {
                    home = Some(cell_at - start);
                }
                if cell_at == at {
                    continue;
                }
                match cell.face {
                    Some(kind) if generated => spans.push(Span { start: cell_at, end: at, kind }),
                    // In a buffer that is highlighted, the highlighter's spans
                    // replace any put there; an overlay stays.
                    face => cell.looks.extend(face.map(|kind| OverlayEdit::Face(0, Some(kind)))),
                }
                if !cell.looks.is_empty() {
                    cell.text = String::new();
                    looks.push((cell_at, at, cell));
                }
            }
            page.push(PageLine { key: row.key, home: home.unwrap_or(usize::MAX), look: row.look });
        }

        let old = std::mem::take(&mut buf.page);
        let place = |b: &Buffer, at: usize| {
            let line = b.text.char_to_line(at.min(b.len_chars()));
            (line, at.min(b.len_chars()) - b.line_start(line))
        };
        let was = place(buf, buf.cursor);
        // The other end of a selection is an offset too, and would name other rows.
        let anchor = self.visual_anchor.filter(|_| id == self.buffer.id);
        let anchor = anchor.and_then(|at| Some(place(self.buffer_by_id(id)?, at)));
        // The windows without the keyboard keep a cursor of their own, and it is
        // an offset into text that is about to be replaced.
        let parked: Vec<(usize, usize, (usize, usize))> = self
            .frames
            .iter()
            .enumerate()
            .flat_map(|(f, frame)| frame.windows.iter().enumerate().map(move |(w, win)| (f, w, win)))
            .filter(|(.., win)| win.buffer == id)
            .map(|(f, w, win)| (f, w, win.cursor))
            .collect::<Vec<_>>()
            .into_iter()
            .filter_map(|(f, w, at)| self.buffer_by_id(id).map(|b| (f, w, place(b, at))))
            .collect();

        let buf = self.buffer_by_id_mut(id).expect("found above");
        // Text that has not changed is not replaced: a mark set or a colour
        // changed is not a new document to anything that follows one.
        let same = buf.text == text.as_str();
        if same {
            buf.overlays.clear();
        } else {
            buf.adopt(&text);
        }
        for (line, l) in page.iter_mut().enumerate() {
            if l.home == usize::MAX {
                let start = buf.line_start(line);
                let all = buf.slice_string(start, start + buf.line_len(line));
                l.home = all.chars().position(|c| c != ' ').unwrap_or(0);
            }
        }
        buf.sheet = page.iter().any(|l| l.look != RowLook::default());
        buf.page = page;
        buf.highlights = spans;
        for (start, end, cell) in looks {
            buf.overlays.add_with(next, start, end, |o| {
                for look in cell.looks {
                    o.put(look);
                }
            });
            next += 1;
        }
        let offset = |b: &Buffer, (line, col): (usize, usize)| {
            let line = line.min(b.len_lines().saturating_sub(1));
            b.line_start(line) + col.min(b.line_len(line).saturating_sub(1))
        };
        let to = buf.page_target(&old, was, cursor);
        buf.cursor = offset(buf, to);
        let windows: Vec<(usize, usize, usize)> = parked
            .into_iter()
            .map(|(f, w, at)| (f, w, offset(buf, buf.page_target(&old, at, cursor))))
            .collect();
        let anchor = anchor.map(|at| offset(buf, buf.page_target(&old, at, cursor)));
        let dropped = buf.overlays.take_dropped();

        self.next_overlay_id = next;
        if anchor.is_some() {
            self.visual_anchor = anchor;
        }
        for (f, w, at) in windows {
            self.frames[f].windows[w].cursor = at;
        }
        if dropped {
            self.prune_images();
        }
        if id == self.listing.buffer {
            // Said once: the next drawing of it keeps the cursor where it is.
            self.listing.cursor = PageCursor::Keep;
            self.listing.drawn = true;
        }
        if id == self.buffer.id {
            // The same rows above the cursor as before, so a file appearing at
            // the top of a listing does not make the rest of it jump.
            if cursor != PageCursor::Keep {
                self.view.show_from(0);
            } else if to.0 != was.0 && self.view.scroll > 0 {
                let scroll = (self.view.scroll + to.0).saturating_sub(was.0);
                self.view.show_from(scroll);
            }
            self.clamp_cursor();
            self.ensure_cursor_visible();
        }
        self.revision += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(key: i64, name: &str) -> PageRow {
        PageRow {
            key,
            cells: vec![
                PageCell { text: "  ".into(), ..Default::default() },
                PageCell { text: name.into(), face: Some(HlKind::Type), home: true, ..Default::default() },
            ],
            ..Default::default()
        }
    }

    fn listing(names: &[(i64, &str)]) -> Vec<PageRow> {
        let head = PageRow { cells: vec![PageCell { text: "a heading".into(), ..Default::default() }], ..Default::default() };
        std::iter::once(head).chain(names.iter().map(|&(k, n)| row(k, n))).collect()
    }

    fn page(names: &[(i64, &str)]) -> Editor {
        let mut ed = Editor::new();
        ed.show_named(BufferKind::Dired, Some("/tmp"), "");
        assert!(ed.draw_page(ed.buffer.id, listing(names), PageCursor::First));
        ed
    }

    fn on(ed: &Editor) -> (i64, usize) {
        let (line, col) = ed.buffer.cursor_line_col();
        (ed.buffer.row_key(line), col)
    }

    #[test]
    fn a_page_opens_on_its_first_row_at_the_name() {
        let ed = page(&[(7, "alpha"), (8, "beta")]);
        assert_eq!(ed.buffer.text.to_string(), "a heading\n  alpha\n  beta");
        assert_eq!(on(&ed), (7, 2));
        assert_eq!(ed.buffer.highlights.len(), 2);
        assert_eq!((ed.buffer.highlights[0].start, ed.buffer.highlights[0].end), (12, 17));
    }

    #[test]
    fn a_redraw_keeps_the_cursor_on_the_same_thing_wherever_it_went() {
        let mut ed = page(&[(7, "alpha"), (8, "beta")]);
        ed.draw_page(ed.buffer.id, listing(&[(9, "aaa"), (8, "beta"), (7, "alpha")]), PageCursor::Keep);
        assert_eq!(on(&ed), (7, 2));
        // Moved along the line by hand: that is kept as well.
        ed.apply(EditorCommand::MoveTo(ed.buffer.cursor + 2));
        ed.draw_page(ed.buffer.id, listing(&[(7, "alpha"), (8, "beta")]), PageCursor::Keep);
        assert_eq!(on(&ed), (7, 4));
    }

    /// What is discarded is what was selected, when a file turns up above it meanwhile.
    #[test]
    fn a_redraw_keeps_both_ends_of_a_selection_on_what_they_were_on() {
        let mut ed = page(&[(2, "two"), (3, "three"), (4, "four"), (5, "five")]);
        ed.mode = crate::Mode::Normal;
        press(&mut ed, "jVj");
        let chosen = |ed: &Editor| {
            let (from, to) = ed.selection_ranges()[0];
            let line = |at: usize| ed.buffer.text.char_to_line(at);
            (line(from)..=line(to - 1)).map(|l| ed.buffer.row_key(l)).collect::<Vec<_>>()
        };
        assert_eq!(chosen(&ed), [3, 4]);
        ed.draw_page(ed.buffer.id, listing(&[(1, "one"), (2, "two"), (3, "three"), (4, "four"), (5, "five")]), PageCursor::Keep);
        assert_eq!(chosen(&ed), [3, 4]);
    }

    /// Dired's `..` is above the files and is not where a listing opens.
    #[test]
    fn a_row_with_a_negative_key_is_where_a_page_opens_only_when_it_is_alone() {
        let mut ed = page(&[(-3, ".."), (7, "alpha"), (8, "beta")]);
        assert_eq!(on(&ed), (7, 2));
        // One asked for that is not there is the same question.
        ed.draw_page(ed.buffer.id, listing(&[(-3, ".."), (8, "beta")]), PageCursor::On(7));
        assert_eq!(on(&ed), (8, 2));
        // Moved onto by hand, it is kept like any other.
        ed.apply(EditorCommand::MoveTo(ed.buffer.row_start(1)));
        ed.draw_page(ed.buffer.id, listing(&[(-3, ".."), (6, "aaa"), (8, "beta")]), PageCursor::Keep);
        assert_eq!(on(&ed), (-3, 2));
        assert_eq!(on(&page(&[(-3, "..")])), (-3, 2));
    }

    /// Lisp may answer no rows at all, with the cursor on one of the old ones.
    #[test]
    fn a_page_of_nothing_is_a_page() {
        for cursor in [PageCursor::Keep, PageCursor::First, PageCursor::On(8)] {
            let mut ed = page(&[(7, "alpha"), (8, "beta")]);
            assert!(ed.draw_page(ed.buffer.id, Vec::new(), cursor));
            assert_eq!((ed.buffer.text.to_string().as_str(), on(&ed)), ("", (0, 0)));
        }
    }

    /// Every way there is to break a line, in a name: a row is one line, or the
    /// keys below it mean the wrong files.
    #[test]
    fn a_name_cannot_break_its_row() {
        for c in ['\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}'] {
            let ed = page(&[(7, &format!("al{c}pha")), (8, "beta")]);
            assert_eq!(ed.buffer.len_lines(), 3, "{c:?}");
            assert_eq!(ed.buffer.row_key_at(ed.buffer.len_chars()), 8, "{c:?}");
        }
    }

    #[test]
    fn a_row_that_goes_leaves_the_cursor_on_the_next_one() {
        let mut ed = page(&[(7, "alpha"), (8, "beta"), (9, "gamma")]);
        ed.draw_page(ed.buffer.id, listing(&[(8, "beta"), (9, "gamma")]), PageCursor::Keep);
        assert_eq!(on(&ed), (8, 2));
        // The last one going leaves the one above it, not a line off the end.
        ed.draw_page(ed.buffer.id, listing(&[(9, "gamma")]), PageCursor::Keep);
        ed.draw_page(ed.buffer.id, listing(&[(3, "x"), (9, "gamma")]), PageCursor::Keep);
        ed.draw_page(ed.buffer.id, listing(&[(3, "x")]), PageCursor::Keep);
        assert_eq!(on(&ed), (3, 2));
    }

    #[test]
    fn a_newline_in_a_name_cannot_make_two_rows() {
        let ed = page(&[(7, "two\nlines"), (8, "beta")]);
        assert_eq!(ed.buffer.len_lines(), 3);
        assert_eq!(ed.buffer.row_of(8), Some(2));
    }

    #[test]
    fn a_page_drawn_behind_another_buffer_stays_there() {
        let mut ed = page(&[(7, "alpha")]);
        let listing_id = ed.buffer.id;
        ed.apply(EditorCommand::CreateBuffer("*notes*".into()));
        assert!(ed.draw_page(listing_id, listing(&[(7, "alpha"), (8, "beta")]), PageCursor::Keep));
        assert_eq!(ed.buffer.name(), "*notes*");
        assert_eq!(ed.buffer_by_id(listing_id).unwrap().row_of(8), Some(2));
    }

    #[test]
    fn a_file_is_never_drawn_over() {
        let mut ed = Editor::new();
        ed.load("precious", Some("/tmp/precious.txt".into()), None);
        assert!(!ed.draw_page(ed.buffer.id, listing(&[(1, "x")]), PageCursor::First));
        assert_eq!(ed.buffer.text.to_string(), "precious");
    }

    #[test]
    fn a_cell_with_more_than_a_face_is_an_overlay() {
        let mut ed = page(&[]);
        let icon = PageCell {
            text: "  ".into(),
            looks: vec![OverlayEdit::Icon(0, Some("/x/folder.svg".into()))],
            ..Default::default()
        };
        ed.draw_page(ed.buffer.id, vec![PageRow { key: 1, cells: vec![icon], ..Default::default() }], PageCursor::First);
        assert_eq!(ed.buffer.overlays().len(), 1);
        assert_eq!(ed.buffer.overlays()[0].icon.as_deref(), Some("/x/folder.svg"));
        // Drawn again, it is one overlay and not two.
        ed.draw_page(ed.buffer.id, vec![row(1, "plain")], PageCursor::Keep);
        assert!(ed.buffer.overlays().is_empty());
    }

    // --- sheets -----------------------------------------------------------

    /// A title nobody goes to, and under it `n` rows two lines high with a gap after
    /// every fifth, in a pane four hundred pixels high whose lines are twenty.
    fn sheet(n: i64) -> Editor {
        let mut ed = Editor::new();
        ed.show_named(BufferKind::Dired, Some("/tmp"), "");
        ed.mode = crate::Mode::Normal;
        let gap = |tall| PageRow { look: RowLook { tall, skip: true, ..Default::default() }, cells: vec![PageCell::new("--")], key: 0 };
        let mut rows = vec![gap(300)];
        for key in 1..=n {
            let look = RowLook { tall: 200, ..Default::default() };
            rows.push(PageRow { key, look, cells: vec![PageCell::new("  "), PageCell::new(format!("row {key}")).ui(100)] });
            if key % 5 == 0 {
                rows.push(gap(50));
            }
        }
        ed.draw_page(ed.buffer.id, rows, PageCursor::First);
        ed.view.pane = crate::rows::Pane { rows: 400, text_w: 400, cell_w: 10, line_h: 20, row_h: 1, ascent: 15 };
        ed.ensure_cursor_visible();
        ed
    }

    fn press(ed: &mut Editor, keys: &str) {
        for c in keys.chars() {
            for cmd in ed.handle_key(crate::Key::Char(c)) {
                ed.apply(cmd);
            }
        }
    }

    #[test]
    fn a_motion_goes_from_thing_to_thing_past_what_is_between_them() {
        let mut ed = sheet(12);
        assert_eq!(on(&ed), (1, 2));
        press(&mut ed, "4j");
        assert_eq!(on(&ed), (5, 2));
        press(&mut ed, "j");
        assert_eq!(on(&ed), (6, 2), "the gap is not a place to be");
        press(&mut ed, "k");
        assert_eq!(on(&ed), (5, 2));
        // Along the line it is a text like any other, and that is kept.
        press(&mut ed, "llj");
        assert_eq!(on(&ed), (6, 4));
        press(&mut ed, "G");
        assert_eq!(on(&ed).0, 12);
        press(&mut ed, "gg");
        assert_eq!(on(&ed), (1, 2), "and the title is not where a page starts");
        press(&mut ed, "k");
        assert_eq!(on(&ed).0, 1);
    }

    /// Core and the renderer count the same pixels, or the cursor is off the page.
    #[test]
    fn a_sheet_scrolls_by_how_high_its_rows_are() {
        let mut ed = sheet(40);
        assert_eq!((ed.view.scroll, ed.view.scroll_row), (0, 0), "a page opens with its title over it");
        // 60 of the title and eight rows of 40: 380 of 400 pixels.
        press(&mut ed, "6j");
        assert_eq!(on(&ed).0, 7);
        assert_eq!((ed.view.scroll, ed.view.scroll_row), (0, 0));
        press(&mut ed, "20j");
        let (line, first, last) = ed.cursor_rows();
        assert_eq!(last - first + 1, 40, "a row is as many rows as it is pixels");
        let (top, bottom) = (ed.top(), ed.rows_fwd(ed.top().0, ed.top().1, 399));
        assert!((line, first) >= top && (line, last) <= bottom, "{top:?} {first} {last} {bottom:?}");
        press(&mut ed, "gg");
        assert_eq!((ed.view.scroll, ed.view.scroll_row), (0, 0), "all the way, and not to the first row");
    }

    /// How high a line of code is on a sheet is told without laying it out when it
    /// can be, and the short way has to say what the long one does.
    #[test]
    fn a_line_that_goes_on_under_itself_is_as_high_counted_as_laid_out() {
        let mut ed = Editor::new();
        let long = |n: usize| "word ".repeat(n);
        let mut cells: Vec<PageCell> = (0..40).map(|n| PageCell::new(long(n))).collect();
        cells.extend((0..20).map(|n| PageCell::new(format!("\tif\t{}", "x".repeat(4 * n)))));
        cells.extend((10..50).map(|n| PageCell::new("字".repeat(n))));
        cells.push(PageCell::new("short").shown(long(40)));
        let wraps = RowLook { wrap: true, ..Default::default() };
        let rows: Vec<PageRow> = cells.into_iter().map(|c| PageRow { key: 1, look: wraps, cells: vec![c] }).collect();
        let many = rows.len();
        ed.draw_page(ed.buffer.id, rows, PageCursor::Keep);
        let buf = &ed.buffer;
        let m = crate::rows::Metrics { editor: &ed, cell_w: 10, line_h: 20, ascent: 15 };
        let counted: Vec<usize> = (0..many).map(|l| crate::rows::line_rows(m, buf, l, 600, false, 4)).collect();
        let laid = |l| crate::rows::lay_out(m, buf, l, 600, false, 4).unwrap().rows();
        assert_eq!(counted, (0..many).map(laid).collect::<Vec<_>>());
        assert!(counted.contains(&20) && counted.iter().any(|&h| h > 40), "{counted:?}");
    }

    #[test]
    fn a_text_is_dressed_and_stays_somebodys_own() {
        let mut ed = Editor::new();
        ed.load("pick a\npick b\n# note", None, None);
        let id = ed.buffer.id;
        let rows = || {
            let step = |t: &str| PageRow {
                key: 1,
                look: RowLook { tall: 140, ..Default::default() },
                cells: vec![PageCell::new("pick").ink(Ink::Quiet), PageCell::new(t)],
            };
            // The last is not what its line says, and so is given its height alone.
            vec![step(" a"), step(" b"), step(" c")]
        };
        assert!(ed.dress_page(id, rows()));
        assert_eq!(ed.buffer.overlays().len(), 2);
        assert!(ed.dress_page(id, rows()));
        assert_eq!(ed.buffer.overlays().len(), 2, "what was laid over it before is taken off");
        assert_eq!(ed.buffer.text.to_string(), "pick a\npick b\n# note");
        assert!(ed.buffer.is_sheet());

        // A line more keeps every other as it was.
        ed.apply(EditorCommand::MoveTo(6));
        ed.apply(EditorCommand::InsertText("\nexec make".into()));
        let tall = |ed: &Editor| (0..4).map(|l| ed.buffer.row_look(l).unwrap().tall).collect::<Vec<_>>();
        assert_eq!(tall(&ed), [140; 4]);
        // The column is kept past a shorter line, as in any text.
        ed.mode = crate::Mode::Normal;
        ed.apply(EditorCommand::MoveTo(0));
        ed.apply(EditorCommand::InsertText("abcdefgh\n\nabcdefgh\n".into()));
        ed.apply(EditorCommand::MoveTo(5));
        press(&mut ed, "jj");
        assert_eq!(ed.buffer.cursor_line_col(), (2, 5));
        assert!(ed.dress_page(id, Vec::new()));
        assert!(!ed.buffer.is_sheet() && ed.buffer.overlays().is_empty(), "undressed, it is a text");
    }
}

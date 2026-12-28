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

use super::*;

/// One line of a page.
#[derive(Clone, Debug, Default)]
pub struct PageRow {
    /// What the line is about, in the mode's own numbering. 0 is nothing: a
    /// heading, a blank, a rule. A negative one is somewhere to be that is not
    /// one of the things the page lists, as dired's `..` is, so a page opens
    /// there only when it lists nothing.
    pub key: i64,
    pub cells: Vec<PageCell>,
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

/// What a page says about one of its lines, kept on the buffer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageLine {
    pub key: i64,
    /// The column [`PageCell::home`] landed on.
    pub home: usize,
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
    /// Replace everything in buffer `id` with `rows`. `false`, and nothing
    /// done, when there is no such buffer or it holds a file: a page is
    /// something a mode can draw again, and a file is not.
    pub fn draw_page(&mut self, id: BufferId, rows: Vec<PageRow>, cursor: PageCursor) -> bool {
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
            page.push(PageLine { key: row.key, home: home.unwrap_or(usize::MAX) });
        }

        let old = std::mem::take(&mut buf.page);
        let place = |b: &Buffer, at: usize| {
            let line = b.text.char_to_line(at.min(b.len_chars()));
            (line, at.min(b.len_chars()) - b.line_start(line))
        };
        let was = place(buf, buf.cursor);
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
        let dropped = buf.overlays.take_dropped();

        self.next_overlay_id = next;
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
        }
    }

    fn listing(names: &[(i64, &str)]) -> Vec<PageRow> {
        let head = PageRow { key: 0, cells: vec![PageCell { text: "a heading".into(), ..Default::default() }] };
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
        ed.draw_page(ed.buffer.id, vec![PageRow { key: 1, cells: vec![icon] }], PageCursor::First);
        assert_eq!(ed.buffer.overlays().len(), 1);
        assert_eq!(ed.buffer.overlays()[0].icon.as_deref(), Some("/x/folder.svg"));
        // Drawn again, it is one overlay and not two.
        ed.draw_page(ed.buffer.id, vec![row(1, "plain")], PageCursor::Keep);
        assert!(ed.buffer.overlays().is_empty());
    }
}

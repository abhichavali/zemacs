//! Making a buffer read what a formatter, or a server's fix, says it should.
//!
//! Such an answer is a whole file and most of it is the file there was. Put in as
//! one piece it drops every mark, fold and overlay in between, and has nothing to
//! say about where the cursor was; so it is compared with what there is, line by
//! line and then word by word inside the lines that differ, and only what differs
//! is edited. The cursor, the marks and the errors under the text are then moved by
//! the edits like by any others, and the view with them.

use super::*;

/// Past this many differences in a row the rest is replaced as one piece. The
/// comparison costs the square of it; a file that has nothing in common with what
/// it was is not worth more.
const MOST: usize = 1_000;

/// One piece to replace: `[a, b)` of the old sequence by `[c, d)` of the new.
type Hunk = (usize, usize, usize, usize);

/// What turns `old` into `new`, as hunks in order: Myers' algorithm, the shortest
/// script there is.
fn diff<T: PartialEq>(old: &[T], new: &[T]) -> Vec<Hunk> {
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let tail = (old[head..].iter().rev()).zip(new[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (a, b) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
    if a.is_empty() && b.is_empty() {
        return Vec::new();
    }
    let whole = vec![(head, head + a.len(), head, head + b.len())];
    if a.is_empty() || b.is_empty() {
        return whole;
    }
    let (n, m) = (a.len() as isize, b.len() as isize);
    // `v[k]` is how far along the old side the furthest path on diagonal `k` has
    // got; one row is kept for each length, to walk back along.
    let mut rows: Vec<Vec<isize>> = vec![vec![0]];
    let at = |row: &[isize], d: isize, k: isize| match k.abs() <= d && (k + d) % 2 == 0 {
        true => row[((k + d) / 2) as usize],
        false => -1,
    };
    // The furthest one more step reaches on diagonal `k`, and whether the step was
    // one down the new side. A step over either edge is none.
    let step = |before: &[isize], d: isize, k: isize| {
        let down = Some(at(before, d - 1, k + 1)).filter(|&x| x >= 0 && x - k <= m);
        let right = Some(at(before, d - 1, k - 1)).filter(|&x| x >= 0 && x < n).map(|x| x + 1);
        match down >= right {
            true => (down, true),
            false => (right, false),
        }
    };
    let slide = |mut x: isize, k: isize| {
        while x < n && x - k < m && a[x as usize] == b[(x - k) as usize] {
            x += 1;
        }
        x
    };
    rows[0][0] = slide(0, 0);
    let mut d = 0;
    let end = 'found: loop {
        if at(&rows[d as usize], d, n - m) >= n {
            break 'found d;
        }
        d += 1;
        if d as usize > MOST {
            return whole;
        }
        let before = &rows[d as usize - 1];
        let row = (0..=d)
            .map(|i| {
                let k = 2 * i - d;
                step(before, d, k).0.map_or(-1, |x| slide(x, k))
            })
            .collect();
        rows.push(row);
    };
    // Back along the path: each step is one element in or out.
    let (mut x, mut y) = (n, m);
    let mut out: Vec<Hunk> = Vec::new();
    for d in (1..=end).rev() {
        let before = &rows[d as usize - 1];
        let k = x - y;
        let (sx, was_down) = step(before, d, k);
        let sx = sx.expect("the path came this way");
        // From (px, py) one step to (sx, sy), and then a run of the same.
        let sy = sx - k;
        let (px, py) = if was_down { (sx, sy - 1) } else { (sx - 1, sy) };
        let hunk = |x: isize| head + x as usize;
        match out.last_mut() {
            Some(last) if (last.0, last.2) == (hunk(sx), hunk(sy)) => (last.0, last.2) = (hunk(px), hunk(py)),
            _ => out.push((hunk(px), hunk(sx), hunk(py), hunk(sy))),
        }
        (x, y) = (px, py);
    }
    out.reverse();
    out
}

/// Words, runs of blanks, and everything else a character at a time.
fn tokens(text: &str) -> Vec<&str> {
    let class = |c: char| match c {
        c if c.is_alphanumeric() || c == '_' => 1,
        ' ' | '\t' => 2,
        _ => 0,
    };
    let mut out = Vec::new();
    let mut from = 0;
    let mut last = 0;
    for (i, c) in text.char_indices() {
        let is = class(c);
        if i > from && (is == 0 || is != last) {
            out.push(&text[from..i]);
            from = i;
        }
        last = is;
    }
    if from < text.len() {
        out.push(&text[from..]);
    }
    out
}

/// The edits that turn `old` into `new`: `(start, removed, text)` in characters of
/// `old`, in order and apart from each other.
fn edits<'t>(old: &'t str, new: &'t str) -> Vec<(usize, usize, String)> {
    let (a, b): (Vec<&str>, Vec<&str>) =
        (old.split_inclusive('\n').collect(), new.split_inclusive('\n').collect());
    let chars = |s: &[&str]| s.iter().map(|t| t.chars().count()).sum::<usize>();
    let mut out = Vec::new();
    let (mut line, mut at) = (0, 0);
    for (from, to, c, d) in diff(&a, &b) {
        at += chars(&a[line..from]);
        let (was, is) = (a[from..to].concat(), b[c..d].concat());
        let (was, is) = (tokens(&was), tokens(&is));
        let (mut token, mut place) = (0, at);
        for (from, to, c, d) in diff(&was, &is) {
            place += chars(&was[token..from]);
            let removed = chars(&was[from..to]);
            out.push((place, removed, is[c..d].concat()));
            (token, place) = (to, place + removed);
        }
        at += chars(&a[from..to]);
        line = to;
    }
    out
}

impl Editor {
    /// Make buffer `id` read `text`, in as many small edits as that takes and one
    /// undo. Refused when the buffer has moved on from `version`, or may not be
    /// edited. The cursor stays on what it was on and that stays where it was on
    /// the screen.
    pub fn rewrite_buffer(&mut self, id: BufferId, version: u64, text: &str) -> bool {
        let Some(buf) = self.buffer_by_id_mut(id) else { return false };
        if buf.read_only() != ReadOnly::No || buf.change_count() != version {
            return false;
        }
        let edits = edits(&buf.slice_string(0, buf.len_chars()), text);
        if edits.is_empty() {
            return true;
        }
        Self::checkpoint_buffer(buf);
        self.edit_around_point(id, &edits);
        true
    }

    /// Put `text` in place of `[start, end)` of the live buffer without the cursor
    /// having gone there: the import that comes with a name being typed further down.
    /// Part of the undo that typing is in.
    pub(crate) fn edit_elsewhere(&mut self, start: usize, end: usize, text: String) {
        let n = self.buffer.len_chars();
        if start <= end && end <= n && self.buffer.read_only() == ReadOnly::No {
            self.edit_around_point(self.buffer.id, &[(start, end - start, text)]);
        }
    }

    /// Make `edits` to buffer `id`, each about the text as it is before any of them.
    /// Every window's cursor stays on its text, and this one's where it is on screen.
    fn edit_around_point(&mut self, id: BufferId, edits: &[(usize, usize, String)]) {
        let live = id == self.buffer.id;
        let Some(buf) = self.buffer_by_id_mut(id) else { return };
        let line = buf.line_of(buf.cursor);
        let moved = |mut at: usize| {
            for (start, removed, text) in edits.iter().rev() {
                at = match at {
                    _ if at < *start => at,
                    _ if at < start + removed => start + (at - start).min(text.chars().count()),
                    _ => at - removed + text.chars().count(),
                };
            }
            at
        };
        for (start, removed, text) in edits.iter().rev() {
            buf.splice(*start, *removed, text);
        }
        buf.cursor = moved(buf.cursor).min(buf.len_chars());
        buf.redo.clear();
        let down = buf.line_of(buf.cursor) as isize - line as isize;
        if buf.overlays.take_dropped() {
            self.prune_images();
        }
        let scrolled = |scroll: usize, by: isize| scroll.saturating_add_signed(by);
        if live {
            self.clamp_cursor();
            if down != 0 {
                let scroll = scrolled(self.view.scroll, down);
                self.view.show_from(scroll);
            }
            self.ensure_cursor_visible();
        } else {
            self.pending_highlight.push(id);
        }
        let (focused, current) = (self.focus_frame, self.frame().current);
        for f in 0..self.frames.len() {
            for w in &mut self.frames[f].windows {
                if w.buffer == id && !(f == focused && w.id == current) {
                    w.cursor = moved(w.cursor);
                }
            }
        }
        self.revision += 1;
        self.touch();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn done(old: &str, new: &str) -> Vec<(usize, usize, String)> {
        let edits = edits(old, new);
        let mut text: Vec<char> = old.chars().collect();
        for (start, removed, with) in edits.iter().rev() {
            text.splice(*start..start + removed, with.chars());
        }
        assert_eq!(text.into_iter().collect::<String>(), new, "{old:?} by {edits:?}");
        edits
    }

    #[test]
    fn an_import_goes_in_above_without_moving_what_is_being_typed() {
        let mut ed = Editor::new();
        ed.load("a\nb\n", None, None);
        ed.apply(EditorCommand::SetMode(Mode::Insert));
        ed.apply(EditorCommand::Checkpoint);
        ed.apply(EditorCommand::MoveTo(3));
        ed.apply(EditorCommand::InsertText("xy".into()));
        ed.apply(EditorCommand::EditElsewhere { start: 0, end: 1, text: "import q\nA".into() });
        ed.apply(EditorCommand::InsertText("z".into()));
        assert_eq!(ed.buffer.text.to_string(), "import q\nA\nbxyz\n");
        ed.apply(EditorCommand::Undo);
        assert_eq!(ed.buffer.text.to_string(), "a\nb\n", "one with the typing");
    }

    #[test]
    fn only_what_differs_is_edited() {
        assert_eq!(done("a = 1\nb  =2\nc = 3\n", "a = 1\nb = 2\nc = 3\n"), [(7, 2, " ".into()), (10, 0, " ".into())]);
        assert_eq!(done("é\nb\n", "import x\né\nb\n"), [(0, 0, "import x\n".into())]);
        assert!(done("same", "same").is_empty());
        done("", "a\nb");
        done("a\nb", "");
    }

    #[test]
    fn any_text_is_turned_into_any_other() {
        // A small alphabet, so that there is plenty in common and in many ways.
        let mut seed = 7u32;
        let mut next = |n: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) % n
        };
        for _ in 0..3_000 {
            let mut one = || (0..next(30)).map(|_| ["a", "b", "\n", " ", "é", "("][next(6) as usize]).collect::<String>();
            let (old, new) = (one(), one());
            done(&old, &new);
        }
        let (old, new): (String, String) =
            ((0..3_000).map(|i| format!("{i}\n")).collect(), (0..3_000).map(|i| format!("x{i}\n")).collect());
        done(&old, &new);
    }

    #[test]
    fn a_rewrite_keeps_the_cursor_its_row_and_the_marks_and_is_one_undo() {
        let mut ed = Editor::new();
        let old: String = (0..60).map(|i| format!("f({i},{i})\n")).collect();
        ed.load(&old, None, None);
        let at = |ed: &Editor, needle: &str| ed.buffer.text.to_string().find(needle).unwrap();
        ed.buffer.cursor = at(&ed, "40,40");
        ed.view.viewport_lines = 20;
        ed.view.scroll = 30;
        let mark = at(&ed, "50,50");
        ed.make_overlay_with(mark, mark + 2, |_| {});
        let new = format!("import a\nimport b\n{}", old.replace(',', ", "));
        let (id, version) = (ed.buffer.id, ed.buffer.change_count());
        assert!(!ed.rewrite_buffer(id, version + 1, &new), "not onto a text it was not made for");
        assert!(ed.rewrite_buffer(id, version, &new));
        assert_eq!(ed.buffer.text.to_string(), new);
        assert_eq!(ed.buffer.cursor, at(&ed, "40, 40"));
        assert_eq!(ed.view.scroll, 32);
        let o = ed.buffer.overlays.all().first().expect("the mark is still there");
        assert_eq!(o.start, at(&ed, "50, 50"));
        ed.apply(EditorCommand::Undo);
        assert_eq!(ed.buffer.text.to_string(), old);
    }
}

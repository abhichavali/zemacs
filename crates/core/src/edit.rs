//! How a buffer's text changes. Every edit, undo and redo included, is a
//! `Buffer::splice`, which carries the markers, the overlays, the colours, git's
//! marks and the waiting cursors along and writes the change log (`change.rs`);
//! a buffer given a different document is a `Buffer::adopt`. The undo history is here
//! too, and the edits that name their buffer, because it may not be the live
//! one: a revert, and a range somebody else worked out.

use super::*;

/// One point in the undo history.
pub(crate) struct Snapshot {
    text: Rope,
    pub(crate) cursor: usize,
    /// Where the other cursors were. Written by `Editor::at_each`.
    pub(crate) carets: Vec<usize>,
}

const UNDO_LIMIT: usize = 500;

impl Buffer {
    /// Move one step through history, pushing the current state onto the other
    /// stack. `false` when that stack is empty.
    fn step_history(&mut self, undo: bool) -> bool {
        let (from, to) = if undo {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let Some(snap) = from.pop() else {
            return false;
        };
        to.push(Snapshot {
            text: self.text.clone(),
            cursor: self.cursor,
            carets: self.carets.iter().map(|c| c.at).collect(),
        });
        // **Applied as the edit it is, not as a whole-document swap.** A
        // snapshot is two ropes and no diff, but the diff between them is one
        // scan from each end: everything an undo did is between the first
        // character that differs and the last, because that is what a snapshot
        // of an *edit* differs by.
        //
        // This used to be a `replace_text` — `0..old_len -> 0..new_len`, with
        // the markers and overlays afterwards *clamped* rather than moved. It
        // was honest and it was wrong in a way that only showed up once
        // something hung off an offset. An overlay does not survive being told
        // the whole document changed: it keeps its absolute position, so
        // undoing an edit *above* a LaTeX preview left the preview where it
        // was while the text under it slid — an image over the wrong equation,
        // and the same for every diagnostic mark, fold and org-modern bullet in
        // the file. Splicing runs them through `adjust`, which is the machinery
        // that has always kept them in place across an ordinary edit.
        //
        // Two more things fall out. The change record is now the *range* that
        // changed, so a `u` on a one-character typo is an incremental reparse
        // and one small `didChange` rather than a full pass over the file —
        // which is the ceiling the note that used to be here named. And the
        // clamping is gone, because a splice cannot leave anything outside the
        // document in the first place.
        let (at, removed, inserted) = Self::diff(&self.text, &snap.text);
        let text: String = snap.text.slice(at..at + inserted).chars().collect();
        self.splice(at, removed, &text);
        // Belt and braces: the scan above is arithmetic and the assertion it
        // rests on — that splicing the difference produces the snapshot — is
        // one every reader below depends on.
        debug_assert_eq!(self.text, snap.text, "undo did not restore the snapshot");
        self.cursor = snap.cursor.min(self.text.len_chars());
        // Several cursors made the change, so several come back — unless you
        // have gone down to one since, which was a decision.
        if let Some(one) = self.carets.first().cloned() {
            self.carets.resize(snap.carets.len(), one);
            for (c, at) in self.carets.iter_mut().zip(snap.carets) {
                (c.at, c.anchor) = (at.min(self.text.len_chars()), None);
            }
        }
        self.modified = true;
        true
    }

    /// The smallest splice that turns `old` into `new`: `(start, removed, the
    /// text to put there)`, in **characters**, since that is what `splice`
    /// counts in.
    ///
    /// Not a diff — a diff would find the several edits an agent actually made
    /// and this finds the one span containing all of them. That is the right
    /// trade here: it is two linear walks with no allocation and no table, it is
    /// exact when the change is contiguous (which a formatter's or an agent's
    /// usually is), and when it is not, the cost is overlays inside the span
    /// between the first and last change — never overlays outside it, which is
    /// the property that matters.
    ///
    /// ponytail: no Myers diff. Ceiling: two edits at opposite ends of a file
    /// widen the splice to the whole file and drop the folds in between. The
    /// upgrade path is a real diff behind this same signature, so nothing above
    /// changes.
    fn narrow<'a>(old: &str, new: &'a str) -> (usize, usize, &'a str) {
        let mut pre = 0;
        let mut a = old.chars();
        let mut b = new.chars();
        // Byte offset into `new` of the first differing character, tracked
        // alongside the char count because slicing a `str` needs bytes.
        let mut pre_bytes = 0;
        loop {
            match (a.next(), b.next()) {
                (Some(x), Some(y)) if x == y => {
                    pre += 1;
                    pre_bytes += x.len_utf8();
                }
                _ => break,
            }
        }
        let old_len = old.chars().count();
        let new_len = new.chars().count();
        // Never past the prefix: with `old = "aa"` and `new = "aaa"` the naive
        // suffix walk would claim both `a`s twice over and describe a negative
        // range.
        let room = (old_len - pre).min(new_len - pre);
        let mut suf = 0;
        let mut suf_bytes = 0;
        let mut a = old.chars().rev();
        let mut b = new.chars().rev();
        while suf < room {
            match (a.next(), b.next()) {
                (Some(x), Some(y)) if x == y => {
                    suf += 1;
                    suf_bytes += x.len_utf8();
                }
                _ => break,
            }
        }
        (pre, old_len - pre - suf, &new[pre_bytes..new.len() - suf_bytes])
    }

    /// What one has to be spliced with to become the other: `(at, removed,
    /// inserted)`, all in characters.
    ///
    /// The common prefix and the common suffix, and everything between them.
    /// That is not a general diff and does not try to be — it is exactly what
    /// an *undo* needs, because the two ropes it compares differ by the one
    /// edit that was undone, and a single edit is by construction one
    /// contiguous range. A cleverer diff would find the same range and cost
    /// more to do it.
    ///
    /// Iterators from both ends rather than `Rope::char(i)`: random access into
    /// a rope is logarithmic per character, and a prefix scan over an edit near
    /// the end of a large file would walk most of it that way.
    ///
    /// The two runs are not allowed to overlap, which is the whole of the
    /// correctness argument for `aaa` -> `aa`: the prefix would happily claim
    /// all of `aa` and the suffix would claim it again, and the result would be
    /// a removal of minus one.
    fn diff(old: &Rope, new: &Rope) -> (usize, usize, usize) {
        let (n, m) = (old.len_chars(), new.len_chars());
        let shortest = n.min(m);
        let mut at = 0;
        let (mut a, mut b) = (old.chars(), new.chars());
        while at < shortest && a.next() == b.next() {
            at += 1;
        }
        let mut tail = 0;
        let (mut a, mut b) = (old.chars_at(n), new.chars_at(m));
        while tail < shortest - at && a.prev() == b.prev() {
            tail += 1;
        }
        (at, n - at - tail, m - at - tail)
    }

    /// Replace `removed` characters at `start` with `text` — the only place the
    /// rope is edited, so it is also the only place markers have to be moved.
    ///
    /// Every editing operation is a splice, and funnelling them here rather than
    /// adjusting at each call site is the point: a mutation path that forgets to
    /// adjust is exactly the bug markers exist to prevent, and one that forgets
    /// to *splice* does not compile.
    pub(crate) fn splice(&mut self, start: usize, removed: usize, text: &str) {
        let start = start.min(self.len_chars());
        let removed = removed.min(self.len_chars() - start);
        if removed > 0 {
            self.text.remove(start..start + removed);
        }
        if !text.is_empty() {
            self.text.insert(start, text);
        }
        let inserted = text.chars().count();
        self.markers.adjust(start, removed, inserted);
        self.overlays.adjust(start, removed, inserted);
        self.git.adjust(start, removed, inserted);
        self.adjust_highlights(start, removed, inserted, text);
        self.adjust_defs(start, removed, inserted);
        for c in &mut self.carets {
            c.adjust(start, removed, inserted);
        }
        // Recorded here for exactly the reason the markers are adjusted here:
        // this is the only place the rope moves under an edit, so it is the
        // only place a record can be produced that cannot be forgotten. A
        // no-op splice is still recorded — `(insert "")` moves the revision,
        // and a log that disagreed with the revision counter would be a second
        // thing to reason about.
        self.changes.record(Change {
            start,
            old_end: start + removed,
            new_end: start + inserted,
        });
        self.modified = true;
    }

    /// Carry the colours along with the text, after `[start, start + removed)`
    /// became `text`, `inserted` characters long.
    ///
    /// The parse that says what they are now lands a frame later, or several in
    /// a long file. Until this existed the frame in between coloured the text
    /// with offsets into the text before: every colour after the cursor sat one
    /// character to the left while a letter was typed, and jumped back. Moved,
    /// they are nearly always what the parse then says, so it asks for no second
    /// frame either (`adopt_highlights` in the app).
    ///
    /// What is typed inside a run is in it, and so is a letter typed at the end
    /// of a word, and anything at the end of a comment or a heading, which go on
    /// to the end of their line. That is a guess, and it stands for as long as
    /// the parse takes.
    fn adjust_highlights(&mut self, start: usize, removed: usize, inserted: usize, text: &str) {
        let end = start + removed;
        // Sorted and disjoint, so what the edit moves is one tail, and only the
        // front of that needs any thought. The rest is a run of additions: this
        // is on every keystroke, over every colour after the cursor.
        let first = self.highlights.partition_point(|s| s.end < start);
        let (touched, after) = {
            let moved = &mut self.highlights[first..];
            let n = moved.partition_point(|s| s.start < end);
            moved.split_at_mut(n)
        };
        for s in after {
            s.start = s.start - removed + inserted;
            s.end = s.end - removed + inserted;
        }
        if touched.is_empty() {
            return;
        }
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let same_word = start > 0 && word(self.text.char(start - 1)) && text.chars().all(word);
        let same_line = !text.contains('\n');
        let mut emptied = false;
        for s in touched {
            if s.end == start {
                let to_line_end = matches!(
                    s.kind,
                    HlKind::Comment | HlKind::Heading1 | HlKind::Heading2 | HlKind::Heading3
                );
                if same_word || (same_line && to_line_end) {
                    s.end += inserted;
                }
                continue;
            }
            if s.start >= start {
                s.start = start + inserted;
            }
            s.end = if s.end < end { start } else { s.end - removed + inserted };
            emptied |= s.end <= s.start;
        }
        if emptied {
            self.highlights.retain(|s| s.start < s.end);
        }
    }

    /// Swap the whole text out, recording the whole-document replacement it is.
    ///
    /// Its caller, [`Buffer::adopt`], is not an *edit*: it throws the undo history, the markers and the overlays
    /// away and starts a document over, so there is nothing for `splice` to
    /// adjust and no reason to pay for its rope surgery. The change log has to
    /// hear about it all the same. A reader that missed it would go on
    /// adjusting offsets into a document that is gone, which is worse than
    /// being told to start again.
    fn replace_text(&mut self, text: Rope) {
        self.changes.record(Change {
            start: 0,
            old_end: self.text.len_chars(),
            new_end: text.len_chars(),
        });
        self.text = text;
    }

    /// Take `text` as a **different document**, dropping everything that
    /// described the old one.
    ///
    /// The shared half of the three routes to a buffer holding something else —
    /// `load` reading a file, `create_buffer` making one from Lisp, and
    /// `show_named` re-rendering a generated listing — which had three copies
    /// of this list and were one forgotten `markers.clear()` away from a marker
    /// naming an offset in text that no longer exists. The undo history goes
    /// for the same reason: one `u` must never restore a document you are not
    /// looking at.
    ///
    /// What stays with the caller is what genuinely differs between the three:
    /// where point lands afterwards, and whether a *scene* went with the
    /// document — a page is only stale where a buffer was reused rather than
    /// stacked, so the two callers that reuse one say so themselves.
    pub(crate) fn adopt(&mut self, text: &str) {
        self.replace_text(Rope::from_str(text));
        self.cursor = 0;
        self.carets.clear();
        self.modified = false;
        self.undo.clear();
        self.redo.clear();
        self.markers.clear();
        self.overlays.clear();
        self.git.clear();
        self.highlights.clear();
        self.defs.clear();
        self.problems = (0, 0);
    }

    pub(crate) fn insert_char(&mut self, c: char) {
        self.insert_text(c.encode_utf8(&mut [0; 4]));
    }

    pub(crate) fn insert_text(&mut self, s: &str) {
        let at = self.cursor.min(self.len_chars());
        self.splice(at, 0, s);
        self.cursor = at + s.chars().count();
    }

    pub(crate) fn delete_backward(&mut self) {
        if self.cursor > 0 {
            self.splice(self.cursor - 1, 1, "");
            self.cursor -= 1;
        }
    }

    pub(crate) fn delete_forward(&mut self) {
        let (line, col) = self.cursor_line_col();
        if col < self.line_len(line) {
            self.splice(self.cursor, 1, "");
        }
    }

    /// Put `text` at `at`, leaving point after it — the insert twin of
    /// [`Buffer::delete_range`], and there for the same reason: an edit whose
    /// position is *computed* rather than "wherever the cursor is".
    ///
    /// `o` on a closed fold is the case that needed it. The line it opens after
    /// is the last line the fold hides, and a cursor may not sit on a hidden
    /// line — `clamp_cursor` escapes it back to the fold's head at the end of
    /// every `apply`, so moving there and then inserting put the newline at the
    /// top of the fold instead of below it.
    pub(crate) fn insert_at(&mut self, at: usize, text: &str) {
        let at = at.min(self.len_chars());
        self.splice(at, 0, text);
        self.cursor = (at + text.chars().count()).min(self.len_chars());
    }

    pub(crate) fn delete_range(&mut self, start: usize, end: usize) {
        let n = self.len_chars();
        let (start, end) = (start.min(n), end.min(n));
        if start >= end {
            return;
        }
        self.splice(start, end - start, "");
        self.cursor = start.min(self.len_chars());
    }
}

impl Editor {
    /// One edit to the live document, and the revision it owes.
    ///
    /// The six mutating arms of [`Editor::apply`] each used to bump the counter
    /// for themselves, which is six chances to add a seventh and forget — and a
    /// mutation the revision does not see is a buffer the syntax thread never
    /// re-parses and an `after-change-hook` that never fires. The bump belongs
    /// to *being* an edit, so it is stated where that is decided.
    pub(crate) fn edit(&mut self, f: impl FnOnce(&mut Buffer)) {
        f(&mut self.buffer);
        self.revision += 1;
    }

    /// Replace buffer `id`'s text with `text`, keeping point on the line it was
    /// on. False when nothing has that id.
    ///
    /// This is the revert path for a buffer that is *not* live. `Editor::apply`
    /// only ever touches `self.buffer`, which is exactly why auto-revert watched
    /// one buffer and why that stopped being good enough: a coding agent
    /// rewrites six files in a burst, and finding out about them one buffer
    /// switch at a time is not "quickly".
    ///
    /// It is the `EditorCommand::Revert(BufferId)` the ponytail note in the app
    /// asked for, written as a *method* rather than a variant — it performs no
    /// effect the pure core cannot, so it has no business on the command channel
    /// and no business being a keystroke's worth of latency away.
    ///
    /// Goes through `splice` like every other edit, so markers and overlays into
    /// this buffer are adjusted rather than left naming offsets in text that no
    /// longer exists. Point moves by *line and column*, not by offset: the whole
    /// premise is that the text moved, so an offset would drift by however many
    /// characters were inserted above the cursor, and the line someone was
    /// reading is what they mean by "where I was".
    pub fn revert_buffer(&mut self, id: BufferId, text: &str) -> bool {
        let Some(buffer) = std::iter::once(&mut self.buffer)
            .chain(self.others.iter_mut())
            .find(|b| b.id == id)
        else {
            return false;
        };
        let (line, col) = buffer.cursor_line_col();
        let end = buffer.len_chars();
        // Only what actually *changed*, and this is the whole of why folds
        // survive an agent now.
        //
        // This used to be `splice(0, end, text)` — replace the document with the
        // document. `Overlays::adjust` collapses every overlay an edit swallowed
        // and drops the empty ones, quite rightly, so a whole-buffer splice
        // dropped **all** of them: every fold, every org-modern glyph, every
        // LaTeX preview, on every write by a coding agent. The buffer came back
        // correct and completely unfolded, which is not what "the file changed
        // underneath you" should mean.
        //
        // Trimming the common prefix and suffix costs two walks and turns the
        // usual case — an agent rewriting four lines of a five-hundred-line file
        // — into a four-line splice that the existing adjustment machinery
        // handles correctly and has always handled correctly. Overlays outside
        // the edit are untouched because they are outside the edit. Nothing here
        // is special-cased for folds; they were never the exception, the maximal
        // splice was.
        let old = buffer.slice_string(0, end);
        let (start, removed, replacement) = Buffer::narrow(&old, text);
        if removed == 0 && replacement.is_empty() {
            // `touch` on an unchanged file, or a rewrite that put back exactly
            // what was there. Doing nothing is not an optimisation, it is the
            // correct answer: a revision bump would re-parse and re-render the
            // buffer to arrive at the pixels already on screen.
            return true;
        }
        buffer.splice(start, removed, replacement);
        buffer.move_to_line_col(line, col);
        // `u` still goes back past this, to what you had. `C-r` must not come
        // forward past it: an undone edit is a whole old text, and putting it
        // back would write over what the other program just saved.
        buffer.redo.clear();
        // `splice` sets it and is wrong to: the buffer now holds exactly what is
        // on disk, which is the definition of unmodified.
        buffer.modified = false;
        // Spans describe text that is gone, so they go — but clearing them was
        // only ever half an answer. The live buffer gets a fresh parse from the
        // revision bump below; a parked one got *nothing*, which is how a file
        // rewritten under the editor by an agent came back correct and
        // completely colourless and stayed that way until you switched to it
        // and typed. So the buffer is named as wanting a parse rather than left
        // uncoloured, and the app hands the name to the syntax thread on its
        // next pass.
        buffer.highlights.clear();
        let dropped = buffer.overlays.take_dropped();
        self.pending_highlight.push(id);
        // Asked here as well as in [`Editor::apply`], because an agent rewriting
        // a file can land on the lines a preview covers, and this buffer is very
        // often *not* the live one — the sweep at the end of `apply` would never
        // come to it.
        if dropped {
            self.prune_images();
        }
        self.revision += 1;
        true
    }

    /// Apply an edit computed from a particular version of a buffer, even
    /// when another buffer has the keyboard by the time the edit arrives.
    pub fn replace_buffer_range(
        &mut self,
        id: BufferId,
        version: u64,
        start: usize,
        end: usize,
        text: &str,
    ) -> bool {
        let Some(buf) = self.buffer_by_id_mut(id) else {
            return false;
        };
        if buf.read_only() != ReadOnly::No
            || buf.change_count() != version
            || start > end
            || end > buf.len_chars()
        {
            return false;
        }
        if buf.slice_string(start, end) == text {
            return true;
        }
        Self::checkpoint_buffer(buf);
        buf.splice(start, end - start, text);
        let inserted = text.chars().count();
        let moved = |at: usize| match at {
            _ if at < start => at,
            _ if at < end => start + (at - start).min(inserted),
            _ => start + inserted + (at - end),
        };
        buf.cursor = moved(buf.cursor);
        buf.redo.clear();
        // The old spans stay until the new ones come, as they do for a letter
        // typed: clearing them made a buffer being streamed into blink.
        if buf.overlays.take_dropped() {
            self.prune_images();
        }
        if id == self.buffer.id {
            self.clamp_cursor();
            self.ensure_cursor_visible();
        } else {
            self.pending_highlight.push(id);
        }
        // Windows showing it that do not have focus keep a cursor of their own,
        // and one that was past the edit goes on seeing the end of the text: an
        // answer arriving under a draft scrolls the way a terminal does.
        let (focused, live) = (self.focus_frame, self.frame().current);
        for f in 0..self.frames.len() {
            for i in 0..self.frames[f].windows.len() {
                let w = &self.frames[f].windows[i];
                if w.buffer != id || (f == focused && w.id == live) {
                    continue;
                }
                let at = moved(w.cursor);
                let scroll = match w.cursor >= end {
                    true => self.tail_scroll(w, at).max(w.view.scroll),
                    false => w.view.scroll,
                };
                let w = &mut self.frames[f].windows[i];
                w.cursor = at;
                if scroll != w.view.scroll {
                    w.view.show_from(scroll);
                }
            }
        }
        self.revision += 1;
        self.touch();
        true
    }

    pub(crate) fn checkpoint_buffer(buf: &mut Buffer) {
        if let Some(last) = buf.undo.last() {
            if last.text.len_chars() == buf.text.len_chars() && last.text == buf.text {
                return;
            }
        }
        buf.undo.push(Snapshot {
            text: buf.text.clone(),
            cursor: buf.cursor,
            carets: Vec::new(),
        });
        if buf.undo.len() > UNDO_LIMIT {
            buf.undo.remove(0);
        }
    }

    pub(crate) fn undo(&mut self) {
        self.status = match self.buffer.step_history(true) {
            true => {
                self.revision += 1;
                "undo".into()
            }
            false => "already at oldest change".into(),
        };
    }

    pub(crate) fn redo(&mut self) {
        self.status = match self.buffer.step_history(false) {
            true => {
                self.revision += 1;
                "redo".into()
            }
            false => "already at newest change".into(),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{feed, fresh, marked};

    /// The colour of every character, which is what a frame shows.
    fn colours(b: &Buffer) -> Vec<Option<HlKind>> {
        let mut out = vec![None; b.len_chars()];
        for s in &b.highlights {
            assert!(s.start < s.end && s.end <= out.len(), "{:?} in {} characters", s, out.len());
            out[s.start..s.end].fill(Some(s.kind));
        }
        assert!(b.highlights.windows(2).all(|w| w[0].end <= w[1].start), "sorted and disjoint: {:?}", b.highlights);
        out
    }

    fn coloured(text: &str, spans: &[(usize, usize, HlKind)]) -> Buffer {
        let mut b = Buffer::from_str(text);
        b.highlights = spans.iter().map(|&(start, end, kind)| Span { start, end, kind }).collect();
        b
    }

    /// The frame between a keystroke and its parse is drawn with these.
    #[test]
    fn colours_stay_on_their_words_until_the_parse_lands() {
        use HlKind::*;
        let was = [(0, 3, Keyword), (4, 8, Function), (13, 19, Comment)];
        let text = "def name(a): # note\n";
        let after = |edit: &dyn Fn(&mut Buffer)| {
            let mut b = coloured(text, &was);
            edit(&mut b);
            colours(&b);
            b.highlights.iter().map(|s| (b.slice_string(s.start, s.end), s.kind)).collect::<Vec<_>>()
        };
        let want = |a: &str, b: &str, c: &str| {
            vec![(a.to_string(), Keyword), (b.to_string(), Function), (c.to_string(), Comment)]
        };
        // In front of everything, and in the gaps: what follows moves whole.
        assert_eq!(after(&|b| b.splice(0, 0, "  ")), want("def", "name", "# note"));
        assert_eq!(after(&|b| b.splice(9, 0, "b, ")), want("def", "name", "# note"));
        // Inside a word, at its end, and out of its end.
        assert_eq!(after(&|b| b.splice(6, 0, "x")), want("def", "naxme", "# note"));
        assert_eq!(after(&|b| b.splice(8, 0, "s")), want("def", "names", "# note"));
        assert_eq!(after(&|b| b.splice(7, 1, "")), want("def", "nam", "# note"));
        // A space ends a word, and does not end a comment. A newline ends both.
        assert_eq!(after(&|b| b.splice(8, 0, " ")), want("def", "name", "# note"));
        assert_eq!(after(&|b| b.splice(19, 0, " a")), want("def", "name", "# note a"));
        assert_eq!(after(&|b| b.splice(19, 0, "\n")), want("def", "name", "# note"));
        // A deletion takes what it covers, and trims what it only touches.
        assert_eq!(after(&|b| b.splice(2, 12, "")), vec![("de".into(), Keyword), (" note".into(), Comment)]);
        assert_eq!(after(&|b| b.splice(0, 20, "")), vec![]);
    }

    /// Against the slow way of saying it, over edits nobody thought of: a
    /// character that stays keeps its colour, and only what was typed is guessed.
    #[test]
    fn an_edit_changes_the_colour_of_nothing_but_what_was_typed() {
        let mut seed = 0x2545_F491_4F6C_DD1D_u64;
        let mut roll = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n.max(1) as u64) as usize
        };
        let kinds = [HlKind::Keyword, HlKind::Comment, HlKind::String];
        for _ in 0..2000 {
            let (mut spans, mut at) = (Vec::new(), 0);
            while at < 40 {
                let (a, b) = (at + roll(4), at + 4 + roll(5));
                spans.push((a, b, kinds[roll(3)]));
                at = b;
            }
            let text: String = (0..60).map(|i| if i % 5 == 4 { ' ' } else { 'a' }).collect();
            let mut b = coloured(&text, &spans);
            let mut want = colours(&b);
            let (start, new) = (roll(61), ["", "x", "xyz", " ", "\n", "x y"][roll(6)]);
            let removed = roll(3) * roll(8);
            b.splice(start, removed, new);
            let n = new.chars().count();
            let got = colours(&b);
            want.drain(start..(start + removed).min(60));
            let kept: Vec<_> = got[..start].iter().chain(&got[start + n..]).copied().collect();
            assert_eq!(kept, want, "{spans:?} with {removed} at {start} replaced by {new:?}");
        }
    }

    #[test]
    fn undo_reverses_one_insert_group() {
        let mut ed = fresh("abc");
        feed(&mut ed, &[Key::Char('x')]);
        assert_eq!(ed.buffer.text.to_string(), "bc");
        feed(&mut ed, &[Key::Char('u')]);
        assert_eq!(ed.buffer.text.to_string(), "abc");
    }

    #[test]
    fn redo_after_undo() {
        let mut ed = fresh("abc");
        feed(&mut ed, &[Key::Char('x'), Key::Char('u'), Key::Ctrl('r')]);
        assert_eq!(ed.buffer.text.to_string(), "bc");
    }

    #[test]
    fn redo_does_not_put_old_text_over_a_file_that_changed_on_disk() {
        let mut ed = fresh("abc");
        feed(&mut ed, &[Key::Char('x'), Key::Char('u')]);
        let id = ed.buffer.id;
        assert!(ed.revert_buffer(id, "from disk"));
        feed(&mut ed, &[Key::Ctrl('r')]);
        assert_eq!(ed.buffer.text.to_string(), "from disk");
    }

    /// `narrow` on its own, because the off-by-ones live here and a whole-buffer
    /// case would hide them.
    #[test]
    fn the_smallest_splice_that_turns_one_text_into_another() {
        // A change in the middle touches only the middle.
        assert_eq!(Buffer::narrow("abcXdef", "abcYdef"), (3, 1, "Y"));
        // Pure insertion and pure deletion.
        assert_eq!(Buffer::narrow("abcdef", "abcZZdef"), (3, 0, "ZZ"));
        assert_eq!(Buffer::narrow("abcZZdef", "abcdef"), (3, 2, ""));
        // Identical text is no edit at all, which is what lets `revert_buffer`
        // return without bumping the revision.
        assert_eq!(Buffer::narrow("same", "same"), (4, 0, ""));
        // Nothing in common, so it really is the whole document.
        assert_eq!(Buffer::narrow("abc", "xyz"), (0, 3, "xyz"));
        // The prefix and the suffix must not both claim the same characters:
        // "aa" -> "aaa" is one insertion, not two overlapping ones.
        assert_eq!(Buffer::narrow("aa", "aaa"), (2, 0, "a"));
        assert_eq!(Buffer::narrow("aaa", "aa"), (2, 1, ""));
        // Counted in characters and sliced in bytes, which are not the same
        // number the moment a document is not ASCII.
        assert_eq!(Buffer::narrow("αβγ", "αΔγ"), (1, 1, "Δ"));
        // Empty on either side.
        assert_eq!(Buffer::narrow("", "new"), (0, 0, "new"));
        assert_eq!(Buffer::narrow("old", ""), (0, 3, ""));
    }

    /// What an agent rewriting a file must not cost you.
    ///
    /// A fold is an overlay, and so is every org-modern glyph and every LaTeX
    /// preview. `revert_buffer` used to splice the whole document, and
    /// `Overlays::adjust` drops an overlay the edit swallowed — so a file
    /// rewritten underneath the editor came back correct and completely
    /// unfolded. The splice is now the changed span only, and everything outside
    /// it is outside the edit.
    #[test]
    fn reverting_a_file_keeps_the_overlays_the_change_did_not_touch() {
        let mut ed = Editor::new();
        ed.load("one\ntwo\nthree\nfour\n", None, None);
        // After the load, not before: `load` switches to a buffer of its own,
        // and the id taken first is the dashboard's.
        let id = ed.buffer.id;
        // Over "four", the last line — well clear of the edit below, and the
        // one that used to vanish on every write by an agent.
        let far = ed.make_overlay(14, 18);
        // ...and one over "two", which the edit lands on.
        let near = ed.make_overlay(4, 7);

        assert!(ed.revert_buffer(id, "one\nTWO\nthree\nfour\n"));
        assert_eq!(ed.buffer.slice_string(0, 19), "one\nTWO\nthree\nfour\n");
        assert_eq!(
            ed.overlay_span(far),
            Some((14, 18)),
            "an overlay outside the change must not move or vanish"
        );
        // The one *on* the change survives too, because a three-character
        // replacement is a three-character splice and `adjust` moves its ends
        // rather than collapsing them. Worth pinning: it is the difference
        // between a fold around an edited line staying folded and springing
        // open every time an agent touches the line.
        assert_eq!(ed.overlay_span(near), Some((4, 7)));

        // The drop rule still holds where it should. Deleting the line an
        // overlay covers really does swallow it, and an overlay describing text
        // that is gone has to go — that is the same rule as any other edit, and
        // the one the whole-buffer splice was accidentally applying to
        // everything.
        let doomed = ed.make_overlay(8, 14);
        assert!(ed.revert_buffer(id, "one\nTWO\nfour\n"));
        assert_eq!(ed.overlay_span(doomed), None, "its text was deleted");

        // A rewrite that changed nothing changes nothing — no dropped overlays,
        // and no revision bump to re-parse and re-render an identical buffer.
        let before = ed.revision;
        let kept = ed.make_overlay(4, 7);
        assert!(ed.revert_buffer(id, "one\nTWO\nfour\n"));
        assert_eq!(ed.overlay_span(kept), Some((4, 7)));
        assert_eq!(ed.revision, before, "an unchanged file is not an edit");
    }

    /// Undo runs the markers *backwards through the edit* rather than clamping
    /// them into the restored text, which is the difference between a marker
    /// that survives an undo and one that merely stays inside the document.
    #[test]
    fn undo_puts_a_marker_back_where_it_was() {
        let (mut ed, m) = marked("alpha", 0);
        ed.apply(EditorCommand::Checkpoint);
        ed.apply(EditorCommand::MoveTo(5));
        ed.apply(EditorCommand::InsertText(" and beta".into()));
        ed.set_marker(m, 12);
        ed.apply(EditorCommand::Undo);
        assert_eq!(ed.buffer.text.to_string(), "alpha");
        // Inside the text the undo removed, so it collapses onto the start of
        // the removal — the same answer a marker inside any deleted range gets.
        assert_eq!(ed.marker_position(m), Some(5));

        // The one that changed when undo stopped being a whole-document swap.
        // An insertion *above* the marker pushed it from 6 to 8; undoing that
        // insertion has to bring it back to 6, because 6 is where it was
        // pointing — at the `beta`. Clamping left it at 8, still inside the
        // document and two characters wrong, which is what put a LaTeX preview
        // over the wrong equation after an undo higher up the file.
        let (mut ed, m) = marked("alpha beta", 6);
        ed.apply(EditorCommand::Checkpoint);
        ed.apply(EditorCommand::MoveTo(0));
        ed.apply(EditorCommand::InsertText("xy".into()));
        assert_eq!(ed.marker_position(m), Some(8));
        ed.apply(EditorCommand::Undo);
        assert_eq!(ed.marker_position(m), Some(6));
    }

    /// The bug this was reported as: "LaTeX previews render nicely, but adding
    /// them messes up undo".
    ///
    /// A preview is an overlay over the `$…$` it replaces. Undo used to hand the
    /// buffer a whole-document replacement and then *clamp* the overlays, so an
    /// undo anywhere above a preview left the preview at its old absolute
    /// offset while the text slid out from under it — an image over the wrong
    /// equation, and the same for every fold, diagnostic mark and org-modern
    /// bullet in the file. Nothing about the undo *stack* was ever broken,
    /// which is why it took a document with overlays in it to see.
    #[test]
    fn an_overlay_follows_the_text_back_through_an_undo() {
        let mut ed = fresh("intro\n$x^2$\n");
        // The preview, over the fragment on line 2.
        let ov = 1u64;
        ed.buffer.overlays.add(ov, 6, 11);
        assert_eq!(ed.buffer.overlays.span(ov), Some((6, 11)));

        // An edit *above* it, which pushes it along...
        ed.apply(EditorCommand::Checkpoint);
        ed.apply(EditorCommand::MoveTo(0));
        ed.apply(EditorCommand::InsertText("PREFIX ".into()));
        assert_eq!(ed.buffer.overlays.span(ov), Some((13, 18)));

        // ...and undoing that edit has to bring it back to the equation rather
        // than leaving it seven characters along, still inside the document and
        // over `\n$x^2` instead of `$x^2$`.
        ed.apply(EditorCommand::Undo);
        assert_eq!(ed.buffer.text.to_string(), "intro\n$x^2$\n");
        assert_eq!(ed.buffer.overlays.span(ov), Some((6, 11)));
        assert_eq!(&ed.buffer.slice_string(6, 11), "$x^2$");

        // ...and redo takes it back with the text, which is the same claim in
        // the other direction.
        ed.apply(EditorCommand::Redo);
        assert_eq!(ed.buffer.overlays.span(ov), Some((13, 18)));
        assert_eq!(&ed.buffer.slice_string(13, 18), "$x^2$");
    }
}

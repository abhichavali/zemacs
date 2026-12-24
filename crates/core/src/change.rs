//! What has happened to a buffer's text, for whoever keeps a copy of it in step
//! — the syntax thread, the image, a language server: [`Change`], one edit, and
//! the log of them every buffer carries. `Buffer::splice` writes it.

use super::*;

/// One edit to a document, in **character** offsets: `start..old_end` of the
/// text before it became `start..new_end` of the text after it.
///
/// Three numbers rather than two, and the shape is not invented here — it is
/// the intersection of the two consumers that were already asking for it.
/// tree-sitter's `InputEdit` is this triple restated in bytes and row/columns,
/// both of which are recoverable from the text and neither of which core has
/// any business holding an opinion about; LSP's incremental `didChange` is the
/// same triple wearing line/character clothes, plus the replacement text.
/// Neither wanted a number the other did not, which is why there is one record
/// and not two.
///
/// Offsets are characters because *every* offset in this editor is — `point`,
/// `region`, markers, overlays, spans. A record in bytes would be the one place
/// arithmetic against the rest of the API silently lied on a buffer containing
/// an accent.
///
/// **The inserted text is deliberately absent.** It is exactly `start..new_end`
/// of the buffer, for as long as no later edit has moved those offsets, so
/// whoever needs it takes it at the moment it reads the record — see
/// `crates/app`, which slices it under the same lock that read the record and
/// hands the image a self-contained pair. Keeping it here would mean the log of
/// a `replace-region` over a 10 MB buffer weighed 10 MB, for a copy most
/// readers throw away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub start: usize,
    pub old_end: usize,
    pub new_end: usize,
}

impl Change {
    /// The single record that covers a run of consecutive edits — the text
    /// before the first became the text after the last.
    ///
    /// Conservative rather than minimal: the answer is the smallest record
    /// derivable *from the records alone*, which can be wider than a diff of
    /// the two texts would give (typing `a` then deleting it reports a
    /// one-character change rather than none). Narrowing it would mean holding
    /// both texts and comparing them, which is the diffing this whole mechanism
    /// exists to avoid, and every consumer treats a too-wide record as correct
    /// and merely slower.
    ///
    /// `None` for an empty run, which is the honest answer to "what changed?"
    /// when nothing did — a revision can move without the text moving.
    pub fn coalesce(changes: &[Change]) -> Option<Change> {
        let (first, rest) = changes.split_first()?;
        let mut acc = *first;
        for c in rest {
            // How far the accumulated record has already shifted everything
            // after it: later records are in *current* coordinates, `old_end`
            // is in the coordinates of the text before the run began, and this
            // is the only quantity that translates between them.
            let shift = acc.new_end as i64 - acc.old_end as i64;
            acc = Change {
                start: acc.start.min(c.start),
                old_end: acc.old_end.max((c.old_end as i64 - shift).max(0) as usize),
                new_end: (acc.new_end as i64 + c.new_end as i64 - c.old_end as i64)
                    .max(c.new_end as i64) as usize,
            };
        }
        Some(acc)
    }
}

/// Every edit made to one buffer, oldest first, and a count of how many there
/// have ever been.
///
/// **A list, and not one running coalesced record.** A coalesced record has to
/// be coalesced relative to somebody's last look, and there is more than one
/// somebody: the syntax thread, the after-change hook, and — next — an LSP
/// client, each reading at its own rate and each entitled to a different
/// answer. Core would have to know all of them to keep one record; it needs to
/// know none of them to keep a list. So core appends, a reader names the count
/// it last acted on, and folds what it gets back with [`Change::coalesce`] if
/// one record is what it wanted.
///
/// The log is capped and the count is not. A reader further behind than
/// [`CHANGE_LIMIT`] gets `None` — "reread the whole text" — which is the same
/// answer it gets for a buffer it has never seen, so there is one recovery path
/// to write and one to test rather than two.
#[derive(Default)]
pub(crate) struct Changes {
    count: u64,
    log: Vec<Change>,
}

impl Changes {
    pub(crate) fn record(&mut self, change: Change) {
        self.count += 1;
        self.log.push(change);
        if self.log.len() > CHANGE_LIMIT {
            self.log.remove(0);
        }
    }

    fn since(&self, seen: u64) -> Option<&[Change]> {
        // `seen > count` is a reader holding a number from another buffer's
        // life. Not an error — buffers are switched constantly — but it is
        // never a slice of this log, so it takes the same road as an overflow.
        let behind = self.count.checked_sub(seen)? as usize;
        (behind <= self.log.len()).then(|| &self.log[self.log.len() - behind..])
    }
}

/// How many edits [`Changes`] keeps per buffer before the oldest fall off and a
/// reader that far behind is told to reread the text instead.
///
/// Sized for the gap between a reader and the keyboard, not for a session: the
/// app looks once a frame and the image is a queue turn behind that, so a
/// hundred is already two seconds of very fast typing. Every reader has a
/// resync path — it is the same path a buffer switch takes — so overflowing is
/// slow rather than wrong, and the alternative, an unbounded log, is a leak in
/// a long editing session with nothing draining it.
const CHANGE_LIMIT: usize = 256;

impl Buffer {
    /// How many edits this buffer has ever seen.
    ///
    /// A reader keeps the number it last acted on and hands it back to
    /// [`Buffer::changes_since`]. A counter rather than a cursor the reader
    /// holds *in* the buffer, because there is more than one reader and core
    /// has no business knowing how many.
    pub fn change_count(&self) -> u64 {
        self.changes.count
    }

    /// Every edit since `seen`, oldest first — or `None`, meaning the log no
    /// longer reaches back that far and the reader should reread the text.
    ///
    /// An empty slice and `None` are different answers and the difference
    /// matters: empty is "the revision moved but the text did not", which
    /// `set-language` and a mode change both produce, and a reader that
    /// resynced on those would reparse the file every time a minor mode was
    /// toggled.
    pub fn changes_since(&self, seen: u64) -> Option<&[Change]> {
        self.changes.since(seen)
    }

    /// What the line at `ls` begins inside of: `read` of the text above it, or
    /// what that said last time.
    ///
    /// Only an edit above the line can change the answer, so typing on a long
    /// line does not have to find it out again at every letter. The change log
    /// is what says there was none: whatever moves the text writes to it, undo
    /// included.
    ///
    /// ponytail: one line is remembered. Several cursors all past the edge each
    /// read the text above them at every letter, about 5 ms a cursor where that is
    /// 400 KB. The way up is one reading of the file that stops at each of them.
    pub(crate) fn line_within(
        &mut self,
        ls: usize,
        read: impl FnOnce(ropey::RopeSlice) -> evil::Within,
    ) -> evil::Within {
        let known = self.within.filter(|&(seen, at, _)| {
            at == ls && self.changes.since(seen).is_some_and(|new| new.iter().all(|c| c.start >= ls))
        });
        let within = known.map_or_else(|| read(self.text.slice(..ls)), |(_, _, within)| within);
        self.within = Some((self.changes.count, ls, within));
        within
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{feed, fresh};

    /// The only thing a record actually promises: the text before `start` and
    /// the text after the two ends are the same in both documents.
    ///
    /// Asserted rather than a literal offset triple, because that is the
    /// property every reader depends on and a literal would only say that the
    /// arithmetic had not changed. A record that is *wider* than it had to be
    /// passes — see [`Change::coalesce`], which is deliberately conservative.
    fn record_describes(before: &str, after: &str, c: Change) {
        let b: Vec<char> = before.chars().collect();
        let a: Vec<char> = after.chars().collect();
        assert!(c.start <= c.old_end && c.start <= c.new_end, "inverted {c:?}");
        assert!(c.old_end <= b.len() && c.new_end <= a.len(), "past the end {c:?}");
        assert_eq!(b[..c.start], a[..c.start], "prefix moved under {c:?}");
        assert_eq!(b[c.old_end..], a[c.new_end..], "suffix moved under {c:?}");
    }

    /// Run `keys` and check that what the log says happened is what happened.
    fn edits_are_described_by_their_record(text: &str, keys: &[Key]) {
        let mut ed = fresh(text);
        let seen = ed.buffer.change_count();
        let before = ed.buffer.text.to_string();
        feed(&mut ed, keys);
        let after = ed.buffer.text.to_string();
        let log = ed.buffer.changes_since(seen).expect("nothing has overflowed");
        match Change::coalesce(log) {
            Some(c) => record_describes(&before, &after, c),
            None => assert_eq!(before, after, "no record, but the text moved: {keys:?}"),
        }
    }

    /// Every keystroke that edits, put through the invariant. The scripts are
    /// chosen for the shapes that break the coalescing arithmetic: an insert
    /// followed by a delete *behind* it, a delete that swallows a previous
    /// insert whole, and a paste that lands before everything already recorded.
    #[test]
    fn a_record_names_exactly_the_text_that_moved() {
        let text = "one two three\nfour five six\nseven eight\n";
        for keys in [
            &[Key::Char('x')][..],
            &[Key::Char('d'), Key::Char('d')],
            &[Key::Char('i'), Key::Char('a'), Key::Char('b'), Key::Esc],
            &[Key::Char('o'), Key::Char('z'), Key::Esc],
            &[Key::Char('A'), Key::Char('!'), Key::Esc],
            // insert, then delete from *before* where the insert landed
            &[
                Key::Char('j'),
                Key::Char('i'),
                Key::Char('q'),
                Key::Esc,
                Key::Char('k'),
                Key::Char('d'),
                Key::Char('d'),
            ],
            // yank a line and paste it above everything typed so far
            &[
                Key::Char('y'),
                Key::Char('y'),
                Key::Char('G'),
                Key::Char('o'),
                Key::Char('w'),
                Key::Esc,
                Key::Char('g'),
                Key::Char('g'),
                Key::Char('P'),
            ],
            &[Key::Char('x'), Key::Char('x'), Key::Char('u')],
            &[Key::Char('d'), Key::Char('d'), Key::Char('u'), Key::Ctrl('r')],
        ] {
            edits_are_described_by_their_record(text, keys);
        }
    }

    /// The same invariant where it is hardest to get right: text that is not
    /// one byte per character, so a record in bytes would slice mid-codepoint.
    #[test]
    fn a_record_is_in_characters_not_bytes() {
        edits_are_described_by_their_record(
            "café ▸ Übung\nmañana\n",
            &[
                Key::Char('l'),
                Key::Char('l'),
                Key::Char('i'),
                Key::Char('é'),
                Key::Esc,
                Key::Char('x'),
            ],
        );
    }

    /// One splice, one record — the property that lets a reader trust the log
    /// instead of diffing. Checked against the offsets a caller can predict,
    /// which is the one place a literal triple is worth asserting on.
    #[test]
    fn one_splice_is_one_record() {
        let mut ed = fresh("hello world");
        let seen = ed.buffer.change_count();
        ed.apply(EditorCommand::DeleteRange(0, 6));
        ed.apply(EditorCommand::MoveTo(2));
        ed.apply(EditorCommand::InsertText("!!".into()));
        assert_eq!(
            ed.buffer.changes_since(seen).unwrap(),
            [
                Change { start: 0, old_end: 6, new_end: 0 },
                Change { start: 2, old_end: 2, new_end: 4 },
            ]
        );
        assert_eq!(ed.buffer.text.to_string(), "wo!!rld");
    }

    /// Undo reports the *range* it changed, not the whole document.
    ///
    /// It used to report `0..old -> 0..new`, which was honest about a snapshot
    /// being two ropes and cost a full reparse and a full `didChange` for a `u`
    /// on one character. The two ropes differ by exactly the edit that was
    /// undone, and that is one contiguous range — so undo splices it, and every
    /// reader downstream gets the small record it would have got for the
    /// original keystroke.
    #[test]
    fn undo_and_redo_report_only_what_changed() {
        let mut ed = fresh("abcdef");
        feed(&mut ed, &[Key::Char('x')]);
        let seen = ed.buffer.change_count();
        feed(&mut ed, &[Key::Char('u')]);
        // Putting the `a` back: one character inserted at 0.
        assert_eq!(
            ed.buffer.changes_since(seen).unwrap(),
            [Change { start: 0, old_end: 0, new_end: 1 }]
        );
        let seen = ed.buffer.change_count();
        feed(&mut ed, &[Key::Ctrl('r')]);
        assert_eq!(
            ed.buffer.changes_since(seen).unwrap(),
            [Change { start: 0, old_end: 1, new_end: 0 }]
        );
    }

    /// A revision can move without the text moving. Those two answers must not
    /// collapse, or every minor-mode toggle would cost a reparse and a full
    /// `didChange`.
    #[test]
    fn a_revision_that_moved_without_the_text_records_nothing() {
        let mut ed = fresh("(defun f () 1)");
        let seen = ed.buffer.change_count();
        let revision = ed.revision;
        ed.apply(EditorCommand::SetLanguage(Some("lisp".into())));
        assert_ne!(ed.revision, revision, "the app re-highlights off this");
        assert_eq!(ed.buffer.changes_since(seen), Some(&[][..]));
    }

    /// Falling behind is answered with "reread the text", never with a slice
    /// that starts in the middle of what the reader missed.
    #[test]
    fn a_reader_that_fell_behind_is_told_to_reread_rather_than_handed_a_hole() {
        let mut ed = fresh("");
        let seen = ed.buffer.change_count();
        for _ in 0..CHANGE_LIMIT + 1 {
            ed.apply(EditorCommand::InsertChar('x'));
        }
        assert_eq!(ed.buffer.changes_since(seen), None);
        // ...and the reader that kept up is still served.
        let caught_up = ed.buffer.change_count();
        ed.apply(EditorCommand::InsertChar('y'));
        assert_eq!(ed.buffer.changes_since(caught_up).map(<[_]>::len), Some(1));
    }

    /// A count from another buffer's life is not a slice of this log. Buffers
    /// are switched constantly, so this is the ordinary case rather than an
    /// error, and it takes the same road as an overflow.
    #[test]
    fn a_count_from_a_different_buffer_reads_as_reread() {
        let mut ed = fresh("abc");
        ed.apply(EditorCommand::InsertChar('z'));
        assert_eq!(ed.buffer.changes_since(ed.buffer.change_count() + 5), None);
    }

    /// Loading a file is a whole new document, and the reader has to be told —
    /// silently reusing a pristine buffer would otherwise leave a parser
    /// adjusting offsets into text that was never there.
    #[test]
    fn opening_a_file_records_the_document_it_replaced() {
        let mut ed = Editor::new();
        let seen = ed.buffer.change_count();
        ed.load("fn main() {}\n", Some(PathBuf::from("/tmp/x.rs")), Some("rust".into()));
        let log = ed.buffer.changes_since(seen).unwrap_or_default();
        assert_eq!(Change::coalesce(log).map(|c| c.new_end), Some(13));
    }

    /// The arithmetic in `coalesce`, on the cases that are not simply "widen
    /// the range": a later edit whose offsets are in coordinates the earlier
    /// one created, and one that deletes text the earlier one inserted.
    #[test]
    fn coalescing_translates_later_edits_back_into_the_original_coordinates() {
        // "abc": insert X at 1, then insert Y at 3 => "aXbYc". The unchanged
        // "a" and "c" must stay outside the record.
        let run = [
            Change { start: 1, old_end: 1, new_end: 2 },
            Change { start: 3, old_end: 3, new_end: 4 },
        ];
        assert_eq!(
            Change::coalesce(&run),
            Some(Change { start: 1, old_end: 2, new_end: 4 })
        );
        record_describes("abc", "aXbYc", Change::coalesce(&run).unwrap());

        // "abcdef": delete 1..3, then insert two chars at 0 => "ZZadef".
        let run = [
            Change { start: 1, old_end: 3, new_end: 1 },
            Change { start: 0, old_end: 0, new_end: 2 },
        ];
        assert_eq!(
            Change::coalesce(&run),
            Some(Change { start: 0, old_end: 3, new_end: 3 })
        );
        record_describes("abcdef", "ZZadef", Change::coalesce(&run).unwrap());

        // An insert entirely swallowed by a later delete: the record may not
        // reach back further than the text ever did.
        let run = [
            Change { start: 5, old_end: 5, new_end: 6 },
            Change { start: 0, old_end: 10, new_end: 0 },
        ];
        assert_eq!(
            Change::coalesce(&run),
            Some(Change { start: 0, old_end: 9, new_end: 0 })
        );

        assert_eq!(Change::coalesce(&[]), None);
    }
}

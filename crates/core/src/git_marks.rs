//! What git says about a buffer's lines: the marks beside the changed ones, and
//! who wrote the line under the cursor.
//!
//! Kept beside the text and moved by `Buffer::splice`, exactly as the markers
//! and overlays are, because the answers arrive late. git runs on another
//! thread a moment after the typing stops, and until then the marks already
//! drawn have to stay on the lines they were about. Not overlays, though that
//! machinery would carry them: `(remove-overlays 0 (point-max))` is a thing
//! configs do, and what git thinks is not theirs to clear.
//!
//! Core runs no git. `crates/app/src/git_gutter.rs` fills this in, the renderer
//! draws it, and Lisp reads it with `(git-hunks)`.

use ropey::Rope;

use crate::marker::{adjust_pos, Insertion};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HunkKind {
    Added,
    Changed,
    /// Lines that are gone. Nothing of it is in the text, so `start == end`.
    Deleted,
}

/// One run of lines that differs from git's index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitHunk {
    pub kind: HunkKind,
    /// The changed lines, `[start, end)` in char offsets and newlines included:
    /// putting `old` in place of exactly this is what reverting means.
    pub start: usize,
    pub end: usize,
    /// The lines the index has here, newlines included.
    pub old: String,
}

impl GitHunk {
    /// The first and last line, zero-based and both inclusive, this is marked
    /// on. A deletion is marked on the line *above* the gap, and on the first
    /// line when there is none above.
    pub fn lines(&self, text: &Rope) -> (usize, usize) {
        let line = |at: usize| text.char_to_line(at.min(text.len_chars()));
        let last = line(self.end.saturating_sub(1).max(self.start.min(self.end)));
        match self.kind {
            HunkKind::Deleted => {
                let above = line(self.start.saturating_sub(1));
                (above, above)
            }
            _ => (line(self.start), last),
        }
    }
}

/// The hunk `line` (zero-based) belongs to: the one marked on it, else a
/// deletion right above it, since a gap between two lines is as much about the
/// lower one.
pub fn hunk_at(hunks: &[GitHunk], text: &Rope, line: usize) -> Option<usize> {
    let on = |h: &GitHunk| {
        let (first, last) = h.lines(text);
        (first..=last).contains(&line)
    };
    let below = |h: &GitHunk| {
        h.kind == HunkKind::Deleted && text.char_to_line(h.start.min(text.len_chars())) == line
    };
    hunks.iter().position(on).or_else(|| hunks.iter().position(below))
}

#[derive(Default)]
pub struct GitMarks {
    /// Top to bottom.
    pub hunks: Vec<GitHunk>,
    /// Who last changed the line holding this char offset.
    pub blame: Option<(usize, String)>,
    /// The branch checked out where the file is, or the start of a commit's name
    /// when none is. `%B` on the modeline.
    pub branch: Option<String>,
    /// The directory of the repository, which is what the modeline's `%d` starts from.
    pub root: Option<std::path::PathBuf>,
}

impl GitMarks {
    /// `[start, start + removed)` has just become `inserted` characters.
    ///
    /// A run keeps to its own lines at both ends: text put exactly at its start
    /// is a line opened above it, and text put exactly at its end is the start
    /// of the line below. One whose every line was deleted goes, until git is
    /// asked again and says what is there now.
    pub fn adjust(&mut self, start: usize, removed: usize, inserted: usize) {
        let moved = |pos, side| adjust_pos(pos, side, start, removed, inserted);
        self.hunks.retain_mut(|h| match h.kind {
            HunkKind::Deleted => {
                h.start = moved(h.start, Insertion::Stay);
                h.end = h.start;
                true
            }
            _ => {
                h.end = moved(h.end, Insertion::Stay);
                h.start = moved(h.start, Insertion::Advance);
                h.start < h.end
            }
        });
        // Not moved: an edit is usually to the very line it names, which is then
        // no longer the line that was committed.
        self.blame = None;
    }

    pub fn clear(&mut self) {
        self.hunks.clear();
        self.blame = None;
        self.branch = None;
        self.root = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Editor, EditorCommand};

    fn hunk(kind: HunkKind, start: usize, end: usize) -> GitHunk {
        GitHunk { kind, start, end, old: "old\n".into() }
    }

    /// `one two three four five`, a line each, `three` changed and a line gone
    /// from under `four`.
    fn editor() -> Editor {
        let mut ed = Editor::default();
        ed.load("one\ntwo\nthree\nfour\nfive\n", Some("/tmp/x.txt".into()), None);
        ed.buffer.git.hunks =
            vec![hunk(HunkKind::Changed, 8, 14), hunk(HunkKind::Deleted, 19, 19)];
        ed
    }

    fn marked(ed: &Editor) -> Vec<(HunkKind, usize, usize)> {
        let hunks = ed.buffer.git.hunks.iter();
        hunks.map(|h| { let (a, b) = h.lines(&ed.buffer.text); (h.kind, a, b) }).collect()
    }

    fn insert(ed: &mut Editor, at: usize, text: &str) {
        ed.apply(EditorCommand::Checkpoint);
        ed.apply(EditorCommand::MoveTo(at));
        ed.apply(EditorCommand::InsertText(text.into()));
    }

    #[test]
    fn a_newline_typed_above_a_change_moves_its_mark_down_with_it() {
        use HunkKind::*;
        let mut ed = editor();
        assert_eq!(marked(&ed), [(Changed, 2, 2), (Deleted, 3, 3)]);
        // At the end of the line above, as `o` does...
        insert(&mut ed, 7, "\n");
        assert_eq!(marked(&ed), [(Changed, 3, 3), (Deleted, 4, 4)]);
        // ...and at the start of the changed line itself, as `O` does.
        insert(&mut ed, 9, "\n");
        assert_eq!(marked(&ed), [(Changed, 4, 4), (Deleted, 5, 5)]);
        ed.apply(EditorCommand::Undo);
        ed.apply(EditorCommand::Undo);
        assert_eq!(marked(&ed), [(Changed, 2, 2), (Deleted, 3, 3)], "undo moves them back");
    }

    #[test]
    fn a_mark_grows_with_its_line_and_does_not_reach_the_next_one() {
        use HunkKind::*;
        let mut ed = editor();
        insert(&mut ed, 13, "\nmore"); // the end of `three`
        assert_eq!(marked(&ed)[0], (Changed, 2, 3));
        let four = ed.buffer.line_start(4);
        insert(&mut ed, four, "x");
        assert_eq!(marked(&ed)[0], (Changed, 2, 3), "typing at the start of the line below");
    }

    #[test]
    fn a_change_whose_lines_are_all_deleted_takes_its_mark_with_it() {
        let mut ed = editor();
        ed.apply(EditorCommand::DeleteRange(8, 14));
        assert_eq!(marked(&ed), [(HunkKind::Deleted, 2, 2)]);
    }

    #[test]
    fn a_deletion_is_marked_above_the_gap_and_found_from_either_side() {
        let ed = editor();
        let at = |line| hunk_at(&ed.buffer.git.hunks, &ed.buffer.text, line);
        assert_eq!([at(0), at(2), at(3), at(4)], [None, Some(0), Some(1), Some(1)]);
        // Nothing above it to be marked on: the first line.
        let top = hunk(HunkKind::Deleted, 0, 0);
        assert_eq!(top.lines(&ed.buffer.text), (0, 0));
        // A file emptied by hand has one line and no text.
        assert_eq!(top.lines(&Rope::from_str("")), (0, 0));
    }

    #[test]
    fn a_last_line_without_a_newline_is_marked_and_reloading_forgets_everything() {
        let mut ed = editor();
        ed.apply(EditorCommand::DeleteRange(23, 24)); // the final newline
        ed.buffer.git.hunks = vec![hunk(HunkKind::Added, 19, 23)];
        assert_eq!(marked(&ed), [(HunkKind::Added, 4, 4)]);
        ed.buffer.adopt("something else\n");
        assert!(ed.buffer.git.hunks.is_empty());
    }
}

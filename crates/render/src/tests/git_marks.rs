//! Which git marks a line gets. What they look like needs a window, and is
//! looked at through `--control` instead.

use super::*;
use crate::git_marks::marks_on;
use zemacs_core::{GitHunk, HunkKind};

/// Asked by offset on every line drawn, so it has to agree with the answer
/// `(git-hunks)` and the commands get, which comes from the rope.
#[test]
fn a_line_is_marked_where_the_hunk_says_it_is() {
    let hunk = |kind, start, end| GitHunk { kind, start, end, old: String::new() };
    let hunks = [
        hunk(HunkKind::Deleted, 0, 0),
        hunk(HunkKind::Added, 2, 6),
        hunk(HunkKind::Deleted, 8, 8),
        hunk(HunkKind::Changed, 10, 11),
    ];
    // Six lines, the last with no newline after it.
    let buf = Buffer::from_str("a\nb\nc\nd\ne\nf");
    let marks: Vec<_> = (0..buf.len_lines())
        .map(|l| marks_on(&hunks, buf.line_start(l), buf.line_start(l) + buf.line_len(l)))
        .collect();
    let (added, changed) = (Some(HunkKind::Added), Some(HunkKind::Changed));
    assert_eq!(
        marks,
        [
            (None, true, false), // gone from above the first line
            (added, false, false),
            (added, false, false),
            (None, false, true), // gone from below this one
            (None, false, false),
            (changed, false, false),
        ]
    );
    for h in &hunks {
        let (first, last) = h.lines(&buf.text);
        for (l, m) in marks.iter().enumerate() {
            let on = match h.kind {
                HunkKind::Deleted if h.start == 0 => m.1,
                HunkKind::Deleted => m.2 && buf.line_start(l) + 2 == h.start,
                kind => m.0 == Some(kind),
            };
            assert_eq!(on, (first..=last).contains(&l), "{h:?} on line {l}");
        }
    }
}

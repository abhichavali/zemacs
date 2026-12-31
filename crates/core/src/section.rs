//! What the lines of a page belong to: a tree of sections.
//!
//! magit's buffers are trees — "Unstaged changes" holds files, a file holds
//! hunks, a commit holds a diff — and nearly every command in them is about the
//! section the cursor is in or the ones around it. The app builds the tree with
//! the page and leaves this outline of it on the buffer, so that Lisp can ask
//! what is at point (`(magit-section-at)`) without reading the text back.

use std::path::PathBuf;

/// One section: what it is, what it is of, and the lines it covers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Section {
    /// `file`, `hunk`, `commit`, `stash`, `unstaged`…
    pub kind: String,
    /// The path, the hash, the branch: what a command about it is given.
    pub value: String,
    pub parent: Option<usize>,
    /// The first line, and one past the last, its children included.
    pub lines: (usize, usize),
}

/// The outline of one buffer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sections {
    /// The repository it is about.
    pub root: PathBuf,
    /// Which kind of page: `status`, `log`, `revision`…
    pub view: String,
    /// What it is a page *of*, for the pages that are of something: the range a
    /// diff compares, the commit a revision buffer shows.
    pub of: String,
    /// The arguments git was given for it, which the panel that changes them
    /// starts from. A file it is limited to is `file:PATH`.
    pub args: Vec<String>,
    pub nodes: Vec<Section>,
    /// The innermost section of each line.
    pub at: Vec<Option<usize>>,
}

impl Sections {
    /// The sections line `line` is in, innermost first.
    pub fn chain(&self, line: usize) -> impl Iterator<Item = &Section> {
        let mut next = self.at.get(line).copied().flatten();
        std::iter::from_fn(move || {
            let node = &self.nodes[next?];
            next = node.parent;
            Some(node)
        })
    }

    /// The sections a selection from `first` to `last` covers: siblings, in
    /// order, the ones both ends are in or between. One, when both ends are in
    /// the same; none, when they are not siblings at any level.
    pub fn between(&self, first: usize, last: usize) -> Vec<&Section> {
        let up = |line: usize| {
            let mut next = self.at.get(line).copied().flatten();
            std::iter::from_fn(move || {
                let i = next?;
                next = self.nodes[i].parent;
                Some(i)
            })
            .collect::<Vec<_>>()
        };
        let (a, b) = (up(first), up(last));
        let meet = a.iter().enumerate().find_map(|(i, x)| b.iter().position(|y| y == x).map(|j| (i, j)));
        let (from, to, parent) = match meet {
            Some((0, _)) | Some((_, 0)) => {
                let i = meet.map(|(i, _)| a[i]).expect("matched");
                return vec![&self.nodes[i]];
            }
            Some((i, j)) => (a[i - 1], b[j - 1], Some(a[i])),
            None => match (a.last(), b.last()) {
                (Some(&a), Some(&b)) => (a, b, None),
                _ => return Vec::new(),
            },
        };
        (from..=to).map(|i| &self.nodes[i]).filter(|n| n.parent == parent).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// unstaged > (a > (h0, h1), b), then stashes.
    fn outline() -> Sections {
        let node = |kind: &str, value: &str, parent, lines| Section {
            kind: kind.into(),
            value: value.into(),
            parent,
            lines,
        };
        Sections {
            nodes: vec![
                node("unstaged", "", None, (0, 7)),
                node("file", "a", Some(0), (1, 6)),
                node("hunk", "0", Some(1), (2, 4)),
                node("hunk", "1", Some(1), (4, 6)),
                node("file", "b", Some(0), (6, 7)),
                node("stashes", "", None, (8, 9)),
            ],
            at: vec![Some(0), Some(1), Some(2), Some(2), Some(3), Some(3), Some(4), None, Some(5)],
            ..Default::default()
        }
    }

    fn values(found: Vec<&Section>) -> Vec<&str> {
        found.iter().map(|s| s.value.as_str()).collect()
    }

    #[test]
    fn a_line_answers_with_everything_it_is_in() {
        let o = outline();
        assert_eq!(o.chain(3).map(|s| s.kind.as_str()).collect::<Vec<_>>(), ["hunk", "file", "unstaged"]);
        assert_eq!(o.chain(7).count(), 0, "a blank line is in nothing");
    }

    #[test]
    fn a_selection_is_the_siblings_it_covers() {
        let o = outline();
        assert_eq!(values(o.between(1, 6)), ["a", "b"]);
        assert_eq!(values(o.between(3, 6)), ["a", "b"], "from inside one file to the next");
        assert_eq!(values(o.between(2, 5)), ["0", "1"]);
        assert_eq!(values(o.between(2, 3)), ["0"]);
        assert_eq!(values(o.between(1, 3)), ["a"], "a heading and part of its body is that one");
    }
}

//! A page of git as a tree of sections, and that tree as lines of text.
//!
//! Every magit buffer is one of these. "Unstaged changes" holds files, a file
//! holds hunks, a log holds commits and each of those can be opened onto its own
//! diff — so folding, moving between siblings and "what is the cursor on" are
//! one piece of code whatever the page is about, and a page is only a function
//! that builds a [`Tree`] (see `pages.rs`).
//!
//! No colours are chosen here. A [`Cell`] says what a piece of text *is*, and the
//! app turns that into one of the theme's faces.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::diff::{mark, marks, refine, FileDiff};

/// What a piece of text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Face {
    #[default]
    Plain,
    /// A section's own heading.
    Heading,
    /// Text that is there to be looked past: a count, a label, a date.
    Dim,
    Path,
    /// What happened to a file: `modified`, `new file`, `deleted`.
    Changed,
    Added,
    Removed,
    Hash,
    Branch,
    /// The branch that is checked out.
    Current,
    Remote,
    Tag,
    Author,
    Warn,
    Error,
    /// A key to press, in a line of advice.
    Key,
    /// A line of a diff that is only context, and the heading of a hunk.
    Context,
    Hunk,
    /// One line of a log's graph, by the column it is in.
    Graph(u8),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cell {
    pub text: String,
    pub face: Face,
    /// The changed words of a changed line, in characters of `text`.
    pub words: Option<(usize, usize)>,
}

pub fn cell(text: impl Into<String>, face: Face) -> Cell {
    Cell { text: text.into(), face, words: None }
}

/// What the whole line is, for the band behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Band {
    #[default]
    None,
    Added,
    Removed,
    Hunk,
    /// What the page is of, over everything on it, and the row of buttons under
    /// that. Neither is of a section: the app puts them in.
    Title,
    Actions,
}

/// What a section holds besides other sections.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Body {
    #[default]
    None,
    Rows(Vec<Vec<Cell>>),
    /// The lines of hunk `1` of [`Tree::diffs`]`[0]`.
    Hunk(usize, usize),
    /// Not read yet: opening the section asks git for it.
    Later,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Node {
    /// `file`, `hunk`, `commit`, `unstaged`… The word Lisp knows it by.
    pub kind: &'static str,
    /// The path, hash or branch it is of. What a command about it is given.
    pub value: String,
    pub parent: Option<usize>,
    pub head: Vec<Cell>,
    /// Set at the right edge: a commit's author and age.
    pub margin: Vec<Cell>,
    pub body: Body,
    /// Whether it starts open.
    pub open: bool,
    /// The file it is, or is in, relative to the root.
    pub path: Option<PathBuf>,
    /// The file in [`Tree::diffs`] a `file` section shows.
    pub diff: Option<usize>,
    /// A blank line after it, when it is at the top level.
    pub gap: bool,
    /// Lines that go with the heading, open or closed: what a log's graph draws
    /// between one commit and the next.
    pub trail: Vec<Vec<Cell>>,
    /// Whatever else the app has to know to act on it, which no line shows.
    pub data: Vec<String>,
}

/// Every node, parents before children and in the order they are drawn.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Tree {
    pub nodes: Vec<Node>,
    pub diffs: Vec<FileDiff>,
}

/// One line of the page.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Line {
    /// The section it belongs to; none for a blank line between two.
    pub node: Option<usize>,
    /// 0 for the heading, then the lines of the body from 1.
    pub at: usize,
    pub cells: Vec<Cell>,
    pub margin: Vec<Cell>,
    pub band: Band,
    /// How deep the section is, and whether it is open: `None` when there is
    /// nothing in it to open.
    pub depth: usize,
    pub open: Option<bool>,
}

/// [`Line::at`] of the first line of a [`Node::trail`]: past any body.
pub const TRAIL: usize = 1 << 40;

/// Which sections somebody has opened or closed, by [`Tree::ident`]. It outlives
/// the tree, which is made again on every refresh.
pub type Open = HashMap<String, bool>;

impl Tree {
    pub fn add(&mut self, parent: Option<usize>, node: Node) -> usize {
        self.nodes.push(Node { parent, ..node });
        self.nodes.len() - 1
    }

    pub fn children(&self, of: Option<usize>) -> impl Iterator<Item = usize> + '_ {
        let from = of.map_or(0, |i| i + 1);
        (from..self.nodes.len())
            .take_while(move |&i| of.is_none() || self.nodes[i].parent >= of)
            .filter(move |&i| self.nodes[i].parent == of)
    }

    /// One past the last descendant of `node`.
    pub fn end(&self, node: usize) -> usize {
        (node + 1..self.nodes.len())
            .find(|&i| self.nodes[i].parent.is_none_or(|p| p < node))
            .unwrap_or(self.nodes.len())
    }

    pub fn depth(&self, node: usize) -> usize {
        self.ancestors(node).count() - 1
    }

    /// `node` and everything it is in, innermost first.
    pub fn ancestors(&self, node: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(node), |&i| self.nodes[i].parent)
    }

    /// The name a section keeps from one refresh to the next: what it is and
    /// what it is in, by value. A hunk is its place in the file, so that staging
    /// the first leaves the cursor on what is now the first.
    pub fn ident(&self, node: usize) -> String {
        let mut parts: Vec<String> = self
            .ancestors(node)
            .map(|i| format!("{}:{}", self.nodes[i].kind, self.nodes[i].value))
            .collect();
        parts.reverse();
        parts.join("/")
    }

    pub fn is_open(&self, node: usize, open: &Open) -> bool {
        open.get(&self.ident(node)).copied().unwrap_or(self.nodes[node].open)
    }

    pub fn can_open(&self, node: usize) -> bool {
        self.nodes[node].body != Body::None || self.children(Some(node)).next().is_some()
    }

    /// Put `sub` inside `node`: a commit's diff, read when it was opened.
    pub fn graft(&mut self, node: usize, mut sub: Tree) {
        let at = self.end(node);
        let (many, diffs) = (sub.nodes.len(), self.diffs.len());
        for n in &mut sub.nodes {
            n.parent = Some(n.parent.map_or(node, |p| p + at));
            n.diff = n.diff.map(|d| d + diffs);
            n.gap = false;
            if let Body::Hunk(d, _) = &mut n.body {
                *d += diffs;
            }
        }
        for n in &mut self.nodes[at..] {
            n.parent = n.parent.map(|p| if p >= at { p + many } else { p });
        }
        self.nodes.splice(at..at, sub.nodes);
        self.diffs.append(&mut sub.diffs);
        self.nodes[node].body = Body::None;
    }

    /// The page as lines, with the sections that are closed left closed.
    pub fn lines(&self, open: &Open) -> Vec<Line> {
        let mut out = Vec::new();
        for root in self.children(None) {
            self.flatten(root, 0, open, &mut out);
            if self.nodes[root].gap {
                out.push(Line::default());
            }
        }
        while out.last().is_some_and(|l: &Line| l.node.is_none()) {
            out.pop();
        }
        out
    }

    fn flatten(&self, i: usize, depth: usize, open: &Open, out: &mut Vec<Line>) {
        let node = &self.nodes[i];
        let is_open = self.is_open(i, open);
        out.push(Line {
            node: Some(i),
            at: 0,
            cells: node.head.clone(),
            margin: node.margin.clone(),
            band: if node.kind == "hunk" { Band::Hunk } else { Band::None },
            depth,
            open: self.can_open(i).then_some(is_open),
        });
        let row = |at: usize, cells: Vec<Cell>, band: Band| Line {
            node: Some(i),
            at,
            cells,
            band,
            depth,
            ..Default::default()
        };
        out.extend(node.trail.iter().enumerate().map(|(n, r)| row(TRAIL + n, r.clone(), Band::None)));
        if !is_open {
            return;
        }
        match &node.body {
            Body::None | Body::Later => {}
            Body::Rows(rows) => {
                out.extend(rows.iter().enumerate().map(|(n, r)| row(n + 1, r.clone(), Band::None)));
            }
            Body::Hunk(diff, hunk) => {
                let body = &self.diffs[*diff].hunks[*hunk].body;
                let lines: Vec<&str> = body.lines().skip(1).collect();
                let words = refine(&lines);
                let marks = marks(body);
                out.extend(lines.iter().enumerate().map(|(n, text)| {
                    let (face, band) = match mark(text, marks) {
                        Some(b'+') => (Face::Added, Band::Added),
                        Some(b'-') => (Face::Removed, Band::Removed),
                        _ => (Face::Context, Band::None),
                    };
                    let cells = vec![Cell { text: text.to_string(), face, words: words[n] }];
                    row(n + 1, cells, band)
                }));
            }
        }
        for child in self.children(Some(i)) {
            self.flatten(child, depth + 1, open, out);
        }
    }

    /// Show `node`'s insides to `level` deep, as Magit's 1–4 do: 1 is its heading
    /// alone, 2 what is in it, 3 and 4 the ones in those.
    pub fn show_level(&self, node: usize, level: usize, open: &mut Open) {
        for i in node..self.end(node) {
            if self.can_open(i) {
                open.insert(self.ident(i), self.depth(i) + 1 - self.depth(node) < level);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(kind: &'static str, value: &str, open: bool) -> Node {
        Node {
            kind,
            value: value.into(),
            head: vec![cell(format!("{kind} {value}"), Face::Plain)],
            open,
            gap: true,
            ..Default::default()
        }
    }

    /// unstaged > (a > (0, 1), b), then a stash not read yet.
    fn tree() -> Tree {
        let mut t = Tree::default();
        let u = t.add(None, node("unstaged", "", true));
        let a = t.add(Some(u), node("file", "a", false));
        t.add(Some(a), node("hunk", "0", true));
        t.add(Some(a), node("hunk", "1", true));
        t.add(Some(u), node("file", "b", false));
        t.add(None, Node { body: Body::Later, ..node("stash", "stash@{0}", false) });
        t
    }

    fn text(t: &Tree, open: &Open) -> Vec<String> {
        t.lines(open).iter().map(|l| l.cells.iter().map(|c| c.text.as_str()).collect()).collect()
    }

    #[test]
    fn a_closed_section_is_its_heading() {
        let (t, mut open) = (tree(), Open::new());
        assert_eq!(text(&t, &open), ["unstaged ", "file a", "file b", "", "stash stash@{0}"]);
        open.insert(t.ident(1), true);
        assert_eq!(text(&t, &open)[1..5], ["file a", "hunk 0", "hunk 1", "file b"]);
    }

    #[test]
    fn a_level_opens_that_far_and_closes_the_rest() {
        let (t, mut open) = (tree(), Open::new());
        t.show_level(0, 3, &mut open);
        assert_eq!(text(&t, &open).len(), 7);
        t.show_level(0, 1, &mut open);
        assert_eq!(text(&t, &open), ["unstaged ", "", "stash stash@{0}"]);
    }

    #[test]
    fn what_is_read_later_goes_in_where_it_belongs() {
        let mut t = tree();
        let mut sub = Tree::default();
        let f = sub.add(None, node("file", "z", true));
        sub.add(Some(f), node("hunk", "0", true));
        t.graft(4, sub.clone());
        assert_eq!(t.nodes[5].parent, Some(4));
        assert_eq!(t.nodes[6].parent, Some(5));
        assert_eq!((t.nodes[7].kind, t.nodes[7].parent), ("stash", None));
        t.graft(7, sub);
        assert_eq!(t.ident(9), "stash:stash@{0}/file:z/hunk:0");
        assert_eq!(t.children(Some(0)).collect::<Vec<_>>(), [1, 4]);
        assert!(t.can_open(7));
    }
}

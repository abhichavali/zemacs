//! How a line of a magit page is drawn: which of its cells are chips, what stands at
//! the right edge, what is a card, what a click does.
//!
//! The *text* of a page is `crates/git`'s, and it is what is searched, copied and
//! tested: "modified   src/lib.rs  +6 −1". What is put in here are the words there are
//! to click, and "untracked" before a file that is. The rest is as it was. A word is drawn
//! as a letter on a chip, a count as a number at the edge, by the looks a sheet's
//! cells have (`crates/core/src/page.rs`), so everything the keys do is the same.
//!
//! Nor is it said here how big, how strong or on what ground anything is. A cell says
//! that it is a hash, a row that it is a heading, and `crates/core/src/page_style.rs`
//! says what those look like, for these pages and all others. What is left for this
//! file is which is which, what goes in a column or to the edge, and the colours that
//! mean something: what happened to a file, whose branch it is ([`ink`]).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;

use zemacs_core::overlay::Align;
use zemacs_core::page::Trim;
use zemacs_core::page_style::{CellRole as Is, RowRole as Row};
use zemacs_core::{FileKinds, HlKind, OverlayEdit, PageCell, PageRow, RowLook};
use zemacs_git::tree::TRAIL;
use zemacs_git::{Band, Body, Cell, Face, Line};

use super::view::{Colours, View};

/// How many columns the fold marks take, at the left of every line: a chevron, or
/// nothing. In the text because a page is not a document with a gutter, and on
/// every line so that a diff's columns line up in it.
const MARGIN: usize = 2;

/// Below this many columns there is no gutter of line numbers.
const NARROW: usize = 64;

/// The card of what is said about the page as a whole. Every other is a section's.
const NOTE: u32 = u32::MAX;

/// Draws the lines of one page, top to bottom, and remembers what the last one was in.
pub(super) struct Pen<'a> {
    cols: usize,
    /// What has which icon: dired's table, as the tabs and the pickers read it.
    kinds: &'a FileKinds,
    node: Option<usize>,
    at: Place,
    /// The numbers the next line of the hunk has, before and after; the next line of
    /// the file, in a blame.
    next: (u32, u32),
}

/// What is the same for all the lines of one section.
#[derive(Clone, Default)]
struct Place {
    /// [`View::key`] but for the line: thousands of lines are one hunk's.
    name: DefaultHasher,
    card: u32,
    part: u32,
    tone: Option<HlKind>,
    inset: u8,
    digits: (u8, u8),
}

impl<'a> Pen<'a> {
    /// For a page `cols` wide.
    pub fn new(cols: usize, kinds: &'a FileKinds) -> Self {
        Pen { cols, kinds, node: None, at: Place::default(), next: (0, 0) }
    }

    /// Whether a page `was` wide has to be drawn again when it is `now` wide. What
    /// is at its edges is the renderer's; what goes and comes is said here.
    pub fn differs(was: usize, now: usize) -> bool {
        let kind = |w: usize| (w < NARROW, w / 12);
        kind(was) != kind(now)
    }

    fn enter(&mut self, view: &View, node: usize) {
        let t = &view.tree;
        let mut name = DefaultHasher::new();
        t.ident(node).hash(&mut name);
        let mut at = Place { name, ..Place::default() };
        let is = |i: usize, kinds: &[&str]| kinds.contains(&t.nodes[i].kind);
        let up: Vec<usize> = t.ancestors(node).collect();
        // A diff inside of a callout stays a part of it.
        let call = up.iter().copied().find(|&i| is(i, &["sequence", "bisect"]));
        let open = |i: usize| t.can_open(i) && t.is_open(i, &view.open) && t.nodes[i].body != Body::Later;
        let holds = |i: usize| (is(i, &["file"]) && t.nodes[i].diff.is_some() || is(i, &["process"])) && open(i);
        let card = call.or_else(|| up.iter().copied().find(|&i| holds(i)));
        at.card = card.map_or(0, |i| i as u32 + 1);
        at.tone = call.map(|_| HlKind::Warning);
        if let (Body::Hunk(d, _), Some(_)) = (&t.nodes[node].body, card) {
            at.part = node as u32 + 1;
            if self.cols >= NARROW {
                let last = t.diffs[*d].hunks.iter().rev().find_map(|h| numbers(&h.header).map(|n| (n, h.body.lines().count() as u32)));
                let most = last.map_or(0, |((a, b), many)| a.max(b) + many);
                let wide = if most == 0 { 0 } else { most.to_string().len() as u8 };
                at.digits = (wide, wide);
            }
        }
        if view.kind() == "blame" {
            let all: usize = t.nodes.iter().map(|n| if let Body::Rows(r) = &n.body { r.len() } else { 0 }).sum();
            at.digits = (0, all.to_string().len() as u8);
        }
        // In as far as it is inside of something that is a line itself.
        let whole = up.iter().copied().find(|&i| !is(i, &["hunk"])).unwrap_or(node);
        let within = t.ancestors(whole).skip(1).filter(|&i| is(i, &["commit", "stash", "branch", "tag", "file"])).count();
        at.inset = (2 * within) as u8;
        (self.node, self.at) = (Some(node), at);
    }

    /// `line` as a row. `colours` are those of a line of code in its own language.
    pub fn row(&mut self, view: &View, line: &Line, colours: Option<Colours>) -> PageRow {
        let Some(node) = line.node else { return self.apart(view, line) };
        if self.node != Some(node) {
            self.enter(view, node);
        }
        let mut name = self.at.name.clone();
        line.at.hash(&mut name);
        // Zero is "nothing" and a negative key is a row to avoid.
        let key = ((name.finish() >> 1) as i64).max(1);

        let n = &view.tree.nodes[node];
        let base = RowLook { card: self.at.card, part: self.at.part, inset: self.at.inset, tone: self.at.tone, ..Default::default() };
        let mut row = match (n.kind, line.at) {
            (_, at) if at >= TRAIL => trail(line),
            ("hunk", 0) => hunk_head(view, node, line),
            ("hunk", _) | ("chunk", 1..) => self.code(view, node, line, colours),
            ("file", _) => file(line, base.card != 0, n.path.as_deref(), self.kinds),
            ("chunk", _) => commit(line, Is::Small, Row::Part),
            ("message", 0) => self.title(line),
            ("message", _) => self.prose(line),
            ("process", 0) => process(line, base.card != 0),
            ("process", _) => row(Row::Code, std::iter::once(blank()).chain(line.cells.iter().map(mono)).collect()),
            ("sequence" | "bisect", 0) => {
                let heading = |c: &Cell| PageCell::of(Is::Heading, &c.text).face(Some(HlKind::Warning)).cut(Trim::Back);
                row(Row::Title, std::iter::once(chevron(line)).chain(line.cells.iter().map(heading)).collect())
            }
            ("sequence" | "bisect", _) => advice(line),
            _ if is_field(line) => field(view, line),
            ("stat", _) => heading(view, line, Is::Heading),
            _ if view.kind() == "diff" && line.depth == 0 => heading(view, line, Is::Title),
            _ if line.cells.first().is_some_and(|c| c.face == Face::Heading) => heading(view, line, Is::Heading),
            ("branch" | "tag", _) if view.kind() == "refs" => branch(line),
            ("commit", _) if view.kind() == "reflog" => reflog(line),
            ("stash", _) if view.kind() == "stash" => self.title(line),
            ("commit" | "stash" | "branch" | "tag", _) => commit(line, Is::Text, Row::Item),
            _ => row(Row::Item, std::iter::once(blank()).chain(line.cells.iter().map(|c| said(c, Is::Text))).collect()),
        };
        let l = row.look;
        row.look = RowLook { card: base.card, part: base.part, inset: base.inset, tone: base.tone, ..l };
        // The first thing on the line that is not its chevron.
        if let Some(cell) = row.cells.iter_mut().skip(1).find(|c| !c.text.trim().is_empty()) {
            cell.home = true;
        }
        PageRow { key: if l.skip { 0 } else { key }, ..row }
    }

    /// A line that is of no section: the page's title, its buttons, a gap.
    fn apart(&self, view: &View, line: &Line) -> PageRow {
        let start = std::iter::once(blank());
        match line.band {
            Band::Title => {
                let cell = |c: &Cell| match c.face {
                    Face::Heading => PageCell::of(Is::Title, &c.text).cut(Trim::Back),
                    Face::Path => PageCell::of(Is::Faint, &c.text).right(1),
                    Face::Branch => chip(&c.text, c.face),
                    _ => PageCell::of(Is::Quiet, &c.text),
                };
                let look = RowLook { skip: true, ..Row::Title.look() };
                PageRow { key: 0, look, cells: start.chain(line.cells.iter().map(cell)).collect() }
            }
            Band::Actions => {
                let button = |&(key, label, command): &(&str, &str, &'static str)| {
                    let label = PageCell::of(Is::Note, format!(" {label}")).click(command);
                    [PageCell::of(Is::Key, key).click(command), label, PageCell::of(Is::Text, "   ")]
                };
                row(Row::Actions, start.chain(actions(view.kind()).iter().flat_map(button)).collect())
            }
            Band::Hunk => {
                let done = PageCell::new("   ").face(Some(HlKind::GitAdded)).icon(zemacs_lisp::icon_file("check"));
                let cell = |c: &Cell| match c.face {
                    Face::Heading => PageCell::of(Is::Heading, &c.text),
                    _ => PageCell::of(Is::Quiet, &c.text).cut(Trim::Back),
                };
                let row = row(Row::Notice, start.chain([done]).chain(line.cells.iter().map(cell)).collect());
                PageRow { look: RowLook { card: NOTE, ..row.look }, ..row }
            }
            _ => row(Row::Gap, Vec::new()),
        }
    }

    /// Whether `many` letters of a `role` are all there on a line of this page. On the
    /// grid they always are, as the line goes on under itself.
    fn fits(&self, many: usize, role: Is) -> bool {
        // A letter of the editor's own face at full size is nine tenths of a column,
        // or a little less.
        let ui = usize::from(role.style().ui);
        ui == 0 || many * ui * 9 < self.cols * 1000
    }

    /// What a page is of, when that is a line of git's and may be long: as big as it
    /// can be and still be all there.
    fn title(&self, line: &Line) -> PageRow {
        let many = line.cells.iter().map(|c| c.text.chars().count()).sum::<usize>();
        let (role, is) = match () {
            _ if self.fits(many, Is::Title) => (Some(Is::Title), Row::Title),
            _ if self.fits(many, Is::Heading) => (Some(Is::Heading), Row::Title),
            _ => (None, Row::Subject),
        };
        let cell = |c: &Cell| {
            let cell = role.map_or_else(|| PageCell::new(&c.text).bold(), |role| PageCell::of(role, &c.text));
            if c.face == Face::Hash { cell.dim(Is::Hash.style().dim) } else { cell }
        };
        let mut cells: Vec<_> = std::iter::once(blank()).chain(line.cells.iter().map(cell)).collect();
        if role.is_some() {
            cells.extend(edge(&line.margin));
        }
        row(is, cells)
    }

    /// A line of a commit's message. In the editor's own face when it fits, and in the
    /// coding font when it would not, or when it is an example and wants its columns.
    fn prose(&self, line: &Line) -> PageRow {
        let text: String = line.cells.iter().map(|c| c.text.as_str()).collect();
        let columns = text.starts_with("    ") || text.starts_with('\t') || text.trim_end().contains("   ");
        let (role, is) = match () {
            _ if text.is_empty() => (Is::Prose, Row::Blank),
            _ if !columns && self.fits(text.chars().count(), Is::Prose) => (Is::Prose, Row::Prose),
            _ => (Is::Written, Row::Body),
        };
        row(is, std::iter::once(blank()).chain(line.cells.iter().map(|c| PageCell::of(role, &c.text))).collect())
    }

    /// A line of code: of a hunk with its two numbers, of a blame with its one.
    fn code(&mut self, view: &View, node: usize, line: &Line, colours: Option<Colours>) -> PageRow {
        if let (1, Body::Hunk(d, h)) = (line.at, &view.tree.nodes[node].body) {
            self.next = numbers(&view.tree.diffs[*d].hunks[*h].header).unwrap_or((0, 0));
        }
        let mut cells = vec![blank()];
        for c in &line.cells {
            match &colours {
                Some(runs) => cells.extend(code(c, runs)),
                None => cells.push(PageCell::new(&c.text).face(ink(c.face))),
            }
        }
        let aside = line.cells.first().is_some_and(|c| c.text.starts_with('\\'));
        let ((old, new), ground) = match line.band {
            Band::Added => ((0, self.next.1), Some(HlKind::DiffAdded)),
            Band::Removed => ((self.next.0, 0), Some(HlKind::DiffRemoved)),
            _ if aside => ((0, 0), None),
            _ => (self.next, None),
        };
        if view.kind() == "blame" {
            // Every line of the file is here, in order.
            self.next.1 += 1;
            let look = RowLook { numbers: (0, self.next.1), digits: self.at.digits, ..Row::Code.look() };
            return PageRow { key: 0, cells, look };
        }
        self.next = (self.next.0 + u32::from(old > 0), self.next.1 + u32::from(new > 0));
        let numbers = if self.at.digits.0 > 0 { (old, new) } else { (0, 0) };
        PageRow { key: 0, cells, look: RowLook { ground, numbers, digits: self.at.digits, ..Row::Code.look() } }
    }
}

/// What there is to press on a page, by the kind of it: the keys are magit's own.
fn actions(kind: &str) -> &'static [(&'static str, &'static str, &'static str)] {
    match kind {
        "status" => &[
            ("s", "Stage", "magit-stage"),
            ("u", "Unstage", "magit-unstage"),
            ("c", "Commit", "magit-commit"),
            ("P", "Push", "magit-push"),
            ("F", "Pull", "magit-pull"),
            ("b", "Branch", "magit-branch"),
            ("l", "Log", "magit-log"),
            ("?", "All", "magit-dispatch"),
        ],
        "revision" => &[
            ("A", "Cherry-pick", "magit-cherry-pick"),
            ("V", "Revert", "magit-revert"),
            ("t", "Tag", "magit-tag"),
            ("y b", "Copy the hash", "magit-copy-buffer-revision"),
            ("q", "Back", "magit-quit"),
        ],
        "stash" => &[("z", "Stash", "magit-stash"), ("q", "Back", "magit-quit")],
        _ => &[],
    }
}

/// What a sequence's own keys do.
fn command_of(key: &str) -> Option<&'static str> {
    Some(match key {
        "m m" => "magit-merge-commit",
        "m a" => "magit-merge-abort",
        "r r" => "magit-rebase-continue",
        "r s" => "magit-rebase-skip",
        "r a" => "magit-rebase-abort",
        "A A" | "V V" => "magit-sequence-continue",
        "A s" | "V s" => "magit-sequence-skip",
        "A a" | "V a" => "magit-sequence-abort",
        "w w" => "magit-am-continue",
        "w s" => "magit-am-skip",
        "w a" => "magit-am-abort",
        "B g" => "magit-bisect-good",
        "B b" => "magit-bisect-bad",
        "B k" => "magit-bisect-skip",
        "B r" => "magit-bisect-reset",
        _ => return None,
    })
}

// ------------------------------------------------------------------ the rows

fn row(is: Row, cells: Vec<PageCell>) -> PageRow {
    PageRow { key: 0, cells, look: is.look() }
}

fn blank() -> PageCell {
    PageCell::new(" ".repeat(MARGIN))
}

fn chevron(line: &Line) -> PageCell {
    let icon = match line.open {
        Some(true) => "chevron-down",
        Some(false) => "chevron-right",
        None => return blank(),
    };
    match zemacs_lisp::icon_file(icon) {
        Some(path) => blank().as_a(Is::Fold).icon(Some(path)).click("magit-toggle"),
        None => PageCell::of(Is::Fold, if line.open == Some(true) { "v " } else { "> " }).click("magit-toggle"),
    }
}

/// Nothing on the screen, and in the text all the same.
fn hidden(text: &str) -> PageCell {
    PageCell::new(text).shown("")
}

fn mono(c: &Cell) -> PageCell {
    PageCell::new(&c.text).face(ink(c.face))
}

/// What a line says, at the size of `role`, and quieter where git's page has it so.
fn said(c: &Cell, role: Is) -> PageCell {
    let role = match (c.face, role) {
        (Face::Dim, Is::Small) => Is::Note,
        (Face::Dim, _) => Is::Quiet,
        _ => role,
    };
    PageCell::of(role, &c.text).face(ink(c.face)).cut(Trim::Back)
}

/// What happened to a thing: a letter where its text has a word, which is as wide in
/// every row and leaves the line to the name.
fn mark(text: impl Into<String>, letter: impl Into<String>, kind: Option<HlKind>) -> PageCell {
    PageCell::of(if kind.is_some() { Is::Mark } else { Is::Count }, text).shown(letter).face(kind).bold().wide(3)
}

/// How many there are.
fn tally(text: &str, shown: &str) -> PageCell {
    PageCell::of(Is::Count, text).shown(shown)
}

/// A name on a block of its own colour.
fn chip(text: &str, face: Face) -> PageCell {
    let shown = text.trim();
    let cell = PageCell::of(Is::Ref, text).face(ink(face));
    let cell = if shown == text { cell } else { cell.shown(shown) };
    if face == Face::Current { cell.bold() } else { cell }
}

/// The theme's face for what a piece of text is, where it has a colour of its own.
pub(super) fn ink(f: Face) -> Option<HlKind> {
    const COLUMNS: [HlKind; 6] =
        [HlKind::Function, HlKind::String, HlKind::Number, HlKind::Keyword, HlKind::Type, HlKind::Constant];
    Some(match f {
        Face::Changed => HlKind::GitChanged,
        Face::Added => HlKind::GitAdded,
        Face::Removed => HlKind::GitRemoved,
        Face::Branch | Face::Current => HlKind::Function,
        Face::Remote => HlKind::String,
        Face::Tag => HlKind::Number,
        Face::Warn => HlKind::Warning,
        Face::Error => HlKind::Error,
        Face::Graph(n) => COLUMNS[n as usize % COLUMNS.len()],
        _ => return None,
    })
}

/// The author, the age: what stands at the right edge of a line about a commit.
fn edge(margin: &[Cell]) -> impl Iterator<Item = PageCell> + '_ {
    margin.iter().map(move |c| {
        // One with nothing in it, as a tag has no author, still has its column.
        let blank = c.text.trim().is_empty();
        // And one that is copied, or searched, is a word of its own.
        let cell = PageCell::new(format!("  {}", c.text.trim())).shown(if blank { " " } else { c.text.trim() });
        match c.face {
            Face::Author => cell.as_a(Is::Author).wide(14).right(5),
            _ => cell.as_a(Is::When).wide(7).place(Align::Right).right(9),
        }
    })
}

fn is_name(face: Face) -> bool {
    matches!(face, Face::Branch | Face::Current | Face::Remote | Face::Tag)
}

/// A line with a commit on it: its graph, the names on it, its subject; and at the
/// edge the hash, who and when, of which the narrowest page keeps only when.
fn commit(line: &Line, role: Is, is: Row) -> PageRow {
    let mut cells = vec![chevron(line)];
    let mut hashed = false;
    for c in &line.cells {
        let blank = c.text.trim().is_empty();
        let next = match c.face {
            Face::Hash if c.text.starts_with("stash@") => chip(&c.text, Face::Plain),
            Face::Hash => {
                hashed = true;
                // A blame's are longer than a log's, and the column is as wide.
                let short: String = c.text.trim().chars().take(7).collect();
                PageCell::of(Is::Hash, &c.text).shown(short).wide(6).right(3)
            }
            Face::Graph(_) => PageCell::of(Is::Graph, &c.text).face(ink(c.face)),
            // What was between the hash and the rest.
            _ if blank && hashed && cells.iter().filter(|c| c.text.trim().is_empty()).count() == 1 => hidden(&c.text),
            _ if blank => PageCell::of(Is::Text, &c.text),
            f if is_name(f) => chip(&c.text, f),
            Face::Changed => chip(&c.text, Face::Changed).wide(8),
            Face::Added | Face::Removed => PageCell::of(Is::Name, &c.text).face(ink(c.face)).wide(2),
            _ => said(c, role),
        };
        cells.push(next);
    }
    cells.extend(edge(&line.margin));
    row(is, cells)
}

/// What a log's graph draws between two commits: the lines and no words.
fn trail(line: &Line) -> PageRow {
    let mut cells = vec![blank()];
    cells.extend(line.cells.iter().map(|c| match c.face {
        Face::Graph(_) => PageCell::of(Is::Graph, &c.text).face(ink(c.face)),
        _ => hidden(&c.text),
    }));
    row(Row::Trail, cells)
}

/// The name of a section, and how many things are in it.
fn heading(view: &View, line: &Line, role: Is) -> PageRow {
    let mut cells = vec![if role == Is::Title { blank() } else { chevron(line) }];
    for c in &line.cells {
        let count = c.text.trim().strip_prefix('(').and_then(|t| t.split_once(')'));
        let next = match (c.face, count) {
            (Face::Heading, _) => PageCell::of(role, &c.text).cut(Trim::Back),
            (Face::Dim, Some((n, rest))) if n.bytes().all(|b| b.is_ascii_digit()) => {
                let at = c.text.find(')').map_or(c.text.len(), |i| i + 1);
                cells.push(PageCell::of(Is::Text, &c.text[..1]));
                cells.push(tally(&c.text[1..at], n));
                if rest.is_empty() {
                    continue;
                }
                PageCell::of(Is::Faint, &c.text[at..]).cut(Trim::Back)
            }
            (f, _) if is_name(f) => {
                let lead = c.text.len() - c.text.trim_start().len();
                if lead > 0 {
                    cells.push(PageCell::of(Is::Text, &c.text[..lead]));
                }
                chip(&c.text[lead..], f)
            }
            (Face::Added | Face::Removed, _) if matches!(c.text.trim(), "+0" | "−0") => hidden(&c.text),
            (Face::Added | Face::Removed, _) => PageCell::of(Is::Text, &c.text).face(ink(c.face)),
            _ => PageCell::of(Is::Quiet, &c.text),
        };
        cells.push(next);
    }
    // Of the sections that can be staged whole, or taken back.
    if view.kind() == "status" && line.depth == 0 {
        let kind = line.node.map_or("", |n| view.tree.nodes[n].kind);
        let does = match kind {
            "untracked" | "unstaged" => Some(("Stage all", "magit-stage")),
            "staged" => Some(("Unstage all", "magit-unstage")),
            _ => None,
        };
        if let Some((label, command)) = does {
            cells.push(PageCell::new(" "));
            cells.push(button(label, command));
        }
    }
    row(if role == Is::Title { Row::Title } else { Row::Heading }, cells)
}

/// A word to click, at the right edge, that is out of the way until it is wanted.
fn button(label: &str, command: &'static str) -> PageCell {
    PageCell::of(Is::Button, label).right(2).click(command)
}

/// Whether a line is a name and a value: `Merge:  origin/main …`, `Author: …`.
fn is_field(line: &Line) -> bool {
    line.cells.first().is_some_and(|c| c.face == Face::Dim && (c.text.trim_end().ends_with(':') || c.text == "Commit "))
}

fn field(view: &View, line: &Line) -> PageRow {
    let page = view.kind();
    let mut cells = vec![blank()];
    for (i, c) in line.cells.iter().enumerate() {
        let next = match c.face {
            Face::Dim if i == 0 => {
                let label = c.text.trim_end().trim_end_matches(':');
                PageCell::of(Is::Label, &c.text).shown(label).wide(6)
            }
            Face::Hash => {
                let short: String = c.text.trim().chars().take(8).collect();
                let cell = PageCell::of(Is::Ref, &c.text).shown(short);
                if page == "revision" && c.text.len() == 40 { cell.click("magit-copy-buffer-revision") } else { cell }
            }
            Face::Current if page == "status" => chip(&c.text, c.face).click("magit-branch"),
            Face::Warn => {
                let (lead, word) = c.text.split_at(c.text.len() - c.text.trim_start().len());
                if !lead.is_empty() {
                    cells.push(PageCell::of(Is::Text, lead));
                }
                cells.push(chip(word.trim_end(), c.face));
                PageCell::of(Is::Text, &word[word.trim_end().len()..])
            }
            f if is_name(f) => chip(&c.text, f),
            Face::Author => {
                let at = c.text.find(" <").unwrap_or(c.text.len());
                cells.push(PageCell::of(Is::Text, &c.text[..at]));
                if at == c.text.len() {
                    continue;
                }
                PageCell::of(Is::Faint, &c.text[at..]).cut(Trim::Back)
            }
            _ if c.text.trim().is_empty() => PageCell::new(&c.text).wide(1),
            Face::Dim => PageCell::of(Is::Faint, &c.text).cut(Trim::Back),
            _ => PageCell::of(Is::Quiet, &c.text).cut(Trim::Back),
        };
        cells.push(next);
        // How far it is from what is here, right behind its name.
        if is_name(c.face) {
            cells.extend(line.margin.iter().map(|m| PageCell::of(Is::Stat, &m.text).face(ink(m.face)).bold()));
        }
    }
    row(Row::Field, cells)
}

/// What to do about something half done: its keys can be clicked, and what is said
/// of each belongs to it.
fn advice(line: &Line) -> PageRow {
    let mut cells = vec![blank()];
    let mut last = None;
    for c in &line.cells {
        let next = match c.face {
            Face::Key => {
                last = command_of(&c.text);
                let key = PageCell::of(Is::Key, &c.text);
                match last {
                    Some(command) => key.click(command),
                    None => key,
                }
            }
            Face::Dim if c.text == ", " => PageCell::of(Is::Text, &c.text).shown("   "),
            Face::Dim => {
                let shown = c.text.trim_end().trim_end_matches(',');
                match last.take() {
                    Some(command) => PageCell::of(Is::Note, &c.text).shown(shown).click(command),
                    None => PageCell::of(Is::Note, &c.text),
                }
            }
            Face::Hash => PageCell::of(Is::Hash, &c.text),
            _ => PageCell::of(Is::Text, &c.text).cut(Trim::Back),
        };
        cells.push(next);
        // What the comma was for.
        if c.face == Face::Dim && c.text.ends_with(", ") && c.text != ", " {
            cells.push(PageCell::new(" ").wide(2));
        }
    }
    row(Row::Item, cells)
}

/// What happened to a file, its kind, its directory and its name, and at the edge how
/// much of it is different.
fn file(line: &Line, head: bool, path: Option<&Path>, kinds: &FileKinds) -> PageRow {
    let mut cells = vec![chevron(line)];
    let icon = |cell: PageCell| {
        let kind = kinds.of(&path.unwrap_or(Path::new("")).to_string_lossy());
        cell.icon(kind.map(|k| k.icon.clone()).or_else(|| zemacs_lisp::icon_file("file"))).as_a(Is::Icon).wide(3).place(Align::Center)
    };
    let what = line.cells.first().filter(|c| c.face != Face::Path);
    match what {
        Some(c) => {
            let word = c.text.trim_end();
            let kind = match word {
                "new file" => "A".into(),
                w => w.chars().next().map(|c| c.to_ascii_uppercase().to_string()).unwrap_or_default(),
            };
            cells.push(mark(word, kind, ink(c.face)));
            cells.push(icon(PageCell::new(&c.text[word.len()..])));
        }
        // git's line for one says no more than its name. The word goes in, so that it
        // is found by a search and the name is in line with the others.
        None => {
            cells.push(mark("untracked", "?", None));
            cells.push(icon(PageCell::new("  ")));
        }
    }
    for c in line.cells.iter().skip(usize::from(what.is_some())) {
        let next = match c.face {
            Face::Path => {
                let at = c.text.trim_end_matches('/').rfind('/').map_or(0, |i| i + 1);
                if at > 0 {
                    cells.push(PageCell::of(Is::Place, &c.text[..at]).cut(Trim::Front));
                }
                PageCell::of(Is::Name, &c.text[at..]).cut(Trim::Back)
            }
            // The count of what is gone has less in front of it when there is one of
            // what is new.
            Face::Added | Face::Removed => {
                let shown = c.text.trim();
                let wide = shown.chars().count().max(4);
                PageCell::of(Is::Stat, &c.text).shown(shown).face(ink(c.face)).wide(wide).place(Align::Right).right(9)
            }
            _ if c.text.trim() == "binary" => PageCell::of(Is::Faint, &c.text).shown("binary").right(9),
            _ => PageCell::of(Is::Place, &c.text).cut(Trim::Front),
        };
        cells.push(next);
    }
    row(if head { Row::Head } else { Row::Item }, cells)
}

/// Where a hunk is: the function it is in, and the numbers git gives it at the edge.
fn hunk_head(view: &View, node: usize, line: &Line) -> PageRow {
    let mut cells = vec![chevron(line)];
    let named = line.cells.get(1).is_some_and(|c| !c.text.trim().is_empty());
    for (i, c) in line.cells.iter().enumerate() {
        let next = match i {
            0 if named => PageCell::of(Is::Faint, &c.text).right(1),
            0 => PageCell::of(Is::Faint, &c.text),
            _ => PageCell::of(Is::Note, &c.text).cut(Trim::Back),
        };
        cells.push(next);
    }
    let first = view.tree.nodes[node].value == "0";
    let diff = match &view.tree.nodes[node].body {
        Body::Hunk(d, _) => Some(&view.tree.diffs[*d]),
        _ => None,
    };
    use zemacs_git::diff::Side;
    let does = match diff.map(|d| d.side) {
        Some(Side::Unstaged) => Some(button("Stage", "magit-stage")),
        Some(Side::Staged) => Some(button("Unstage", "magit-unstage")),
        _ => None,
    };
    cells.extend(does.into_iter().flat_map(|b| [PageCell::new("  ").right(1), b]));
    let row = row(Row::Part, cells);
    // The first has the head of the card over it.
    PageRow { look: RowLook { rule: row.look.rule && !first, ..row.look }, ..row }
}

/// A branch or a tag: its name in a column, where it stands to its upstream, and what
/// its last commit says.
fn branch(line: &Line) -> PageRow {
    let mut cells = vec![chevron(line)];
    for (i, c) in line.cells.iter().enumerate() {
        let next = match (i, c.face) {
            (0, _) if c.text.trim().is_empty() => PageCell::new(&c.text),
            (0, _) => PageCell::new(&c.text).face(Some(HlKind::Accent)).icon(zemacs_lisp::icon_file("check")),
            (1, f) => {
                let wide = (c.text.chars().count() * 4 / 5).max(14);
                let cell = PageCell::of(Is::Text, &c.text).shown(c.text.trim_end()).wide(wide);
                if f == Face::Current { cell.bold() } else { cell }
            }
            (_, Face::Hash) => PageCell::of(Is::Hash, &c.text).shown(c.text.trim()).wide(6).right(3),
            (_, f) if is_name(f) => chip(&c.text, f),
            (_, Face::Error) => chip(&c.text, Face::Error),
            (_, Face::Changed) => {
                let shown = c.text.trim().replace("ahead ", "↑").replace("behind ", "↓").replace(',', "");
                PageCell::of(Is::Note, &c.text).shown(format!(" {shown}  ")).bold()
            }
            _ => PageCell::of(Is::Quiet, &c.text).cut(Trim::Back),
        };
        cells.push(next);
    }
    cells.extend(edge(&line.margin));
    row(Row::Item, cells)
}

fn reflog(line: &Line) -> PageRow {
    let mut cells = vec![chevron(line)];
    for (i, c) in line.cells.iter().enumerate() {
        let shown = c.text.trim();
        let next = match i {
            0 => PageCell::of(Is::Hash, &c.text).shown(shown).wide(6).right(3),
            1 => PageCell::of(Is::Faint, &c.text).shown(shown).wide(11),
            2 => chip(&c.text, c.face).wide(15),
            _ => said(c, Is::Text),
        };
        cells.push(next);
    }
    cells.extend(edge(&line.margin));
    row(Row::Item, cells)
}

/// A git command that has been run: whether it worked, what it was, how long it took.
fn process(line: &Line, head: bool) -> PageRow {
    let mut cells = vec![chevron(line)];
    for c in &line.cells {
        let next = match c.face {
            Face::Dim if c.text.trim() == "0" => {
                PageCell::new(&c.text).face(Some(HlKind::GitAdded)).icon(zemacs_lisp::icon_file("check")).wide(4)
            }
            Face::Warn => chip(&c.text, c.face).shown("running"),
            Face::Error => chip(&c.text, c.face).wide(4),
            Face::Heading => PageCell::new(format!(" {}", c.text)).cut(Trim::Back),
            _ if c.text.trim_start().starts_with("x ") => {
                let label = c.text.trim_start();
                cells.push(PageCell::new("  "));
                cells.push(PageCell::of(Is::Key, "x").click("magit-discard"));
                PageCell::of(Is::Note, &label[1..]).click("magit-discard")
            }
            _ => PageCell::of(Is::When, &c.text).shown(c.text.trim()).right(9),
        };
        cells.push(next);
    }
    row(if head { Row::Head } else { Row::Item }, cells)
}

// ------------------------------------------------------------- a message

/// A message git is waiting for, as it is being written: its subject larger than the
/// rest, and what git says under it as a page would say it. All of it is still the
/// file, and in the coding font wherever somebody writes, since what is being counted
/// there is columns.
pub(super) fn message(text: &str) -> Vec<PageRow> {
    let mut rows = Vec::new();
    let (mut subject, mut noted) = (false, false);
    for (n, line) in text.split('\n').enumerate() {
        // Under this is a diff, as long as it likes, that git takes off again.
        if line.starts_with("# ------------------------ >8") {
            break;
        }
        let Some(said) = line.strip_prefix('#') else {
            let is = !subject && (n == 0 || !line.is_empty());
            subject |= !line.is_empty();
            let cell = PageCell::new(line);
            rows.push(if is { row(Row::Subject, vec![cell.bold()]) } else { row(Row::Body, vec![cell]) });
            continue;
        };
        let is = match std::mem::replace(&mut noted, true) {
            true if said.trim().is_empty() => Row::Blank,
            true => Row::Prose,
            false => Row::Remark,
        };
        rows.push(row(is, remark(said)));
    }
    rows
}

/// What git says in one line of its own part, after the `#`.
fn remark(said: &str) -> Vec<PageCell> {
    let small = |t: &str| PageCell::of(Is::Note, t).cut(Trim::Back);
    if let Some(file) = said.strip_prefix('\t') {
        let (word, path) = match file.split_once(":  ") {
            Some((word, _)) => file.split_at(word.len() + 1),
            None => ("", file),
        };
        let what = match word.trim_end_matches(':') {
            "modified" => ("M", Some(HlKind::GitChanged)),
            "new file" => ("A", Some(HlKind::GitAdded)),
            "deleted" => ("D", Some(HlKind::GitRemoved)),
            "renamed" => ("R", Some(HlKind::GitChanged)),
            "copied" => ("C", Some(HlKind::GitAdded)),
            "typechange" => ("T", Some(HlKind::GitChanged)),
            "" => ("?", None),
            _ => ("U", Some(HlKind::Warning)),
        };
        let (blank, name) = path.split_at(path.len() - path.trim_start().len());
        // The tab is there of every file, and a word of its own only of some.
        let mark = mark(format!("#\t{word}"), what.0, what.1);
        return vec![mark, hidden(blank), PageCell::of(Is::Prose, name).cut(Trim::Back)];
    }
    let rest = said.trim_start();
    let mut cells = vec![hidden("#"), hidden(&said[..said.len() - rest.len()])];
    match rest.strip_prefix("On branch ") {
        Some(name) => cells.extend([small("On branch "), chip(name, Face::Current)]),
        None if rest.ends_with(':') && !rest.contains("  ") => cells.push(PageCell::of(Is::Heading, rest)),
        None => cells.push(small(rest)),
    }
    cells
}

// -------------------------------------------------------------- the pieces

/// The first lines of a hunk before and after: 15 and 17 of `@@ -15,6 +17,8 @@`.
/// `None` of a merge's, which has three sides.
fn numbers(header: &str) -> Option<(u32, u32)> {
    let mut words = header.strip_prefix("@@ ")?.split(' ');
    let mut side = |mark: char| words.next()?.strip_prefix(mark)?.split(',').next()?.parse().ok();
    Some((side('-')?, side('+')?))
}

/// A line of code as cells: its own colours, and the words that changed on a
/// ground of their own.
pub(super) fn code(c: &Cell, runs: &Colours) -> Vec<PageCell> {
    let chars: Vec<char> = c.text.chars().collect();
    // A diff's lines have their mark in front; a blame's have none.
    let mark = matches!(c.face, Face::Added | Face::Removed | Face::Context) as usize;
    let word = if c.face == Face::Added { HlKind::DiffAddedWord } else { HlKind::DiffRemovedWord };
    let mut cuts: Vec<usize> = vec![0, mark, chars.len()];
    cuts.extend(runs.iter().flat_map(|r| [r.0 + mark, r.1 + mark]));
    cuts.extend(c.words.iter().flat_map(|w| [w.0, w.1]));
    cuts.retain(|&at| at <= chars.len());
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            let kind = if a < mark { ink(c.face) } else { runs.iter().find(|r| r.0 + mark <= a && a < r.1 + mark).map(|r| r.2) };
            let changed = c.words.is_some_and(|(x, y)| x <= a && a < y);
            PageCell {
                text: chars[a..b].iter().collect(),
                face: kind,
                looks: if changed { vec![OverlayEdit::Background(0, Some(word))] } else { Vec::new() },
                home: false,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hunk_says_where_it_starts_on_either_side() {
        assert_eq!(numbers("@@ -15,6 +17,8 @@ fn a()"), Some((15, 17)));
        assert_eq!(numbers("@@ -1 +0,0 @@"), Some((1, 0)));
        assert_eq!(numbers("@@@ -1,2 -1,2 +1,3 @@@"), None);
    }

    #[test]
    fn the_changed_words_have_a_ground_of_their_own() {
        let c = Cell { text: "+let b = 1;".into(), face: Face::Added, words: Some((5, 6)) };
        let cells = code(&c, &vec![(0, 3, HlKind::Keyword)]);
        assert_eq!(cells.iter().map(|c| c.text.as_str()).collect::<String>(), "+let b = 1;");
        assert_eq!((cells[0].face, cells[1].face), (Some(HlKind::GitAdded), Some(HlKind::Keyword)));
        assert_eq!(cells.iter().find(|c| !c.looks.is_empty()).map(|c| c.text.as_str()), Some("b"));
    }

    #[test]
    fn a_file_is_drawn_otherwise_and_reads_the_same() {
        let cell = |t: &str, f| Cell { text: t.into(), face: f, words: None };
        let line = Line {
            cells: vec![cell("modified   ", Face::Changed), cell("src/lib.rs", Face::Path), cell("  +6", Face::Added), cell(" −1", Face::Removed)],
            ..Default::default()
        };
        let row = file(&line, false, Some(Path::new("src/lib.rs")), &FileKinds::default());
        assert_eq!(row.cells.iter().map(|c| c.text.as_str()).collect::<String>(), "  modified   src/lib.rs  +6 −1");
        assert_ne!(row.look, RowLook::default());
    }

    /// [`Editor::dress_page`] lays nothing over a line it is told wrongly, so a cell
    /// that lost a blank would be a line drawn plain.
    #[test]
    fn a_message_is_dressed_and_says_what_the_file_says() {
        let text = "Name the berths\n\nbody\n# Please enter\n#\n# On branch main\n# Changes to be committed:\n#\tmodified:   src/a b.rs\n\
                    #\tnew file:   é.rs\n#\n# Untracked files:\n#\tnotes.org\n#\tboth modified:   c.rs\n";
        let rows = message(&format!("{text}# ------------------------ >8 ------------------------\n+not dressed\n"));
        let said: Vec<String> = rows.iter().map(|r| r.cells.iter().map(|c| c.text.as_str()).collect()).collect();
        assert_eq!(said.join("\n") + "\n", text);
        assert_eq!(rows.iter().filter(|r| r.look.rule).count(), 1, "one line between what is typed and what git says");
        let shown = |n: usize| {
            rows[n].cells[0].looks.iter().find_map(|l| if let OverlayEdit::Display(_, d) = l { d.clone() } else { None }).unwrap_or_default()
        };
        assert_eq!([shown(7), shown(8), shown(11), shown(12)], ["M", "A", "?", "U"]);
    }
}

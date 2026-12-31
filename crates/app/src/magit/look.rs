//! How a line of a magit page is drawn: which of its cells are chips, what stands at
//! the right edge, what is a card, what a click does.
//!
//! The *text* of a page is `crates/git`'s, and it is what is searched, copied and
//! tested: "modified   src/lib.rs  +6 −1". What is put in here are the words there are
//! to click, and "untracked" before a file that is. The rest is as it was. A word is drawn
//! as a letter on a chip, a count as a number at the edge, by the looks a sheet's
//! cells have (`crates/core/src/page.rs`), so everything the keys do is the same.
//!
//! Three strengths of the text's own colour and no more: a name is at full strength,
//! what says something about it is at [`QUIET`], what is there to be looked up is at
//! [`FAINT`]. Colour is for what happened to a file and for the names of branches.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;

use zemacs_core::overlay::Align;
use zemacs_core::page::{Shape, Trim};
use zemacs_core::{HlKind, OverlayEdit, PageCell, PageRow, RowLook};
use zemacs_git::tree::TRAIL;
use zemacs_git::{Band, Body, Cell, Face, Line};

use super::view::{Colours, View};

const QUIET: u8 = 62;
const FAINT: u8 = 42;

/// The size of what is said beside a name, in percent of `ui-size`.
const SMALL: u16 = 88;

/// How many columns the fold marks take, at the left of every line: a chevron, or
/// nothing. In the text because a page is not a document with a gutter, and on
/// every line so that a diff's columns line up in it.
const MARGIN: usize = 2;

/// Below this many columns there is no gutter of line numbers.
const NARROW: usize = 64;

/// The card of what is said about the page as a whole. Every other is a section's.
const NOTE: u32 = u32::MAX;

/// Draws the lines of one page, top to bottom, and remembers what the last one was in.
pub(super) struct Pen {
    cols: usize,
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

impl Pen {
    /// For a page `cols` wide.
    pub fn new(cols: usize) -> Pen {
        Pen { cols, node: None, at: Place::default(), next: (0, 0) }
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
            ("file", _) => file(line, base.card != 0, n.path.as_deref()),
            ("chunk", _) => commit(line, SMALL, RowLook { tall: 130, rule: true, ..Default::default() }),
            ("message", 0) => self.title(line),
            ("message", _) => self.prose(line),
            ("process", 0) => process(line, base.card != 0),
            ("process", _) => row(RowLook { wrap: true, ..Default::default() }, std::iter::once(blank()).chain(line.cells.iter().map(mono)).collect()),
            ("sequence" | "bisect", 0) => {
                let heading = |c: &Cell| PageCell::new(&c.text).ui(100).bold().face(Some(HlKind::Warning)).cut(Trim::Back);
                row(RowLook { tall: 150, above: 30, ..Default::default() }, std::iter::once(chevron(line)).chain(line.cells.iter().map(heading)).collect())
            }
            ("sequence" | "bisect", _) => advice(line),
            _ if is_field(line) => field(view, line),
            ("stat", _) => heading(view, line, 100),
            _ if view.kind() == "diff" && line.depth == 0 => heading(view, line, 160),
            _ if line.cells.first().is_some_and(|c| c.face == Face::Heading) => heading(view, line, 100),
            ("branch" | "tag", _) if view.kind() == "refs" => branch(line),
            ("commit", _) if view.kind() == "reflog" => reflog(line),
            ("stash", _) if view.kind() == "stash" => self.title(line),
            ("commit" | "stash" | "branch" | "tag", _) => commit(line, 100, RowLook::default()),
            _ => row(RowLook { tall: 130, ..Default::default() }, std::iter::once(blank()).chain(line.cells.iter().map(|c| quiet(c, 100))).collect()),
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
        let skip = RowLook { skip: true, ..Default::default() };
        match line.band {
            Band::Title => {
                let mut cells = vec![blank()];
                cells.extend(line.cells.iter().map(|c| match c.face {
                    Face::Heading => PageCell::new(&c.text).ui(160).bold().cut(Trim::Back),
                    Face::Path => PageCell::new(&c.text).ui(SMALL).dim(FAINT).right(1),
                    Face::Branch => PageCell::new(&c.text).ui(SMALL).chip(Some(HlKind::Function)),
                    _ => PageCell::new(&c.text).ui(100).dim(QUIET),
                }));
                row(RowLook { tall: 190, above: 30, ..skip }, cells)
            }
            Band::Actions => {
                let mut cells = vec![blank()];
                for (key, label, command) in actions(view.kind()) {
                    cells.push(PageCell::new(*key).ui(SMALL).shape(Shape::Key).click(*command));
                    cells.push(PageCell::new(format!(" {label}")).ui(SMALL).dim(QUIET).click(*command));
                    cells.push(PageCell::new("   ").ui(100));
                }
                row(RowLook { tall: 170, above: 20, ..skip }, cells)
            }
            Band::Hunk => {
                let mut cells = vec![blank(), PageCell::new("   ").face(Some(HlKind::GitAdded)).icon(zemacs_lisp::icon_file("check"))];
                cells.extend(line.cells.iter().map(|c| match c.face {
                    Face::Heading => PageCell::new(&c.text).ui(100).bold(),
                    _ => PageCell::new(&c.text).ui(100).dim(QUIET).cut(Trim::Back),
                }));
                row(RowLook { tall: 200, card: NOTE, ..skip }, cells)
            }
            _ => row(RowLook { tall: 70, ..skip }, Vec::new()),
        }
    }

    /// What a page is of, when that is a line of git's and may be long: as big as it
    /// can be and still be all there.
    fn title(&self, line: &Line) -> PageRow {
        let many = line.cells.iter().map(|c| c.text.chars().count()).sum::<usize>();
        let (size, tall) = match many * 100 {
            n if n * 13 < self.cols * 1000 => (160, 190),
            n if n * 10 < self.cols * 1000 => (120, 160),
            n if n * 8 < self.cols * 1000 => (100, 140),
            // In the coding font, which goes on under itself.
            _ => (0, 0),
        };
        let mut cells = vec![blank()];
        cells.extend(line.cells.iter().map(|c| {
            let cell = PageCell::new(&c.text).bold();
            let cell = if size == 0 { cell } else { cell.ui(size) };
            if c.face == Face::Hash { cell.dim(FAINT) } else { cell }
        }));
        if size > 0 {
            cells.extend(edge(&line.margin, SMALL));
        }
        row(RowLook { tall, above: 30, wrap: size == 0, ..Default::default() }, cells)
    }

    /// A line of a commit's message. In the editor's own face when it fits, and in the
    /// coding font when it would not, or when it is an example and wants its columns.
    fn prose(&self, line: &Line) -> PageRow {
        let text: String = line.cells.iter().map(|c| c.text.as_str()).collect();
        let columns = text.starts_with("    ") || text.starts_with('\t') || text.trim_end().contains("   ");
        let ui = !columns && text.chars().count() * 9 < self.cols * 10;
        let set = |c: &Cell| if ui { PageCell::new(&c.text).ui(100).dim(80) } else { PageCell::new(&c.text).dim(80) };
        let tall = if text.is_empty() { 60 } else { 105 };
        row(RowLook { tall, wrap: !ui, ..Default::default() }, std::iter::once(blank()).chain(line.cells.iter().map(set)).collect())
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
            let look = RowLook { numbers: (0, self.next.1), digits: self.at.digits, wrap: true, ..Default::default() };
            return row(look, cells);
        }
        self.next = (self.next.0 + u32::from(old > 0), self.next.1 + u32::from(new > 0));
        let numbers = if self.at.digits.0 > 0 { (old, new) } else { (0, 0) };
        row(RowLook { ground, numbers, digits: self.at.digits, wrap: true, ..Default::default() }, cells)
    }
}

/// Air round every card, once it is known which line is its last.
pub(super) fn part_cards(rows: &mut [PageRow]) {
    let card = |r: Option<&PageRow>| r.map_or(0, |r| r.look.card);
    for i in 0..rows.len() {
        let me = rows[i].look.card;
        if me == 0 {
            continue;
        }
        if i == 0 || card(rows.get(i - 1)) != me {
            rows[i].look.above = rows[i].look.above.max(30);
        }
        if card(rows.get(i + 1)) != me {
            rows[i].look.below = rows[i].look.below.max(30);
        }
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

fn row(look: RowLook, cells: Vec<PageCell>) -> PageRow {
    PageRow { key: 0, cells, look }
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
        Some(path) => blank().icon(Some(path)).ui(SMALL).dim(FAINT).click("magit-toggle"),
        None => PageCell::new(if line.open == Some(true) { "v " } else { "> " }).dim(FAINT).click("magit-toggle"),
    }
}

/// Nothing on the screen, and in the text all the same.
fn hidden(text: &str) -> PageCell {
    PageCell::new(text).shown("")
}

fn mono(c: &Cell) -> PageCell {
    PageCell::new(&c.text).face(ink(c.face))
}

fn quiet(c: &Cell, size: u16) -> PageCell {
    let cell = PageCell::new(&c.text).ui(size).face(ink(c.face)).cut(Trim::Back);
    if c.face == Face::Dim { cell.dim(QUIET) } else { cell }
}

/// A name or a count on a block of its own colour.
fn chip(text: &str, face: Face) -> PageCell {
    let shown = text.trim();
    let cell = PageCell::new(text).ui(SMALL).chip(ink(face)).face(ink(face));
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
fn edge(margin: &[Cell], size: u16) -> impl Iterator<Item = PageCell> + '_ {
    margin.iter().map(move |c| {
        // One with nothing in it, as a tag has no author, still has its column.
        let blank = c.text.trim().is_empty();
        // And one that is copied, or searched, is a word of its own.
        let cell = PageCell::new(format!("  {}", c.text.trim())).shown(if blank { " " } else { c.text.trim() }).ui(size);
        match c.face {
            Face::Author => cell.dim(QUIET).wide(14).right(5),
            _ => cell.dim(FAINT).wide(7).place(Align::Right).right(9),
        }
    })
}

fn is_name(face: Face) -> bool {
    matches!(face, Face::Branch | Face::Current | Face::Remote | Face::Tag)
}

/// A line with a commit on it: its graph, the names on it, its subject; and at the
/// edge the hash, who and when, of which the narrowest page keeps only when.
fn commit(line: &Line, size: u16, look: RowLook) -> PageRow {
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
                PageCell::new(&c.text).shown(short).ui(SMALL).dim(FAINT).wide(6).right(3)
            }
            Face::Graph(_) => PageCell::new(&c.text).face(ink(c.face)).shape(Shape::Graph),
            // What was between the hash and the rest.
            _ if blank && hashed && cells.iter().filter(|c| c.text.trim().is_empty()).count() == 1 => hidden(&c.text),
            _ if blank => PageCell::new(&c.text).ui(100),
            f if is_name(f) => chip(&c.text, f),
            Face::Changed => chip(&c.text, Face::Changed).wide(8),
            Face::Added | Face::Removed => PageCell::new(&c.text).ui(size).bold().face(ink(c.face)).wide(2),
            _ => quiet(c, size),
        };
        cells.push(next);
    }
    cells.extend(edge(&line.margin, SMALL));
    row(RowLook { tall: if look.tall == 0 { 125 } else { look.tall }, ..look }, cells)
}

/// What a log's graph draws between two commits: the lines and no words.
fn trail(line: &Line) -> PageRow {
    let mut cells = vec![blank()];
    cells.extend(line.cells.iter().map(|c| match c.face {
        Face::Graph(_) => PageCell::new(&c.text).face(ink(c.face)).shape(Shape::Graph),
        _ => hidden(&c.text),
    }));
    row(RowLook { tall: 55, skip: true, ..Default::default() }, cells)
}

/// The name of a section, and how many things are in it.
fn heading(view: &View, line: &Line, size: u16) -> PageRow {
    let mut cells = vec![if size > 100 { blank() } else { chevron(line) }];
    for c in &line.cells {
        let count = c.text.trim().strip_prefix('(').and_then(|t| t.split_once(')'));
        let next = match (c.face, count) {
            (Face::Heading, _) => PageCell::new(&c.text).ui(size).bold().cut(Trim::Back),
            (Face::Dim, Some((n, rest))) if n.bytes().all(|b| b.is_ascii_digit()) => {
                let at = c.text.find(')').map_or(c.text.len(), |i| i + 1);
                cells.push(PageCell::new(&c.text[..1]).ui(100));
                cells.push(PageCell::new(&c.text[1..at]).shown(n).ui(SMALL).dim(QUIET).chip(None));
                if rest.is_empty() {
                    continue;
                }
                PageCell::new(&c.text[at..]).ui(SMALL).dim(FAINT).cut(Trim::Back)
            }
            (f, _) if is_name(f) => {
                let lead = c.text.len() - c.text.trim_start().len();
                if lead > 0 {
                    cells.push(PageCell::new(&c.text[..lead]).ui(100));
                }
                chip(&c.text[lead..], f)
            }
            (Face::Added | Face::Removed, _) if matches!(c.text.trim(), "+0" | "−0") => hidden(&c.text),
            (Face::Added | Face::Removed, _) => PageCell::new(&c.text).ui(100).face(ink(c.face)),
            _ => PageCell::new(&c.text).ui(100).dim(QUIET),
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
    let tall = if size > 100 { 190 } else { 140 };
    row(RowLook { tall, above: if size > 100 { 30 } else { 0 }, ..Default::default() }, cells)
}

/// A word to click, at the right edge, that is out of the way until it is wanted.
fn button(label: &str, command: &'static str) -> PageCell {
    PageCell::new(label).ui(SMALL).dim(QUIET).shape(Shape::Button).right(2).click(command)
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
                PageCell::new(&c.text).shown(label).ui(SMALL).dim(FAINT).wide(6)
            }
            Face::Hash => {
                let short: String = c.text.trim().chars().take(8).collect();
                let cell = PageCell::new(&c.text).shown(short).ui(SMALL).chip(None);
                if page == "revision" && c.text.len() == 40 { cell.click("magit-copy-buffer-revision") } else { cell }
            }
            Face::Current if page == "status" => chip(&c.text, c.face).click("magit-branch"),
            Face::Warn => {
                let (lead, word) = c.text.split_at(c.text.len() - c.text.trim_start().len());
                if !lead.is_empty() {
                    cells.push(PageCell::new(lead).ui(100));
                }
                cells.push(chip(word.trim_end(), c.face));
                PageCell::new(&word[word.trim_end().len()..]).ui(100)
            }
            f if is_name(f) => chip(&c.text, f),
            Face::Author => {
                let at = c.text.find(" <").unwrap_or(c.text.len());
                cells.push(PageCell::new(&c.text[..at]).ui(100));
                if at == c.text.len() {
                    continue;
                }
                PageCell::new(&c.text[at..]).ui(SMALL).dim(FAINT).cut(Trim::Back)
            }
            _ if c.text.trim().is_empty() => PageCell::new(&c.text).wide(1),
            Face::Dim => PageCell::new(&c.text).ui(SMALL).dim(FAINT).cut(Trim::Back),
            _ => PageCell::new(&c.text).ui(100).dim(QUIET).cut(Trim::Back),
        };
        cells.push(next);
        // How far it is from what is here, right behind its name.
        if is_name(c.face) {
            cells.extend(line.margin.iter().map(|m| PageCell::new(&m.text).ui(SMALL).face(ink(m.face)).bold()));
        }
    }
    row(RowLook { tall: 115, ..Default::default() }, cells)
}

/// What to do about something half done: its keys can be clicked, and what is said
/// of each belongs to it.
fn advice(line: &Line) -> PageRow {
    let mut cells = vec![blank()];
    let mut last = None;
    for c in &line.cells {
        let cell = PageCell::new(&c.text).ui(SMALL);
        let next = match c.face {
            Face::Key => {
                last = command_of(&c.text);
                let key = cell.shape(Shape::Key);
                match last {
                    Some(command) => key.click(command),
                    None => key,
                }
            }
            Face::Dim if c.text == ", " => PageCell::new(&c.text).shown("   ").ui(100),
            Face::Dim => {
                let shown = c.text.trim_end().trim_end_matches(',');
                match last.take() {
                    Some(command) => cell.shown(shown).dim(QUIET).click(command),
                    None => cell.dim(QUIET),
                }
            }
            Face::Hash => cell.dim(FAINT),
            _ => PageCell::new(&c.text).ui(100).cut(Trim::Back),
        };
        cells.push(next);
        // What the comma was for.
        if c.face == Face::Dim && c.text.ends_with(", ") && c.text != ", " {
            cells.push(PageCell::new(" ").wide(2));
        }
    }
    row(RowLook { tall: 125, ..Default::default() }, cells)
}

/// What happened to a file, its kind, its directory and its name, and at the edge how
/// much of it is different.
fn file(line: &Line, head: bool, path: Option<&Path>) -> PageRow {
    let mut cells = vec![chevron(line)];
    let icon = |cell: PageCell| {
        let name = path.map_or("file", icon_of);
        cell.icon(zemacs_lisp::icon_file(name)).ui(76).dim(QUIET).wide(3).place(Align::Center)
    };
    let what = line.cells.first().filter(|c| c.face != Face::Path);
    match what {
        Some(c) => {
            let word = c.text.trim_end();
            let kind = match word {
                "new file" => "A".into(),
                w => w.chars().next().map(|c| c.to_ascii_uppercase().to_string()).unwrap_or_default(),
            };
            cells.push(PageCell::new(word).shown(kind).ui(SMALL).bold().chip(ink(c.face)).face(ink(c.face)).wide(3));
            cells.push(icon(PageCell::new(&c.text[word.len()..])));
        }
        // git's line for one says no more than its name. The word goes in, so that it
        // is found by a search and the name is in line with the others.
        None => {
            cells.push(PageCell::new("untracked").shown("?").ui(SMALL).bold().dim(QUIET).chip(None).wide(3));
            cells.push(icon(PageCell::new("  ")));
        }
    }
    for c in line.cells.iter().skip(usize::from(what.is_some())) {
        let next = match c.face {
            Face::Path => {
                let at = c.text.trim_end_matches('/').rfind('/').map_or(0, |i| i + 1);
                if at > 0 {
                    cells.push(PageCell::new(&c.text[..at]).ui(100).dim(FAINT).cut(Trim::Front));
                }
                PageCell::new(&c.text[at..]).ui(100).bold().cut(Trim::Back)
            }
            // The count of what is gone has less in front of it when there is one of
            // what is new.
            Face::Added | Face::Removed => {
                let shown = c.text.trim();
                let wide = shown.chars().count().max(4);
                PageCell::new(&c.text).shown(shown).ui(SMALL).face(ink(c.face)).wide(wide).place(Align::Right).right(9)
            }
            _ if c.text.trim() == "binary" => PageCell::new(&c.text).shown("binary").ui(SMALL).dim(FAINT).right(9),
            _ => PageCell::new(&c.text).ui(100).dim(FAINT).cut(Trim::Front),
        };
        cells.push(next);
    }
    row(RowLook { tall: if head { 160 } else { 125 }, head, ..Default::default() }, cells)
}

/// Where a hunk is: the function it is in, and the numbers git gives it at the edge.
fn hunk_head(view: &View, node: usize, line: &Line) -> PageRow {
    let mut cells = vec![chevron(line)];
    let named = line.cells.get(1).is_some_and(|c| !c.text.trim().is_empty());
    for (i, c) in line.cells.iter().enumerate() {
        let cell = PageCell::new(&c.text).ui(SMALL);
        let next = match i {
            0 if named => cell.dim(FAINT).right(1),
            0 => cell.dim(FAINT),
            _ => cell.dim(QUIET).cut(Trim::Back),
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
    row(RowLook { tall: 130, rule: !first, ..Default::default() }, cells)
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
                let cell = PageCell::new(&c.text).shown(c.text.trim_end()).ui(100).wide(wide);
                if f == Face::Current { cell.bold() } else { cell }
            }
            (_, Face::Hash) => PageCell::new(&c.text).shown(c.text.trim()).ui(SMALL).dim(FAINT).wide(6).right(3),
            (_, f) if is_name(f) => chip(&c.text, f),
            (_, Face::Error) => chip(&c.text, Face::Error),
            (_, Face::Changed) => {
                let shown = c.text.trim().replace("ahead ", "↑").replace("behind ", "↓").replace(',', "");
                PageCell::new(&c.text).shown(format!(" {shown}  ")).ui(SMALL).dim(QUIET).bold()
            }
            _ => PageCell::new(&c.text).ui(100).dim(QUIET).cut(Trim::Back),
        };
        cells.push(next);
    }
    cells.extend(edge(&line.margin, SMALL));
    row(RowLook { tall: 125, ..Default::default() }, cells)
}

fn reflog(line: &Line) -> PageRow {
    let mut cells = vec![chevron(line)];
    for (i, c) in line.cells.iter().enumerate() {
        let shown = c.text.trim();
        let next = match i {
            0 => PageCell::new(&c.text).shown(shown).ui(SMALL).dim(FAINT).wide(6).right(3),
            1 => PageCell::new(&c.text).shown(shown).ui(SMALL).dim(FAINT).wide(11),
            2 => chip(&c.text, c.face).wide(15),
            _ => quiet(c, 100),
        };
        cells.push(next);
    }
    cells.extend(edge(&line.margin, SMALL));
    row(RowLook { tall: 125, ..Default::default() }, cells)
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
                cells.push(PageCell::new("x").ui(SMALL).shape(Shape::Key).click("magit-discard"));
                PageCell::new(&label[1..]).ui(SMALL).dim(QUIET).click("magit-discard")
            }
            _ => PageCell::new(&c.text).shown(c.text.trim()).ui(SMALL).dim(FAINT).right(9),
        };
        cells.push(next);
    }
    row(RowLook { tall: if head { 150 } else { 125 }, head, ..Default::default() }, cells)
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
        let first = RowLook { above: if n == 0 { 60 } else { 0 }, wrap: true, ..Default::default() };
        let Some(said) = line.strip_prefix('#') else {
            let is = !subject && (n == 0 || !line.is_empty());
            subject |= !line.is_empty();
            let cell = PageCell::new(line);
            rows.push(row(RowLook { tall: if is { 140 } else { 105 }, ..first }, vec![if is { cell.bold() } else { cell }]));
            continue;
        };
        let look = match std::mem::replace(&mut noted, true) {
            true => RowLook { tall: if said.trim().is_empty() { 50 } else { 105 }, ..Default::default() },
            false => RowLook { tall: 115, above: 60, rule: true, ..Default::default() },
        };
        rows.push(row(look, remark(said)));
    }
    rows
}

/// What git says in one line of its own part, after the `#`.
fn remark(said: &str) -> Vec<PageCell> {
    let small = |t: &str| PageCell::new(t).ui(SMALL).dim(QUIET).cut(Trim::Back);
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
        let mark = PageCell::new(format!("#\t{word}")).shown(what.0).ui(SMALL).bold().chip(what.1).face(what.1).wide(3);
        return vec![mark, hidden(blank), PageCell::new(name).ui(100).dim(80).cut(Trim::Back)];
    }
    let rest = said.trim_start();
    let mut cells = vec![hidden("#"), hidden(&said[..said.len() - rest.len()])];
    match rest.strip_prefix("On branch ") {
        Some(name) => cells.extend([small("On branch "), chip(name, Face::Current)]),
        None if rest.ends_with(':') && !rest.contains("  ") => cells.push(PageCell::new(rest).ui(100).bold()),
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

/// The icon a file has, by its name.
///
/// ponytail: dired's own table (`*dired-types*` in `runtime/modes/dired.lisp`) is the
/// long one, and a config can add to it. This is what is usually in a repository. The
/// way to one table is a reader the app can ask the image with, which does not exist:
/// a page is drawn on this side, and may not wait for the other.
fn icon_of(path: &Path) -> &'static str {
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if path.to_string_lossy().ends_with('/') {
        return "folder";
    }
    match name.as_str() {
        n if n.starts_with("readme") || n.starts_with("changelog") || n.starts_with("contributing") => return "info",
        n if n.starts_with("license") || n == "copying" => return "license",
        "makefile" | "cmakelists.txt" | "justfile" | "rakefile" => return "test",
        "cargo.toml" | "package.json" | "pyproject.toml" | "go.mod" | "gemfile" | "dockerfile" | "setup.py" => return "package",
        "package-lock.json" | "pnpm-lock.yaml" | "go.sum" => return "lock",
        n if n.starts_with(".git") => return "git",
        _ => {}
    }
    match name.rsplit_once('.').map_or("", |(_, ext)| ext) {
        "txt" | "text" | "log" | "rst" => "text",
        "md" | "markdown" | "mdx" => "markdown",
        "org" => "outline",
        "tex" | "bib" | "sty" | "cls" => "tex",
        "pdf" | "ps" | "eps" => "pdf",
        "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "go" | "java" | "kt" | "swift" | "rb" | "php" | "lua" | "zig" | "hs"
        | "ml" | "ex" | "exs" | "erl" | "scala" | "dart" | "r" | "jl" | "m" | "mm" | "cs" | "fs" | "s" | "asm" | "pl"
        | "vim" | "nix" => "code",
        "rs" => "gear",
        "py" | "pyi" | "pyx" => "python",
        "lisp" | "lsp" | "cl" | "asd" | "el" | "scm" | "rkt" | "clj" | "cljs" => "lambda",
        "c" | "h" => "c",
        "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => "cpp",
        "html" | "htm" | "vue" | "svelte" | "astro" => "web",
        "css" | "scss" | "sass" | "less" => "style",
        "sh" | "bash" | "zsh" | "fish" | "command" | "ps1" | "bat" => "terminal",
        "ipynb" => "notebook",
        "csv" | "tsv" | "xls" | "xlsx" => "table",
        "db" | "sqlite" | "sqlite3" | "sql" => "database",
        "json" | "jsonc" | "json5" | "jsonl" => "braces",
        "toml" | "yaml" | "yml" | "ini" | "cfg" | "conf" | "xml" | "plist" | "env" => "config",
        "lock" => "lock",
        "patch" | "diff" => "git",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "tiff" | "ico" | "icns" => "image",
        "mp4" | "mov" | "mkv" | "webm" => "video",
        "mp3" | "wav" | "flac" | "m4a" | "ogg" => "audio",
        "ttf" | "otf" | "woff" | "woff2" => "font",
        "zip" | "tar" | "gz" | "tgz" | "xz" | "zst" | "7z" | "jar" => "archive",
        "pem" | "key" | "crt" | "gpg" | "asc" => "key",
        "o" | "a" | "so" | "dylib" | "dll" | "exe" | "bin" => "binary",
        _ => "file",
    }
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
        let row = file(&line, false, Some(Path::new("src/lib.rs")));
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

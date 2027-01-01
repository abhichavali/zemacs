//! How a line of a magit page is drawn: what each of its words is, which of them can be
//! clicked, what stands at the right margin, what has a ground of its own.
//!
//! The *text* of a page is `crates/git`'s, laid out on the grid as Magit's is, and it is
//! what is searched, copied and tested: "modified   src/lib.rs  +6 −1". It is drawn as
//! it reads. What is put in here is a mark for what can be folded, a row of keys, and
//! words for a mouse that are only there when it is.
//!
//! Nor is it said here what colour or how heavy anything is. A cell says that it is a
//! hash, a row that it is a heading, and `crates/core/src/page_style.rs` says what those
//! look like, for these pages and all others. What is left for this file is which is
//! which, and the colours that mean something: what happened to a file, whose branch it
//! is ([`ink`]).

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

/// Draws the lines of one page, top to bottom, and remembers what the last one was in.
pub(super) struct Pen<'a> {
    cols: usize,
    /// What has which icon: dired's table, as the tabs and the pickers read it.
    kinds: &'a FileKinds,
    node: Option<usize>,
    at: Place,
    /// The next line of the file, in a blame.
    next: u32,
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
    /// Of the biggest line number, in a blame.
    digits: u8,
    /// Columns in front of a line of a hunk that are diff's and not the code's.
    marks: usize,
}

impl<'a> Pen<'a> {
    /// For a page `cols` wide.
    pub fn new(cols: usize, kinds: &'a FileKinds) -> Self {
        Pen { cols, kinds, node: None, at: Place::default(), next: 0 }
    }

    /// Whether a page `was` wide has to be drawn again when it is `now` wide. What
    /// is at its edges is the renderer's; what goes and comes is said here.
    pub fn differs(was: usize, now: usize) -> bool {
        was / 12 != now / 12
    }

    fn enter(&mut self, view: &View, node: usize) {
        let t = &view.tree;
        let mut name = DefaultHasher::new();
        t.ident(node).hash(&mut name);
        let mut at = Place { name, ..Place::default() };
        let is = |i: usize, kinds: &[&str]| kinds.contains(&t.nodes[i].kind);
        let up: Vec<usize> = t.ancestors(node).collect();
        // What git is in the middle of is in a box, and a diff in there with it. It is
        // the one thing on the page nobody should go past.
        if let Some(call) = up.iter().copied().find(|&i| is(i, &["sequence", "bisect"])) {
            (at.card, at.tone) = (call as u32 + 1, Some(HlKind::Warning));
        }
        if let Body::Hunk(d, h) = &t.nodes[node].body {
            (at.part, at.marks) = (node as u32 + 1, zemacs_git::diff::marks(&t.diffs[*d].hunks[*h].body));
        }
        if view.kind() == "blame" {
            let all: usize = t.nodes.iter().map(|n| if let Body::Rows(r) = &n.body { r.len() } else { 0 }).sum();
            at.digits = all.to_string().len() as u8;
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
        let mut row = match (n.kind, line.at) {
            (_, at) if at >= TRAIL => listed(line, Row::Trail),
            ("hunk", 0) => hunk_head(view, node, line),
            ("hunk", _) | ("chunk", 1..) => self.code(view, line, colours),
            ("file", _) => file(line, n.path.as_deref(), self.kinds),
            ("chunk", _) => listed(line, Row::Part),
            ("message", 0) => self.title(line),
            ("message", _) if line.cells.iter().all(|c| c.text.is_empty()) => row(Row::Blank, vec![blank()]),
            ("message", _) => listed(line, Row::Prose),
            ("process", 0) => process(line),
            ("process", _) => listed(line, Row::Code),
            ("sequence" | "bisect", 0) => listed(line, Row::Heading),
            ("sequence" | "bisect", _) => advice(line),
            _ if is_field(line) => field(view.kind(), line, self.cols),
            _ if view.kind() == "diff" && line.depth == 0 => heading(view, line, Row::Title),
            _ if line.cells.first().is_some_and(|c| c.face == Face::Heading) => heading(view, line, Row::Heading),
            ("stash", _) if view.kind() == "stash" => self.title(line),
            _ => listed(line, Row::Item),
        };
        let at = &self.at;
        row.look = RowLook { card: at.card, part: at.part, inset: at.inset, tone: at.tone, ..row.look };
        // The first thing on the line that is not its chevron.
        if let Some(cell) = row.cells.iter_mut().skip(1).find(|c| !c.text.trim().is_empty()) {
            cell.home = true;
        }
        PageRow { key: if row.look.skip { 0 } else { key }, ..row }
    }

    /// A line that is of no section: the page's title, its keys, a gap.
    fn apart(&self, view: &View, line: &Line) -> PageRow {
        let start = std::iter::once(blank());
        match line.band {
            Band::Title => {
                let cell = |c: &Cell| match c.face {
                    Face::Heading => PageCell::of(Is::Title, &c.text).cut(Trim::Back),
                    Face::Path => PageCell::of(Is::Faint, &c.text).right(1),
                    _ => word(c),
                };
                let row = row(Row::Title, start.chain(line.cells.iter().map(cell)).collect());
                PageRow { look: RowLook { skip: true, ..row.look }, ..row }
            }
            Band::Actions => {
                let button = |&(key, label, command): &(&str, &str, &'static str)| {
                    let label = PageCell::of(Is::Quiet, format!(" {label}")).click(command);
                    [PageCell::of(Is::Key, key).click(command), label, PageCell::new("   ")]
                };
                row(Row::Actions, start.chain(actions(view.kind()).iter().flat_map(button)).collect())
            }
            Band::Hunk => {
                let cell = |c: &Cell| if c.face == Face::Heading { PageCell::of(Is::Title, &c.text) } else { word(c).cut(Trim::Back) };
                row(Row::Notice, start.chain(line.cells.iter().map(cell)).collect())
            }
            _ => row(Row::Gap, Vec::new()),
        }
    }

    /// What a page is of, when that is a line of git's and may be long. It goes on under
    /// itself then, and who and when, which is there again below, is left out.
    fn title(&self, line: &Line) -> PageRow {
        let cell = |c: &Cell| if c.face == Face::Hash { word(c) } else { PageCell::of(Is::Title, &c.text) };
        let mut cells: Vec<_> = std::iter::once(blank()).chain(line.cells.iter().map(cell)).collect();
        let many = |cells: &[Cell]| cells.iter().map(|c| c.text.chars().count()).sum::<usize>();
        if many(&line.cells) + many(&line.margin) + 2 * MARGIN >= self.cols {
            return row(Row::Subject, cells);
        }
        cells.extend(margin(&line.margin));
        row(Row::Title, cells)
    }

    /// A line of code, of a hunk or of a blame.
    fn code(&mut self, view: &View, line: &Line, colours: Option<Colours>) -> PageRow {
        let mut cells = vec![blank()];
        for c in &line.cells {
            match &colours {
                Some(runs) => cells.extend(code(c, runs, self.at.marks)),
                None => cells.push(PageCell::new(&c.text).face(ink(c.face))),
            }
        }
        let ground = match line.band {
            Band::Added => Some(HlKind::DiffAdded),
            Band::Removed => Some(HlKind::DiffRemoved),
            _ => None,
        };
        let mut look = RowLook { ground, ..Row::Code.look() };
        if view.kind() == "blame" {
            // Every line of the file is here, in order.
            self.next += 1;
            (look.numbers, look.digits) = ((0, self.next), (0, self.at.digits));
        }
        PageRow { key: 0, cells, look }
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

/// What a piece of text is, by the face git's page gives it.
fn word(c: &Cell) -> PageCell {
    let cell = |is| PageCell::of(is, &c.text);
    match c.face {
        Face::Heading => cell(Is::Heading),
        Face::Dim => cell(Is::Quiet),
        Face::Hash => cell(Is::Hash),
        Face::Path => cell(Is::Name),
        Face::Author => cell(Is::Author),
        Face::Key => cell(Is::Key),
        Face::Graph(_) => cell(Is::Graph).face(ink(c.face)),
        Face::Branch | Face::Remote | Face::Tag => cell(Is::Ref).face(ink(c.face)),
        Face::Changed | Face::Added | Face::Removed => cell(Is::Mark).face(ink(c.face)),
        Face::Warn | Face::Error | Face::Hunk => cell(Is::Mark).face(ink(c.face)).bold(),
        // The mark beside the name of the branch you are on, which its block says too.
        Face::Current if c.text.trim() == "●" => cell(Is::Mark).shown(" "),
        Face::Current => PageCell::new(&c.text).as_a(Is::Current).face(ink(c.face)),
        Face::Plain | Face::Context => cell(Is::Text),
    }
}

/// `c` as its [`word`], with the blanks round the name of the branch you are on cut off
/// it: they make the names a column and are no part of its block.
fn words(c: &Cell) -> impl Iterator<Item = PageCell> {
    let text = c.text.as_str();
    let (from, to) = match c.face {
        Face::Current => (text.len() - text.trim_start().len(), text.trim_end().len()),
        _ => (0, text.len()),
    };
    let space = |s: &str| (!s.is_empty()).then(|| PageCell::new(s));
    let name = (from < to).then(|| word(&Cell { text: text[from..to].into(), ..c.clone() }));
    [space(&text[..from.min(to)]), name, space(&text[to..])].into_iter().flatten().collect::<Vec<_>>().into_iter()
}

/// The theme's face for what a piece of text is, where it has a colour of its own.
pub(super) fn ink(f: Face) -> Option<HlKind> {
    const COLUMNS: [HlKind; 6] =
        [HlKind::Keyword, HlKind::String, HlKind::Number, HlKind::Function, HlKind::Type, HlKind::Constant];
    Some(match f {
        Face::Changed => HlKind::GitChanged,
        Face::Added => HlKind::GitAdded,
        Face::Removed => HlKind::GitRemoved,
        Face::Branch | Face::Current => HlKind::Function,
        Face::Remote => HlKind::String,
        Face::Tag => HlKind::Number,
        Face::Warn => HlKind::Warning,
        Face::Error => HlKind::Error,
        Face::Hunk => HlKind::Accent,
        Face::Graph(n) => COLUMNS[n as usize % COLUMNS.len()],
        _ => return None,
    })
}

/// Who and when: Magit's margin, at the right edge of a line about a commit. The
/// narrowest page keeps only when.
fn margin(cells: &[Cell]) -> impl Iterator<Item = PageCell> + '_ {
    cells.iter().map(|c| {
        // One with nothing in it, as a tag has no author, still has its column. And one
        // that is copied, or searched, is a word of its own.
        let said = c.text.trim();
        let cell = PageCell::new(format!("  {said}")).shown(if said.is_empty() { " " } else { said });
        match c.face {
            Face::Author => cell.as_a(Is::Author).letters(18).right(5),
            _ => cell.as_a(Is::When).letters(10).place(Align::Right).right(9),
        }
    })
}

/// Any line that is drawn as it reads: a commit with its graph and the names on it, a
/// branch, a line of a log of what was where.
fn listed(line: &Line, is: Row) -> PageRow {
    let mut cells = vec![chevron(line)];
    for (i, c) in line.cells.iter().enumerate() {
        // What was said is what gives way, and not a column between two others.
        let last = i + 1 == line.cells.len();
        let cut = (c.face == Face::Plain || c.face == Face::Dim && last) && !is.look().wrap;
        cells.extend(words(c).map(|w| if cut && !w.text.trim().is_empty() { w.cut(Trim::Back) } else { w }));
    }
    cells.extend(margin(&line.margin));
    row(is, cells)
}

/// A word to click, at the right edge, that is there when the mouse is.
fn button(label: &str, command: &'static str) -> PageCell {
    PageCell::of(Is::Button, label).right(2).click(command)
}

/// The name of a section, and how many things are in it.
fn heading(view: &View, line: &Line, is: Row) -> PageRow {
    let mut row = listed(line, is);
    if is == Row::Title {
        row.cells[0] = blank();
    }
    // Of the sections that can be staged whole, or taken back.
    if view.kind() == "status" && line.depth == 0 {
        let does = match line.node.map_or("", |n| view.tree.nodes[n].kind) {
            "untracked" | "unstaged" => Some(("Stage all", "magit-stage")),
            "staged" => Some(("Unstage all", "magit-unstage")),
            _ => None,
        };
        if let Some((label, command)) = does {
            row.cells.extend([PageCell::new(" "), button(label, command)]);
        }
    }
    row
}

/// Whether a line is a name and a value: `Merge:  origin/main …`, `Author: …`.
fn is_field(line: &Line) -> bool {
    line.cells.first().is_some_and(|c| c.face == Face::Dim && c.text.trim_end().ends_with(':'))
}

/// For a page `cols` wide, where what does not fit goes in the order it matters.
fn field(page: &str, line: &Line, cols: usize) -> PageRow {
    let mut cells = vec![blank()];
    let long = line.cells.iter().map(|c| c.text.chars().count()).sum::<usize>() + 2 * MARGIN >= cols;
    for (i, c) in line.cells.iter().enumerate() {
        match c.face {
            Face::Dim if i == 0 => cells.push(PageCell::of(Is::Label, format!("{:<8}", c.text))),
            Face::Hash if page == "revision" && c.text.len() == 40 => cells.push(word(c).cut(Trim::Back).click("magit-copy-buffer-revision")),
            Face::Current if page == "status" => cells.extend(words(c).map(|w| w.click("magit-branch"))),
            Face::Author => {
                let at = c.text.find(" <").unwrap_or(c.text.len());
                cells.push(PageCell::of(Is::Text, &c.text[..at]));
                // A name and a date say more than an address and half of a date.
                let address = (at < c.text.len()).then(|| PageCell::of(Is::Quiet, &c.text[at..]).cut(Trim::Back));
                cells.extend(address.map(|a| if long { a.shown("") } else { a }));
            }
            Face::Plain | Face::Dim if !c.text.trim().is_empty() => cells.push(word(c).cut(Trim::Back)),
            _ => cells.extend(words(c)),
        }
        // How far it is from what is here, right behind its name.
        if matches!(c.face, Face::Remote) {
            cells.extend(line.margin.iter().map(|m| PageCell::of(Is::Stat, &m.text).face(ink(m.face)).bold()));
        }
    }
    row(Row::Field, cells)
}

/// What to do about something half done: its keys can be clicked, and what is said
/// of each belongs to it.
fn advice(line: &Line) -> PageRow {
    let mut cells = vec![chevron(line)];
    let mut last = None;
    for c in &line.cells {
        if c.face == Face::Key {
            last = command_of(&c.text);
        }
        let does = match c.face {
            Face::Key => last,
            Face::Dim => last.take(),
            _ => None,
        };
        cells.extend(words(c).map(|w| match does {
            Some(command) => w.click(command),
            None if c.face == Face::Plain => w.cut(Trim::Back),
            None => w,
        }));
    }
    cells.extend(margin(&line.margin));
    row(Row::Item, cells)
}

/// What happened to a file, its kind, its directory and its name, and how much of it is
/// different.
fn file(line: &Line, path: Option<&Path>, kinds: &FileKinds) -> PageRow {
    let mut cells = vec![chevron(line)];
    let kind = kinds.of(&path.unwrap_or(Path::new("")).to_string_lossy());
    let icon = |cell: PageCell| {
        let of = kind.map(|k| k.icon.clone()).or_else(|| zemacs_lisp::icon_file("file"));
        cell.as_a(Is::Icon).icon(of).wide(3)
    };
    let mut named = false;
    for c in &line.cells {
        match c.face {
            Face::Path | Face::Dim => {
                // In the blanks behind what happened to it, or in some of its own.
                if !std::mem::replace(&mut named, true) {
                    let room = cells.last_mut().filter(|w| w.text.ends_with("   "));
                    if let Some(w) = room {
                        w.text.truncate(w.text.len() - 3);
                    }
                    cells.push(icon(PageCell::new("   ")));
                }
                // What it was called, or something about it.
                if c.face == Face::Dim {
                    cells.push(word(c).cut(Trim::Front));
                    continue;
                }
                let at = c.text.trim_end_matches('/').rfind('/').map_or(0, |i| i + 1);
                if at > 0 {
                    cells.push(PageCell::of(Is::Quiet, &c.text[..at]).cut(Trim::Front));
                }
                cells.push(PageCell::of(Is::Name, &c.text[at..]).cut(Trim::Back));
            }
            _ => cells.push(word(c)),
        }
    }
    row(Row::Item, cells)
}

/// Where a hunk is, as git says it, and the function it is in.
fn hunk_head(view: &View, node: usize, line: &Line) -> PageRow {
    use zemacs_git::diff::Side;
    let mut row = listed(line, Row::Part);
    let side = match &view.tree.nodes[node].body {
        Body::Hunk(d, _) => Some(view.tree.diffs[*d].side),
        _ => None,
    };
    row.cells.extend(match side {
        Some(Side::Unstaged) => Some(button("Stage", "magit-stage")),
        Some(Side::Staged) => Some(button("Unstage", "magit-unstage")),
        _ => None,
    });
    row
}

/// A git command that has been run: whether it worked, what it was, how long it took.
fn process(line: &Line) -> PageRow {
    let mut cells = vec![chevron(line)];
    for c in &line.cells {
        cells.push(match c.face {
            Face::Dim if c.text.trim() == "0" => PageCell::of(Is::Mark, &c.text).face(Some(HlKind::GitAdded)),
            Face::Heading => PageCell::of(Is::Title, &c.text).cut(Trim::Back),
            Face::Dim if c.text.trim_start().starts_with("x ") => word(c).click("magit-discard"),
            _ => word(c),
        });
    }
    row(Row::Item, cells)
}

// ------------------------------------------------------------- a message

/// A message git is waiting for, as it is being written: its subject heavier than the
/// rest, and what git says under it quieter, past a line that says where one ends and
/// the other begins.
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
            rows.push(if is { row(Row::Subject, vec![PageCell::of(Is::Title, line)]) } else { row(Row::Prose, vec![PageCell::new(line)]) });
            continue;
        };
        let is = if std::mem::replace(&mut noted, true) { Row::Prose } else { Row::Remark };
        rows.push(row(is, remark(said)));
    }
    rows
}

/// What git says in one line of its own part, after the `#`.
fn remark(said: &str) -> Vec<PageCell> {
    let mark = |text: &str| PageCell::of(Is::Faint, text);
    if let Some(file) = said.strip_prefix('\t') {
        let (word, path) = match file.split_once(":  ") {
            Some((word, _)) => file.split_at(word.len() + 1),
            None => ("", file),
        };
        let kind = match word.trim_end_matches(':') {
            "modified" | "renamed" | "typechange" => Some(HlKind::GitChanged),
            "new file" | "copied" => Some(HlKind::GitAdded),
            "deleted" => Some(HlKind::GitRemoved),
            "" => None,
            _ => Some(HlKind::Warning),
        };
        return vec![mark("#\t"), PageCell::of(Is::Mark, word).face(kind), PageCell::of(Is::Name, path)];
    }
    let rest = said.trim_start();
    let mut cells = vec![mark("#"), PageCell::new(&said[..said.len() - rest.len()])];
    match rest.strip_prefix("On branch ") {
        Some(name) => {
            let name = Cell { text: name.into(), face: Face::Branch, words: None };
            cells.extend([PageCell::of(Is::Quiet, "On branch "), word(&name)]);
        }
        None => cells.push(PageCell::of(Is::Quiet, rest)),
    }
    cells
}

// -------------------------------------------------------------- the pieces

/// A line of code as cells: its own colours, past the `mark` columns that are diff's,
/// and the words that changed on a ground of their own.
pub(super) fn code(c: &Cell, runs: &Colours, mark: usize) -> Vec<PageCell> {
    let chars: Vec<char> = c.text.chars().collect();
    let word = if c.face == Face::Added { HlKind::DiffAddedWord } else { HlKind::DiffRemovedWord };
    let mut cuts: Vec<usize> = vec![0, mark, chars.len()];
    cuts.extend(runs.iter().flat_map(|r| [r.0 + mark, r.1 + mark]));
    cuts.extend(c.words.iter().flat_map(|w| [w.0, w.1]));
    cuts.retain(|&at| at <= chars.len());
    cuts.sort_unstable();
    cuts.dedup();
    // The runs are in order and so are the cuts. A line of a minified file has fifty
    // thousand of each, and to look from the first run every time was six seconds.
    let mut past = 0;
    cuts.windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            while runs.get(past).is_some_and(|r| r.1 + mark <= a) {
                past += 1;
            }
            let mut here = runs[past..].iter().take_while(|r| r.0 + mark <= a);
            let kind = if a < mark { ink(c.face) } else { here.find(|r| a < r.1 + mark).map(|r| r.2) };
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
    fn the_changed_words_have_a_ground_of_their_own() {
        let c = Cell { text: "+let b = 1;".into(), face: Face::Added, words: Some((5, 6)) };
        let cells = code(&c, &vec![(0, 3, HlKind::Keyword)], 1);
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
        let row = file(&line, Some(Path::new("src/lib.rs")), &FileKinds::default());
        assert_eq!(row.cells.iter().map(|c| c.text.as_str()).collect::<String>(), "  modified   src/lib.rs  +6 −1");
        // The icon has the blanks that make the words a column.
        assert_eq!([row.cells[1].text.as_str(), row.cells[2].text.as_str()], ["modified", "   "]);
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
        let kind = |n: usize| rows[n].cells[1].face;
        assert_eq!([7, 8, 11, 12].map(kind), [Some(HlKind::GitChanged), Some(HlKind::GitAdded), None, Some(HlKind::Warning)]);
    }
}

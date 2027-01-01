//! One magit buffer: the page it shows, what is folded in it, and that as the
//! rows [`Editor::draw_page`] puts on screen. How each of them looks is `look.rs`.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;

use zemacs_core::{BufferId, Editor, HlKind, PageCursor, PageRow, Section, Sections};
use zemacs_git::tree::cell;
use zemacs_git::{self as git, Band, Body, Face, Line, Open, Page, Tree};

use super::look::Pen;

/// Past this many lines, or bytes, a hunk keeps the plain colours of a diff. Its language
/// is not worth the parse: nobody reads two thousand generated lines for it, or one line
/// of a hundred thousand letters.
const COLOURED: usize = 800;
const COLOURED_BYTES: usize = 100_000;

/// A buffer of magit's.
pub struct View {
    pub buffer: BufferId,
    pub repo: PathBuf,
    /// `None` is the list of commands that have been run.
    pub page: Option<Page>,
    pub of: String,
    pub tree: Tree,
    pub lines: Vec<Line>,
    /// What somebody has opened or closed, across refreshes.
    pub open: Open,
    /// The insides of sections that are read when opened, by ident, to be put
    /// back when the page is read again. A commit's never change and the rest
    /// are dropped on a refresh.
    pub inside: HashMap<String, Tree>,
    /// The number of the newest read asked for, and of the one shown. Between
    /// the two the page is out of date, and a key about a section waits.
    pub asked: u64,
    pub shown: u64,
    /// Out of date, and nobody was looking.
    pub stale: bool,
    /// The buffer to go back to.
    pub from: Option<BufferId>,
    /// Pages this buffer showed before, with the row the cursor was on in each,
    /// and the ones gone back over.
    pub past: Vec<(Page, usize)>,
    pub future: Vec<(Page, usize)>,
    /// Where to put the cursor when the page has been read.
    pub goto: Option<Goto>,
    width: usize,
    colours: HashMap<(usize, usize), Arc<Vec<Colours>>>,
}

/// A place on a page that has not been read yet.
#[derive(Clone, Copy, Debug)]
pub enum Goto {
    /// This line of the file that a blame is of.
    Line(usize),
    Row(usize),
}

/// A line's runs of colour, in characters past its `+`, `-` or space.
pub(super) type Colours = Vec<(usize, usize, HlKind)>;

impl View {
    pub fn new(buffer: BufferId, repo: PathBuf, page: Option<Page>) -> View {
        View {
            buffer,
            repo,
            page,
            of: String::new(),
            tree: Tree::default(),
            lines: Vec::new(),
            open: Open::new(),
            inside: HashMap::new(),
            asked: 0,
            shown: 0,
            stale: false,
            from: None,
            past: Vec::new(),
            future: Vec::new(),
            goto: None,
            width: 0,
            colours: HashMap::new(),
        }
    }

    pub fn kind(&self) -> &'static str {
        self.page.as_ref().map_or("process", Page::kind)
    }

    pub fn is_behind(&self) -> bool {
        self.asked != self.shown
    }

    /// Take a page that has been read, with the sections opened before put back
    /// into it. Answers the ones whose insides have to be read again.
    pub fn adopt(&mut self, tree: Tree) -> Vec<(String, &'static str, String)> {
        self.tree = tree;
        self.colours.clear();
        let mut missing = Vec::new();
        // From the bottom: putting one in moves everything after it.
        for i in (0..self.tree.nodes.len()).rev() {
            if self.tree.nodes[i].body != Body::Later {
                continue;
            }
            let ident = self.tree.ident(i);
            if !self.tree.is_open(i, &self.open) {
                continue;
            }
            match self.inside.get(&ident) {
                Some(sub) => self.tree.graft(i, sub.clone()),
                None => missing.push((ident, self.tree.nodes[i].kind, self.tree.nodes[i].value.clone())),
            }
        }
        missing
    }

    /// Put `sub` inside the section called `ident`, if it is still there.
    pub fn fill(&mut self, ident: String, sub: Tree) {
        let at = (0..self.tree.nodes.len()).find(|&i| self.tree.nodes[i].body == Body::Later && self.tree.ident(i) == ident);
        if let Some(at) = at {
            self.tree.graft(at, sub.clone());
            self.colours.clear();
        }
        self.inside.insert(ident, sub);
    }

    /// The line of the page the cursor of `editor` is on.
    pub fn line_at<'a>(&'a self, editor: &Editor) -> Option<&'a Line> {
        (editor.buffer.id == self.buffer).then(|| self.lines.get(editor.buffer.cursor_line_col().0)).flatten()
    }

    /// The section the cursor is in.
    pub fn node_at(&self, editor: &Editor) -> Option<usize> {
        self.line_at(editor)?.node
    }

    /// The name a line keeps from one drawing to the next.
    fn key(&self, node: usize, at: usize) -> i64 {
        let mut h = DefaultHasher::new();
        (self.tree.ident(node), at).hash(&mut h);
        // Zero is "nothing" and a negative key is a row to avoid.
        ((h.finish() >> 1) as i64).max(1)
    }

    /// Where the cursor goes when `node`'s heading is where it should be: there,
    /// or on the nearest thing around it that can be seen.
    pub fn heading(&self, node: usize) -> PageCursor {
        let shown = |i: &usize| self.lines.iter().any(|l| l.node == Some(*i));
        match self.tree.ancestors(node).find(shown) {
            Some(i) => PageCursor::On(self.key(i, 0)),
            None => PageCursor::Keep,
        }
    }

    /// The line `node`'s heading is on.
    pub fn row_of(&self, node: usize) -> Option<usize> {
        self.lines.iter().position(|l| l.node == Some(node) && l.at == 0)
    }

    /// Lay the lines out again after a section was opened or closed.
    pub fn refold(&mut self) {
        self.lines = self.tree.lines(&self.open);
        self.frame();
    }

    /// Put in what is about the page and not in any section of it: a title over it,
    /// the buttons, and that there is nothing to do, when that is so.
    fn frame(&mut self) {
        let of = |band: Band, cells: Vec<git::Cell>| Line { band, cells, ..Default::default() };
        let name = |p: &std::path::Path| p.file_name().map_or(p.to_string_lossy(), |n| n.to_string_lossy()).into_owned();
        let title = |what: &str, chip: &str| {
            let mut cells = vec![cell(what, Face::Heading)];
            if !chip.is_empty() {
                cells.extend([cell("  ", Face::Plain), cell(chip, Face::Branch)]);
            }
            Some(cells)
        };
        let head = match &self.page {
            Some(Page::Status { .. }) => title(&name(&self.repo), "").map(|mut cells| {
                let home = std::env::var("HOME").unwrap_or_default();
                let path = self.repo.to_string_lossy();
                let short = path.strip_prefix(&home).filter(|_| !home.is_empty()).map(|p| format!("~{p}"));
                cells.push(cell(format!("  {}", short.as_deref().unwrap_or(&path)), Face::Path));
                cells
            }),
            Some(Page::Log { revs, files, .. }) => title("Log", "").map(|mut cells| {
                let wide = |r: &str| matches!(r, "--all" | "--branches");
                let many = revs.iter().any(|r| wide(r));
                for r in revs.iter().filter(|r| !(many && *r == "HEAD")) {
                    let name = match r.as_str() {
                        "--all" => "all refs",
                        "--branches" => "all branches",
                        r => r,
                    };
                    cells.extend([cell("  ", Face::Plain), cell(name, Face::Branch)]);
                }
                cells.extend(files.iter().map(|f| cell(format!("  {f}"), Face::Dim)));
                cells
            }),
            Some(Page::Reflog { of }) => title("Reflog", of),
            Some(Page::Refs) => title("Branches and tags", ""),
            Some(Page::Stashes) => title("Stashes", ""),
            Some(Page::Blame { rev, file }) => title(&name(std::path::Path::new(file)), &rev.chars().take(12).collect::<String>()),
            None => title("Commands run here", ""),
            _ => None,
        };
        // Under the last line that says what the page is of.
        let after = match self.page {
            Some(Page::Status { .. }) => self.lines.iter().position(|l| l.node.is_none()).unwrap_or(self.lines.len()),
            Some(Page::Commit { .. } | Page::Stash { .. }) => {
                let stat = |l: &Line| l.node.is_some_and(|n| self.tree.nodes[n].kind == "stat");
                self.lines.iter().position(stat).unwrap_or(0).saturating_sub(1)
            }
            _ => 0,
        };
        let is = |kinds: &[&str]| self.tree.nodes.iter().any(|n| kinds.contains(&n.kind));
        let clean = matches!(self.page, Some(Page::Status { .. })) && !is(&["untracked", "unstaged", "staged", "sequence", "bisect"]);
        if after > 0 {
            let mut put = vec![of(Band::Actions, vec![cell(" ", Face::Plain)])];
            if clean && self.shown > 0 {
                let why = match is(&["recent"]) {
                    true => "  Every change here is committed.",
                    false => "  There are no files here yet.",
                };
                put.extend([Line::default(), of(Band::Hunk, vec![cell("Nothing to commit", Face::Heading), cell(why, Face::Dim)])]);
            }
            self.lines.splice(after..after, put);
        }
        if let Some(cells) = head {
            self.lines.insert(0, of(Band::Title, cells));
        }
    }

    /// Whether the window it is in is now of another width than the one it was laid
    /// out for, by enough for that to matter: see [`Pen::differs`].
    pub fn resized(&self, editor: &Editor) -> bool {
        self.room(editor).is_some_and(|w| Pen::differs(self.width, w))
    }

    /// The columns there are for the page: of the window being typed in, or else
    /// of the narrowest it is shown in, as a page beside a commit message is.
    /// `None` when it is nowhere, or not drawn there yet.
    fn room(&self, editor: &Editor) -> Option<usize> {
        if editor.buffer.id == self.buffer {
            return Some(editor.viewport_cols);
        }
        let all = editor.frames.iter().flat_map(|f| &f.windows).filter(|w| w.buffer == self.buffer);
        all.map(|w| w.view.wrap_cols).filter(|&n| n > 0).min()
    }

    /// Put the page on screen.
    pub fn draw(&mut self, editor: &mut Editor, cursor: PageCursor) {
        self.refold();
        match self.room(editor) {
            Some(w) => self.width = w,
            None if self.width == 0 => self.width = editor.viewport_cols,
            None => {}
        }
        // Found now that there are lines to look among.
        let cursor = match self.goto.take() {
            Some(to) => {
                let line = match to {
                    Goto::Line(n) => self.lines.iter().filter(|l| l.at > 0).nth(n.saturating_sub(1)),
                    Goto::Row(n) => self.lines.get(n),
                };
                line.and_then(|l| Some(PageCursor::On(self.key(l.node?, l.at)))).unwrap_or(cursor)
            }
            None => cursor,
        };
        let lines = std::mem::take(&mut self.lines);
        let mut pen = Pen::new(self.width.max(20), &editor.file_kinds);
        let mut rows: Vec<PageRow> = Vec::with_capacity(lines.len());
        for line in &lines {
            let colours = line.node.and_then(|node| self.colours_of(node, line));
            rows.push(pen.row(self, line, colours));
        }
        self.lines = lines;
        if !editor.draw_page(self.buffer, rows, cursor) {
            return;
        }
        let outline = self.outline();
        if let Some(buffer) = editor.buffer_by_id_mut(self.buffer) {
            buffer.sections = Some(Arc::new(outline));
        }
    }

    /// What Lisp is told about the page. See `crates/core/src/section.rs`.
    fn outline(&self) -> Sections {
        let mut nodes: Vec<Section> = self
            .tree
            .nodes
            .iter()
            .map(|n| Section { kind: n.kind.into(), value: n.value.clone(), parent: n.parent, lines: (0, 0) })
            .collect();
        for (row, line) in self.lines.iter().enumerate() {
            let mut next = line.node;
            while let Some(i) = next {
                let s = &mut nodes[i];
                if s.lines.1 == 0 {
                    s.lines.0 = row;
                }
                s.lines.1 = row + 1;
                next = s.parent;
            }
        }
        Sections {
            root: self.repo.clone(),
            view: self.kind().into(),
            of: self.of.clone(),
            args: self.page.as_ref().map(page_args).unwrap_or_default(),
            nodes,
            at: self.lines.iter().map(|l| l.node).collect(),
        }
    }

    /// The colours a line of code has in its own language: of a hunk by the
    /// file it changes, of a blame by the file it is of.
    fn colours_of(&mut self, node: usize, line: &Line) -> Option<Colours> {
        if line.at == 0 || line.at >= git::tree::TRAIL {
            return None;
        }
        let n = &self.tree.nodes[node];
        let key = match (&n.body, n.kind) {
            (Body::Hunk(d, h), _) => (*d, *h),
            (_, "chunk") => (usize::MAX, node),
            _ => return None,
        };
        if !self.colours.contains_key(&key) {
            let path = match key {
                (usize::MAX, _) => n.path.clone(),
                (d, _) => self.tree.diffs.get(d).map(|d| d.path.clone()),
            };
            let language = path.as_deref().and_then(zemacs_syntax::language_for_path);
            let made = match (&n.body, language) {
                (Body::Hunk(d, h), Some(l)) => of_hunk(&l, &self.tree.diffs[*d].hunks[*h].body),
                // The whole file, so that a string opened in one commit's lines
                // and closed in another's is one string.
                (Body::Rows(_), Some(l)) => {
                    self.colour_blame(&l);
                    return self.colours.get(&key)?.get(line.at - 1).cloned();
                }
                _ => Vec::new(),
            };
            self.colours.insert(key, Arc::new(made));
        }
        self.colours.get(&key)?.get(line.at - 1).cloned()
    }

    fn colour_blame(&mut self, language: &str) {
        let mut text = String::new();
        let mut counts = Vec::new();
        for (i, n) in self.tree.nodes.iter().enumerate() {
            let Body::Rows(rows) = &n.body else { continue };
            counts.push((i, rows.len()));
            for r in rows {
                text.push_str(r.first().map_or("", |c| c.text.as_str()));
                text.push('\n');
            }
        }
        let mut lines = by_line(language, &text).into_iter();
        for (i, many) in counts {
            let of: Vec<Colours> = lines.by_ref().take(many).collect();
            self.colours.insert((usize::MAX, i), Arc::new(of));
        }
    }
}

/// A page's arguments as a transient has them, its file among them.
fn page_args(page: &Page) -> Vec<String> {
    let files: &[String] = match page {
        Page::Log { files, .. } | Page::Diff { files, .. } | Page::Commit { files, .. } => files,
        _ => &[],
    };
    page.args().iter().cloned().chain(files.iter().map(|f| format!("file:{f}"))).collect()
}

/// The colours of `text` in `language`, a line at a time.
fn by_line(language: &str, text: &str) -> Vec<Colours> {
    let starts: Vec<usize> = std::iter::once(0)
        .chain(text.chars().enumerate().filter(|(_, c)| *c == '\n').map(|(i, _)| i + 1))
        .collect();
    let mut out = vec![Colours::new(); starts.len()];
    for s in zemacs_syntax::highlight(language, text) {
        let first = starts.partition_point(|&at| at <= s.start) - 1;
        for line in first..starts.len() {
            let (from, to) = (starts[line], starts.get(line + 1).map_or(usize::MAX, |n| n - 1));
            if from >= s.end {
                break;
            }
            let (a, b) = (s.start.max(from), s.end.min(to));
            if a < b {
                out[line].push((a - from, b - from, s.kind));
            }
        }
    }
    out
}

/// A hunk's lines coloured: the new side of it as one text and the old side as
/// another, because a hunk with both in it is a program with every edited line
/// written twice, and parses as nonsense.
fn of_hunk(language: &str, body: &str) -> Vec<Colours> {
    let lines: Vec<&str> = body.lines().skip(1).collect();
    let mut out = vec![Colours::new(); lines.len()];
    if lines.len() > COLOURED || body.len() > COLOURED_BYTES {
        return out;
    }
    let marks = git::diff::marks(body);
    let mark = |l: &str| git::diff::mark(l, marks);
    for gone in [false, true] {
        let on = |l: &str| match mark(l) {
            Some(b'-') => gone,
            Some(_) => !gone,
            None => !l.starts_with('\\'),
        };
        let mine: Vec<usize> = (0..lines.len()).filter(|&i| on(lines[i])).collect();
        if gone && !lines.iter().any(|l| mark(l) == Some(b'-')) {
            break;
        }
        let text: String = mine.iter().map(|&i| format!("{}\n", lines[i].get(marks..).unwrap_or(""))).collect();
        for (i, runs) in mine.into_iter().zip(by_line(language, &text)) {
            if !gone || mark(lines[i]) == Some(b'-') {
                out[i] = runs;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_of_a_hunk_are_coloured_in_the_files_language() {
        let runs = of_hunk("rust", "@@ -1,2 +1,2 @@\n fn a() {\n-    \"old\n+    \"new\"\n }\n");
        assert!(runs[0].iter().any(|r| *r == (0, 2, HlKind::Keyword)), "{runs:?}");
        assert!(runs[2].iter().any(|r| r.2 == HlKind::String), "{runs:?}");
        assert!(!runs[3].iter().any(|r| r.2 == HlKind::String), "the string left open on the old side ran on: {runs:?}");
    }
}

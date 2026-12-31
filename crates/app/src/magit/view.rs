//! One magit buffer: the page it shows, what is folded in it, and that as the
//! rows [`Editor::draw_page`] puts on screen.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;

use zemacs_core::{BufferId, Editor, HlKind, OverlayEdit, PageCell, PageCursor, PageRow, Section, Sections};
use zemacs_git::{self as git, Band, Body, Cell, Face, Line, Open, Page, Tree};

/// How many columns the fold marks take, at the left of every line: a chevron,
/// or nothing. In the text rather than in the gutter because a page is not a
/// document with a gutter, and on every line so that a diff's columns line up.
const MARGIN: usize = 2;

/// Past this many lines a hunk keeps the plain colours of a diff. Its language
/// is not worth the parse: nobody reads two thousand generated lines for it.
const COLOURED: usize = 800;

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
type Colours = Vec<(usize, usize, HlKind)>;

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
    }

    /// Whether the window it is in has a different width from the one it was
    /// laid out for. What stands at the right edge moves with it.
    pub fn resized(&self, editor: &Editor) -> bool {
        self.room(editor).is_some_and(|w| w != self.width)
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
        let width = self.width.max(40);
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
        let rows = lines.iter().map(|l| self.row(l, width)).collect();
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

    fn row(&mut self, line: &Line, width: usize) -> PageRow {
        let Some(node) = line.node else { return PageRow::default() };
        let mut cells = vec![fold_mark(line)];
        let band = match line.band {
            // A blame is a file with headings let into it, and they have to be
            // told from the code around them.
            Band::None if line.at == 0 && self.tree.nodes[node].kind == "chunk" => Some(HlKind::DiffHunk),
            Band::None => None,
            Band::Added => Some(HlKind::DiffAdded),
            Band::Removed => Some(HlKind::DiffRemoved),
            Band::Hunk => Some(HlKind::DiffHunk),
        };
        if let Some(band) = band {
            cells[0].looks.push(OverlayEdit::LineBackground(0, Some(band)));
        }
        let colours = self.colours_of(node, line);
        let first = cells.len();
        for c in &line.cells {
            match (&colours, c.face) {
                (Some(runs), _) => cells.extend(code(c, runs)),
                _ => cells.push(plain(c)),
            }
        }
        if let Some(cell) = cells.get_mut(first) {
            cell.home = true;
        }
        if !line.margin.is_empty() {
            set_margin(&mut cells, &line.margin, width);
        }
        PageRow { key: self.key(node, line.at), cells }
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
    if lines.len() > COLOURED {
        return out;
    }
    for gone in [false, true] {
        let on = |l: &str| match l.as_bytes().first() {
            Some(b'-') => gone,
            Some(b'+') => !gone,
            Some(b'\\') => false,
            _ => true,
        };
        let mine: Vec<usize> = (0..lines.len()).filter(|&i| on(lines[i])).collect();
        if gone && !lines.iter().any(|l| l.starts_with('-')) {
            break;
        }
        let text: String = mine.iter().map(|&i| format!("{}\n", lines[i].get(1..).unwrap_or(""))).collect();
        for (i, runs) in mine.into_iter().zip(by_line(language, &text)) {
            if !gone || lines[i].starts_with('-') {
                out[i] = runs;
            }
        }
    }
    out
}

fn fold_mark(line: &Line) -> PageCell {
    let icon = match line.open {
        Some(true) => "chevron-down",
        Some(false) => "chevron-right",
        None => return PageCell { text: " ".repeat(MARGIN), ..Default::default() },
    };
    let mut cell = PageCell { text: " ".repeat(MARGIN), ..Default::default() };
    match zemacs_lisp::icon_file(icon) {
        Some(path) => cell.looks.extend([OverlayEdit::Icon(0, Some(path)), OverlayEdit::Face(0, Some(HlKind::Comment))]),
        None => (cell.text, cell.face) = (if line.open == Some(true) { "v " } else { "> " }.into(), Some(HlKind::Comment)),
    }
    cell
}

/// The theme's face for what a piece of text is, and whether it is set bold.
fn face(f: Face) -> (Option<HlKind>, bool) {
    const COLUMNS: [HlKind; 6] =
        [HlKind::Keyword, HlKind::String, HlKind::Number, HlKind::Function, HlKind::Type, HlKind::Constant];
    match f {
        Face::Plain => (None, false),
        Face::Heading => (Some(HlKind::Heading1), true),
        // What did not change reads like the file it is from.
        Face::Context => (None, false),
        Face::Dim | Face::Hash => (Some(HlKind::Comment), false),
        Face::Path => (Some(HlKind::Variable), false),
        Face::Changed => (Some(HlKind::GitChanged), false),
        Face::Added => (Some(HlKind::GitAdded), false),
        Face::Removed => (Some(HlKind::GitRemoved), false),
        Face::Branch => (Some(HlKind::Function), false),
        Face::Current => (Some(HlKind::Function), true),
        Face::Remote => (Some(HlKind::String), false),
        Face::Tag => (Some(HlKind::Number), false),
        Face::Author => (Some(HlKind::Comment), false),
        Face::Warn => (Some(HlKind::Warning), true),
        Face::Error => (Some(HlKind::Error), true),
        Face::Hunk => (Some(HlKind::Accent), false),
        Face::Graph(n) => (Some(COLUMNS[n as usize % COLUMNS.len()]), false),
    }
}

fn plain(c: &Cell) -> PageCell {
    let (kind, bold) = face(c.face);
    let mut looks = if bold { vec![OverlayEdit::Bold(0, Some(true))] } else { Vec::new() };
    // Quiet, and not an aside: a column of hashes in a theme's comment italics
    // is hard to run an eye down.
    // The same for the lines of a graph, which a slant breaks at every row.
    if matches!(c.face, Face::Graph(_)) {
        looks.push(OverlayEdit::Bold(0, Some(false)));
    }
    if matches!(c.face, Face::Dim | Face::Hash | Face::Author | Face::Graph(_)) {
        looks.push(OverlayEdit::Italic(0, Some(false)));
    }
    PageCell { text: c.text.clone(), face: kind, looks, home: false }
}

/// A line of code as cells: its own colours, and the words that changed on a
/// ground of their own.
fn code(c: &Cell, runs: &Colours) -> Vec<PageCell> {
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
            let kind = if a < mark { face(c.face).0 } else { runs.iter().find(|r| r.0 + mark <= a && a < r.1 + mark).map(|r| r.2) };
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

/// Put `margin` at the right edge, cutting what is in its way short.
fn set_margin(cells: &mut Vec<PageCell>, margin: &[Cell], width: usize) {
    use zemacs_core::display::str_cells;
    let edge: usize = margin.iter().map(|c| str_cells(&c.text)).sum();
    // One column free, or the last character is under the scroll bar's edge.
    let room = width.saturating_sub(edge + 3);
    if room < 30 {
        return; // a window too narrow for both keeps the text
    }
    let mut used = 0;
    let mut kept = Vec::new();
    for mut cell in cells.drain(..) {
        let w = str_cells(&cell.text);
        if used + w > room {
            let mut text = String::new();
            for c in cell.text.chars() {
                if used + str_cells(&text) + 2 > room {
                    break;
                }
                text.push(c);
            }
            text.push('…');
            used += str_cells(&text);
            cell.text = text;
            kept.push(cell);
            break;
        }
        used += w;
        kept.push(cell);
    }
    kept.push(PageCell { text: " ".repeat(room + 2 - used.min(room)), ..Default::default() });
    kept.extend(margin.iter().map(plain));
    *cells = kept;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(cells: &[PageCell]) -> String {
        cells.iter().map(|c| c.text.as_str()).collect()
    }

    #[test]
    fn a_margin_stands_at_the_edge_and_cuts_a_long_subject_short() {
        let margin = [git::tree::cell("Ada", Face::Author)];
        let cell = |t: &str| vec![PageCell { text: t.into(), ..Default::default() }];
        let (mut short, mut long) = (cell("subject"), cell(&"long ".repeat(30)));
        set_margin(&mut short, &margin, 60);
        set_margin(&mut long, &margin, 60);
        assert_eq!(text(&short).chars().count(), 59);
        assert_eq!(text(&long).chars().count(), 59);
        assert!(text(&long).contains('…') && text(&long).ends_with("Ada"));
    }

    #[test]
    fn both_sides_of_a_hunk_are_coloured_in_the_files_language() {
        let runs = of_hunk("rust", "@@ -1,2 +1,2 @@\n fn a() {\n-    \"old\n+    \"new\"\n }\n");
        assert!(runs[0].iter().any(|r| *r == (0, 2, HlKind::Keyword)), "{runs:?}");
        assert!(runs[2].iter().any(|r| r.2 == HlKind::String), "{runs:?}");
        assert!(!runs[3].iter().any(|r| r.2 == HlKind::String), "the string left open on the old side ran on: {runs:?}");
    }

    #[test]
    fn the_changed_words_have_a_ground_of_their_own() {
        let c = Cell { text: "+let b = 1;".into(), face: Face::Added, words: Some((5, 6)) };
        let cells = code(&c, &vec![(0, 3, HlKind::Keyword)]);
        assert_eq!(text(&cells), "+let b = 1;");
        assert_eq!((cells[0].face, cells[1].face), (Some(HlKind::GitAdded), Some(HlKind::Keyword)));
        assert_eq!(cells.iter().find(|c| !c.looks.is_empty()).map(|c| c.text.as_str()), Some("b"));
    }
}

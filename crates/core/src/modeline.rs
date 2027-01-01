//! What the modeline says.
//!
//! **The shape is Lisp's and the expansion is Rust's**, which is rule 5 of
//! `docs/boundary.org` — *"is it hot enough that Lisp doing it per keystroke
//! would be felt? Then it is Rust, and Lisp gets a knob rather than a hook"* —
//! applied to the one strip on screen that every config wants to bend.
//!
//! This file used to *be* the modeline: a function that pushed a pill, then two
//! spaces, then the buffer name, then a dot if modified, in that order, in those
//! colours. Everything about that was policy and none of it was reachable. It is
//! now a list of [`Spec`]s the image sets once with `modeline-segment`, each a
//! little template of `%` codes; [`segments`] expands them per pane per frame,
//! which is a scan of a few dozen bytes and no Lisp call at all.
//!
//! A callback per frame was the other design and is the one Emacs has. It is
//! also why a slow `mode-line-format` in Emacs makes the whole editor feel slow,
//! and `docs/threading.org` is a document about never doing that.
//!
//! # The codes
//!
//! | Code | Expands to                                          |
//! |------|-----------------------------------------------------|
//! | `%m` | The modal state — `NORMAL`, `INSERT ×3` with three cursors. Active pane only, and nothing on a page with a state of its own. |
//! | `%q` | The macro being recorded: `@a`. Active pane only.   |
//! | `%b` | What its tab is called: a file's name, `Magit`, `LeetCode`. |
//! | `%d` | The directory it is in, from the repository's down or from `~`. |
//! | `%f` | Its path, or the buffer's own name when it has none: `*magit*`. |
//! | `%+` | `●` when there are changes that could be lost, as on its tab. |
//! | `%r` | `◈` when it is a file that is read-only *and* unmodified. |
//! | `%s` | The last message, for as long as it takes to read. Active pane only. |
//! | `%k` | The half-typed key sequence. Active pane only.      |
//! | `%i` | What its mode says about it, a [`Fact`] each: `2 errors`, `41 files`. |
//! | `%P` | Unix permissions, when there is a file behind it.   |
//! | `%B` | The git branch the file is on, once git has said.    |
//! | `%M` | The major mode, as a word: `Rust`. Nothing on a page that is named after it. |
//! | `%n` | The minor modes, `+each` in turn.                   |
//! | `%l` | The line number, 1-based. Nothing on a page.        |
//! | `%c` | The column, 1-based. Nothing on a page.             |
//! | `%L` | How many lines there are. Nothing on a page.        |
//! | `%p` | Where you are: `Top`, `Bot`, `All`, or a percentage. Nothing on a page. |
//! | `%%` | A literal `%`.                                      |
//!
//! A *page* is a buffer with no document in it: a listing, a shell, a scene. It has a
//! cursor and it is read-only, and neither says anything about it: `1:1`, `All` and a
//! padlock on a list of problems are three things that are true and no use. What is of
//! use on a page only its mode knows, and says with [`Fact`]s.
//!
//! **A segment whose codes all expand to nothing is dropped whole**, and that is
//! the whole of the conditional logic — it is what lets `"  %P"` put two spaces
//! before the permissions *and* disappear with them when the buffer has no file.
//! Without it a format language needs `if`, and a format language with `if` in it
//! is a programming language written in strings.

use std::path::Path;
use std::sync::Arc;

use crate::{Buffer, BufferKind, Editor, HlKind, Mode, ReadOnly};

/// Which colour a segment takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Face {
    /// The strip's own foreground.
    #[default]
    Default,
    Named(HlKind),
    /// *The colour of the mode you are in* — the one face that cannot be named
    /// ahead of time, since it is a different one in each state.
    ///
    /// This is what makes the pill work. Modal editing's one recurring cost is
    /// losing track of which mode you are in, and the thing that fixes it is a
    /// shape at the left edge that is a different colour in each — recognisable
    /// at the edge of vision, which a word is not.
    Mode,
}

// ponytail: which face each mode takes is the table below and is not settable —
// a config can move the pill, restyle it or delete it, but not recolour INSERT.
// Ceiling: someone who wants visual and insert swapped. Upgrade path: a
// `modeline-mode-face` verb keyed by the state name `set-evil-state` already
// takes.
fn mode_face(mode: Mode) -> HlKind {
    match mode {
        Mode::Insert => HlKind::String,
        Mode::Visual | Mode::VisualLine | Mode::VisualBlock => HlKind::Keyword,
        Mode::Terminal => HlKind::Function,
        Mode::Magit | Mode::Dired | Mode::Dashboard => HlKind::Type,
        Mode::Normal => HlKind::Constant,
    }
}

/// One entry of the format: a template and how to draw what it expands to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spec {
    /// Literal text with `%` codes in it — see the module docs.
    pub template: String,
    pub face: Face,
    pub bold: bool,
    /// Paint the face as a *block* behind the text instead of on it, and knock
    /// the text out to the strip's own colour.
    ///
    /// A second boolean rather than a `fill: Option<HlKind>`, because the two
    /// would never differ: a filled segment is the same claim as a coloured one
    /// — "this is what mode you are in" — stated loudly. Two faces would be two
    /// things for a theme to keep in agreement and no way to be in disagreement
    /// usefully.
    ///
    /// Knocked out rather than drawn over: a colour chosen to be legible *on*
    /// the bar is by construction not legible *as* the bar, so the text has to
    /// swap to the ground it is now sitting on. That ground is the strip, which
    /// is why the renderer resolves it and this file does not.
    pub filled: bool,
    /// The file of an icon to stand in front of the words.
    pub icon: Option<Arc<str>>,
    /// What pointing at it says, a template like the other.
    pub help: String,
}

impl Spec {
    /// A plain run of literal text.
    pub fn text(template: &str) -> Self {
        Self { template: template.into(), ..Self::default() }
    }
}

/// One thing a mode says about a buffer on its modeline, under a name of its own: how
/// many problems there are in a file, which kernel a notebook runs on.
///
/// Kept on the buffer and not on the editor, unlike the note, because it is true of
/// that buffer whichever window has the keyboard. Said once, when it changes, and
/// drawn in every frame without asking Lisp again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fact {
    pub key: String,
    pub text: String,
    /// The file of an icon in front of it, or in place of words.
    pub icon: Option<Arc<str>>,
    pub face: Option<HlKind>,
    /// What pointing at it says.
    pub help: String,
    /// The Lisp command a click on it calls.
    pub command: String,
}

/// Which buffer a fact is about: a language server knows files and not buffers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Of {
    Buffer(crate::BufferId),
    File(std::path::PathBuf),
}

/// Put `fact` under `key`, where the one before it stood: a number that changes must
/// not change places.
pub(crate) fn keep_fact(facts: &mut Vec<Fact>, key: String, fact: Option<Fact>) {
    let at = facts.iter().position(|f| f.key == key);
    match (at, fact) {
        (Some(i), Some(fact)) => facts[i] = Fact { key, ..fact },
        (Some(i), None) => drop(facts.remove(i)),
        (None, Some(fact)) => facts.push(Fact { key, ..fact }),
        (None, None) => {}
    }
}

/// The whole strip, in two groups.
///
/// Split left and right so position and mode sit against the right edge the way
/// Emacs puts them, instead of drifting with the length of the file name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Format {
    pub left: Vec<Spec>,
    pub right: Vec<Spec>,
}

/// What a modeline nobody has configured says.
///
/// Deliberately almost nothing — the shipped strip is `runtime/init.lisp`'s, and
/// this is what a headless [`Editor`] or a checkout with a broken config shows.
/// The two facts worth having with no config at all are which buffer you are
/// looking at and whether you have saved it.
impl Default for Format {
    fn default() -> Self {
        Self {
            left: vec![
                Spec { bold: true, ..Spec::text("  %b") },
                Spec { face: Face::Named(HlKind::Warning), ..Spec::text(" %+%r") },
            ],
            right: vec![Spec::text("%l:%c  ")],
        }
    }
}

impl Format {
    /// Take both sides down, so `modeline-segment` can build a strip from
    /// scratch rather than appending to whatever was there.
    pub fn clear(&mut self) {
        self.left.clear();
        self.right.clear();
    }

    pub fn push(&mut self, right: bool, spec: Spec) {
        match right {
            true => self.right.push(spec),
            false => self.left.push(spec),
        }
    }
}

/// One expanded segment, ready to draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Segment {
    pub text: String,
    pub bold: bool,
    /// `None` takes the modeline's own foreground.
    pub face: Option<HlKind>,
    pub filled: bool,
    pub icon: Option<Arc<str>>,
    /// Which of the buffer's facts it is, when it is one.
    pub fact: Option<usize>,
}

/// The modeline for one pane: the segments that hug the left edge, and the ones
/// that hug the right.
pub fn segments(editor: &Editor, buf: &Buffer, active: bool) -> (Vec<Segment>, Vec<Segment>) {
    let (left, right) = drawn(editor, buf, active);
    let drop = |v: Vec<(&str, Segment)>| v.into_iter().map(|(_, s)| s).collect();
    (drop(left), drop(right))
}

/// [`segments`], each one still paired with the template it came from.
///
/// The template is what a *click* on the strip has to answer with: the text is
/// whatever the pane happened to be showing — `Rust`, `12:4`, a bullet — and
/// nothing downstream could tell one `●` from another, while `" %+"` says which
/// segment was hit whatever it expanded to that frame. A borrow rather than a
/// copy, so the draw loop pays nothing for a question only the mouse asks.
#[allow(clippy::type_complexity)]
pub fn drawn<'a>(
    editor: &'a Editor,
    buf: &Buffer,
    active: bool,
) -> (Vec<(&'a str, Segment)>, Vec<(&'a str, Segment)>) {
    let fields = Fields::of(editor, buf, active);
    let expand = |specs: &'a [Spec]| -> Vec<(&'a str, Segment)> {
        let mut out = Vec::with_capacity(specs.len() + 2);
        for s in specs {
            if let Some((before, after)) = s.template.split_once("%i") {
                // One segment of the config's and as many on the strip as there are
                // facts, each of which is pointed at and clicked by itself.
                out.extend(buf.facts.iter().enumerate().map(|(i, f)| {
                    let text = format!("{before}{}{after}", f.text);
                    let said = Segment { text, bold: s.bold, face: f.face, icon: f.icon.clone(), fact: Some(i), filled: false };
                    (s.template.as_str(), said)
                }));
                continue;
            }
            let Some(text) = fields.expand(&s.template) else { continue };
            let face = match s.face {
                Face::Default => None,
                Face::Named(k) => Some(k),
                Face::Mode => Some(mode_face(editor.mode)),
            };
            out.push((s.template.as_str(), Segment { text, bold: s.bold, face, filled: s.filled, icon: s.icon.clone(), fact: None }));
        }
        out
    };
    (expand(&editor.modeline.left), expand(&editor.modeline.right))
}

/// What pointing at a segment says: a fact's own words, or its template's help with
/// the codes in it filled in. `None` when nobody said.
pub fn help(editor: &Editor, buf: &Buffer, active: bool, template: &str, fact: Option<usize>) -> Option<String> {
    let said = match fact {
        Some(i) => buf.facts.get(i)?.help.clone(),
        None => {
            let mut specs = editor.modeline.left.iter().chain(&editor.modeline.right);
            let spec = specs.find(|s| s.template == template)?;
            Fields::of(editor, buf, active).expand(&spec.help)?
        }
    };
    Some(said.trim().to_string()).filter(|s| !s.is_empty())
}

/// Whether a message is about something that went wrong, which is worth a colour and a
/// little longer.
///
/// ponytail: by its words, since a message is a string and a hundred places send one.
/// Ceiling: one that fails without any of these looks like the rest. Upgrade path: a
/// severity on `EditorCommand::Message`.
pub fn is_trouble(message: &str) -> bool {
    const SIGNS: &[&str] = &[
        "error", "failed", "failure", "cannot", "can't", "could not", "no such", "not found", "not loaded", "unknown",
        "unbound", "undefined", "refused", "denied", "invalid", "bad ", "is not of type", "timed out",
    ];
    let said = message.to_lowercase();
    // A count of none of them is good news.
    let said = ["no errors", "0 errors", "0 failed", "0 failures"].iter().fold(said, |s, none| s.replace(none, ""));
    SIGNS.iter().any(|sign| said.contains(sign))
}

/// How long the message on the modeline is there for: `None` is until the next one.
///
/// Long enough to be read, and then it gives back the room: a message that stays says
/// "wrote lib.rs" an hour after it was true. Nothing is lost with it, since every
/// message is in the log. One that ends in an ellipsis is about something still going
/// on, and a question or a list of keys waits for an answer.
pub fn message_time(editor: &Editor) -> Option<std::time::Duration> {
    let said = editor.status.trim_end();
    let waits = said.ends_with('…') || said.ends_with("...") || said.ends_with('?');
    let asks = editor.grab_key.is_some() || !editor.which_key.is_empty();
    let secs = editor.settings.message_seconds;
    if waits || asks || secs == 0 {
        return None;
    }
    // A reader gets through some twenty-five characters a second.
    let long = secs + said.chars().count() as u32 / 25;
    Some(std::time::Duration::from_secs(u64::from(if is_trouble(said) { long * 2 } else { long })))
}

/// Everything a code can name, gathered once per pane rather than once per
/// segment — `%l` and `%c` come off the same cursor lookup, and a format is
/// free to mention either of them twice.
struct Fields<'a> {
    editor: &'a Editor,
    buf: &'a Buffer,
    active: bool,
    tab: crate::tabs::Tab,
    line: usize,
    col: usize,
    lines: usize,
}

/// Whether a buffer is a page: what is on screen is drawn or generated, and a line and a
/// column of it are nobody's business. A PDF has a file and is one all the same.
pub fn is_page(buf: &Buffer) -> bool {
    use BufferKind::{Dashboard, Dired, Magit, Terminal};
    buf.scene.is_some()
        || matches!(buf.kind, Dashboard | Dired | Magit | Terminal)
        || buf.path.is_none() && buf.read_only() != ReadOnly::No
}

impl<'a> Fields<'a> {
    fn of(editor: &'a Editor, buf: &'a Buffer, active: bool) -> Self {
        let (line, col) = buf.cursor_line_col();
        Self { editor, buf, active, tab: editor.tab(buf), line, col, lines: buf.len_lines().max(1) }
    }

    /// Whether there is work here to lose: what the dot on a tab says, and of a file
    /// also when a mode has frozen it since it was typed in. A page that Lisp wrote
    /// into is `modified` too, and there is nothing in it to save.
    fn unsaved(&self) -> bool {
        self.buf.unsaved() || (self.buf.modified && self.buf.path.is_some())
    }

    /// The modal state, unless it is the one this page is always in: `MAGIT` on
    /// magit's page tells nobody anything, and nor does `NORMAL` on a page with no
    /// text to be normal in.
    fn state(&self) -> String {
        let mode = self.editor.mode;
        let of_the_page = matches!(mode, Mode::Magit | Mode::Dired | Mode::Dashboard)
            || (mode == Mode::Normal && self.buf.scene.is_some());
        // The count beside it, because several cursors change what the next key does
        // as much as the mode does, and may be off the screen: `NORMAL ×3`.
        match self.editor.other_cursors().count() {
            0 if of_the_page => String::new(),
            0 => mode.label().to_string(),
            n => format!("{} ×{}", mode.label(), n + 1),
        }
    }

    /// Where the file is, from its repository's own directory down when git has said
    /// there is one, and else from the home directory.
    fn directory(&self) -> String {
        let Some(dir) = self.buf.path.as_deref().and_then(Path::parent) else { return String::new() };
        let above = self.buf.git.root.as_deref().and_then(Path::parent);
        if let Some(inside) = above.and_then(|up| dir.strip_prefix(up).ok()) {
            return inside.display().to_string();
        }
        match std::env::var_os("HOME").and_then(|home| Some(dir.strip_prefix(home).ok()?.to_path_buf())) {
            Some(rest) if rest.as_os_str().is_empty() => "~".into(),
            Some(rest) => format!("~/{}", rest.display()),
            None => dir.display().to_string(),
        }
    }

    /// What one code stands for. `""` means "nothing to say", which is what
    /// [`Fields::expand`] counts to decide whether a segment survives.
    fn code(&self, c: char) -> Option<String> {
        let none = || Some(String::new());
        // Everything about the *focused window* is blank in an inactive pane: the
        // mode, the messages and the half-typed key describe a window this pane is
        // not, and repeating them in every pane is the same lie N times. And
        // everything about a *document* is blank on a page, which is not one.
        if !self.active && "mqsNk".contains(c) || "lcLpr".contains(c) && is_page(self.buf) {
            return none();
        }
        Some(match c {
            'm' => self.state(),
            'q' => self.editor.recording().map_or_else(String::new, |r| format!("@{r}")),
            's' => self.editor.status.clone(),
            // A mode's standing note. Of the focused window like the message beside
            // it: it describes work that window's editor is doing.
            'N' => self.editor.modeline_note.clone(),
            'k' => self.editor.pending_hint(),
            'b' => self.tab.label.clone(),
            'd' => self.directory(),
            'f' => match &self.buf.path {
                Some(p) => p.display().to_string(),
                None => self.buf.name(),
            },
            // Modified beats read-only: a generated buffer cannot be modified,
            // so the two rarely compete, and a buffer a mode froze *can* have
            // been edited before it was frozen — which is the case where they
            // do, and unsaved work is the more urgent fact.
            '+' if self.unsaved() => "●".into(),
            'r' if !self.unsaved() && self.buf.read_only() != ReadOnly::No => "◈".into(),
            '+' | 'r' => String::new(),
            'P' => self.buf.file_mode.map(permissions).unwrap_or_default(),
            'B' => self.buf.git.branch.clone().unwrap_or_default(),
            // A page that is called what its mode is has said so once already, and a
            // listing is called what its directory is, which nothing else is.
            'M' if self.buf.kind == BufferKind::Dired => String::new(),
            'M' => match self.editor.mode_label(self.buf) {
                mode if self.buf.path.is_none() && mode == self.tab.label => String::new(),
                mode => mode,
            },
            'n' => self.buf.minor_modes.iter().map(|m| format!("+{m} ")).collect(),
            'l' => (self.line + 1).to_string(),
            'c' => (self.col + 1).to_string(),
            'L' => self.lines.to_string(),
            'p' => scroll_label(self.line, self.lines),
            _ => return None,
        })
    }

    /// Expand one template, or `None` when the whole segment should be dropped.
    ///
    /// Dropped when it mentioned at least one code and every code it mentioned
    /// came back empty — see the module docs. A template of pure literal text is
    /// never dropped, which is what keeps a separator a separator.
    fn expand(&self, template: &str) -> Option<String> {
        let mut out = String::with_capacity(template.len());
        let mut chars = template.chars();
        let (mut codes, mut filled) = (0usize, 0usize);
        while let Some(c) = chars.next() {
            if c != '%' {
                out.push(c);
                continue;
            }
            match chars.next() {
                None => out.push('%'),
                Some('%') => out.push('%'),
                Some(k) => match self.code(k) {
                    Some(v) => {
                        codes += 1;
                        filled += usize::from(!v.is_empty());
                        out.push_str(&v);
                    }
                    // An unknown code stays as it was typed. A modeline reading
                    // `%z` is how someone finds out they invented a code; a
                    // modeline that silently ate it is how they file a bug about
                    // a missing field.
                    None => {
                        out.push('%');
                        out.push(k);
                    }
                },
            }
        }
        match codes > 0 && filled == 0 {
            true => None,
            false => Some(out),
        }
    }
}

/// `rust-mode` reads better as `Rust` on a strip this narrow, and the `-mode`
/// suffix is the same on every one of them.
pub(crate) fn major_mode_label(buf: &Buffer) -> String {
    let name = buf.major_mode.strip_suffix("-mode").unwrap_or(&buf.major_mode);
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => name.to_string(),
    }
}

/// Where the cursor is in the file, as Emacs writes it: `Top`, `Bot`, `All`
/// when the whole thing fits, and a percentage in between. A number that reads
/// as a position rather than as arithmetic.
fn scroll_label(line: usize, lines: usize) -> String {
    if lines <= 1 {
        return "All".into();
    }
    match line {
        0 => "Top".into(),
        l if l + 1 >= lines => "Bot".into(),
        l => format!("{}%", l * 100 / (lines - 1)),
    }
}

/// Unix mode bits as `ls -l` writes them, minus the leading file-type char —
/// the buffer name already says which file this is.
pub fn permissions(mode: u32) -> String {
    const FLAGS: [(u32, char); 9] = [
        (0o400, 'r'),
        (0o200, 'w'),
        (0o100, 'x'),
        (0o040, 'r'),
        (0o020, 'w'),
        (0o010, 'x'),
        (0o004, 'r'),
        (0o002, 'w'),
        (0o001, 'x'),
    ];
    let mut out: String = FLAGS
        .iter()
        .map(|&(bit, c)| if mode & bit != 0 { c } else { '-' })
        .collect();

    // setuid, setgid and the sticky bit replace the matching execute slot, as
    // `ls` does — an `s` where an `x` would be, uppercase when the execute bit
    // underneath is *not* set, which is the distinction that actually matters.
    for (bit, at, lower, upper) in [
        (0o4000u32, 2usize, 's', 'S'),
        (0o2000, 5, 's', 'S'),
        (0o1000, 8, 't', 'T'),
    ] {
        if mode & bit != 0 {
            let executable = out.as_bytes()[at] == b'x';
            out.replace_range(at..at + 1, &(if executable { lower } else { upper }).to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BufferKind, EditorCommand};

    /// The shipped strip lives in `runtime/init.lisp`, so the tests that are
    /// about *it* are in `crates/lisp/tests/modeline.rs` where the image can be
    /// asked. What is here is the expander those specs are fed to.
    fn joined(ed: &Editor, active: bool) -> String {
        let (left, right) = segments(ed, &ed.buffer, active);
        left.iter()
            .chain(right.iter())
            .map(|s| s.text.clone())
            .collect()
    }

    fn only(ed: &Editor, template: &str) -> Option<String> {
        Fields::of(ed, &ed.buffer, true).expand(template)
    }

    #[test]
    fn permissions_read_the_way_ls_writes_them() {
        assert_eq!(permissions(0o644), "rw-r--r--");
        assert_eq!(permissions(0o755), "rwxr-xr-x");
        assert_eq!(permissions(0o600), "rw-------");
        assert_eq!(permissions(0o777), "rwxrwxrwx");
        assert_eq!(permissions(0o000), "---------");
        // setuid over an execute bit is a lowercase `s`; without one it is
        // uppercase, which is how `ls` says "this bit is set but inert".
        assert_eq!(permissions(0o4755), "rwsr-xr-x");
        assert_eq!(permissions(0o4644), "rwSr--r--");
        assert_eq!(permissions(0o2755), "rwxr-sr-x");
        assert_eq!(permissions(0o1777), "rwxrwxrwt");
    }

    #[test]
    fn position_reads_as_a_place_not_a_calculation() {
        assert_eq!(scroll_label(0, 1), "All"); // nothing to scroll
        assert_eq!(scroll_label(0, 100), "Top");
        assert_eq!(scroll_label(99, 100), "Bot");
        assert_eq!(scroll_label(50, 101), "50%");
    }

    #[test]
    fn the_major_mode_loses_its_suffix() {
        let mut buf = Buffer::from_str("");
        buf.major_mode = "rust-mode".into();
        assert_eq!(major_mode_label(&buf), "Rust");
        buf.major_mode = "fundamental-mode".into();
        assert_eq!(major_mode_label(&buf), "Fundamental");
    }

    /// The whole of the conditional logic, and the reason the format needs no
    /// `if`: a segment carries its own separators and leaves with them.
    #[test]
    fn a_segment_whose_codes_all_came_back_empty_is_dropped() {
        let mut ed = Editor::new();
        ed.load("hello", None, None);

        // No file behind the buffer, so no mode bits — and the two spaces that
        // would have separated them go too.
        assert_eq!(only(&ed, "  %P"), None);
        ed.buffer.file_mode = Some(0o644);
        assert_eq!(only(&ed, "  %P").as_deref(), Some("  rw-r--r--"));

        // One code answering is enough to keep the rest of the segment.
        assert_eq!(only(&ed, "%+%P").as_deref(), Some("rw-r--r--"));

        // Literal text is never dropped: a separator with nothing to separate is
        // still what the author wrote.
        assert_eq!(only(&ed, "  ").as_deref(), Some("  "));
        // ...and `%%` is an escape rather than a code, so it does not keep a
        // segment alive on its own.
        ed.buffer.file_mode = None;
        assert_eq!(only(&ed, "%%%P"), None);
        assert_eq!(only(&ed, "%%").as_deref(), Some("%"));
    }

    #[test]
    fn an_unknown_code_survives_as_itself() {
        let ed = Editor::new();
        assert_eq!(only(&ed, "%z").as_deref(), Some("%z"));
        // ...and a trailing `%` is a `%`, not a panic.
        assert_eq!(only(&ed, "100%").as_deref(), Some("100%"));
    }

    #[test]
    fn an_unsaved_buffer_is_marked_and_a_generated_one_is_not() {
        let mut ed = Editor::new();
        ed.load("hello", None, None);
        ed.apply(EditorCommand::SetMode(Mode::Normal));
        assert!(!joined(&ed, true).contains('●'));
        ed.apply(EditorCommand::InsertChar('x'));
        assert!(joined(&ed, true).contains('●'), "an edited buffer says so");

        ed.show_special(BufferKind::Dired, "listing");
        assert!(!joined(&ed, true).contains('●'));
    }

    /// Where the cursor is in a listing, and that it cannot be typed into, are true of
    /// every listing there is.
    #[test]
    fn a_page_says_what_its_mode_told_it_to_and_nothing_about_a_document() {
        let mut ed = Editor::new();
        ed.modeline.clear();
        for t in ["%r", "%i  ", "%l:%c", "%p"] {
            ed.modeline.push(true, Spec::text(t));
        }
        let said = |ed: &Editor| -> Vec<String> {
            segments(ed, &ed.buffer, true).1.iter().map(|s| s.text.trim().to_string()).collect()
        };
        ed.load("one\ntwo", Some("/src/a.txt".into()), None);
        ed.apply(EditorCommand::SetReadOnly(true));
        assert_eq!(said(&ed), ["◈", "1:1", "Top"], "a file that is read-only is worth a padlock");

        ed.show_special(BufferKind::Dired, "listing\nof two");
        assert!(said(&ed).is_empty(), "{:?}", said(&ed));
        let of = Of::Buffer(ed.buffer.id);
        let say = |ed: &mut Editor, key: &str, text: Option<&str>| {
            let fact = text.map(|t| Fact { text: t.into(), help: format!("{t}, all told"), ..Fact::default() });
            ed.apply(EditorCommand::Fact { of: of.clone(), key: key.into(), fact });
        };
        say(&mut ed, "files", Some("41 files"));
        say(&mut ed, "size", Some("3 MB"));
        say(&mut ed, "files", Some("42 files"));
        assert_eq!(said(&ed), ["42 files", "3 MB"], "changed where it stood");
        let (_, right) = drawn(&ed, &ed.buffer, false);
        assert_eq!(right[1].1.fact, Some(1), "and in a window without the keyboard as well");
        assert_eq!(help(&ed, &ed.buffer, false, "%i  ", Some(1)).as_deref(), Some("3 MB, all told"));
        say(&mut ed, "files", None);
        assert_eq!(said(&ed), ["3 MB"]);

        // They were the mode's to say.
        ed.apply(EditorCommand::SetMajorMode("other-mode".into()));
        assert!(said(&ed).is_empty());
    }

    #[test]
    fn a_directory_starts_at_the_repository_and_help_has_its_codes_filled_in() {
        let mut ed = Editor::new();
        ed.load("one\ntwo", Some("/src/harbour/crates/tide/lib.rs".into()), None);
        assert_eq!(only(&ed, "%d").as_deref(), Some("/src/harbour/crates/tide"));
        ed.buffer.git.root = Some("/src/harbour".into());
        assert_eq!(only(&ed, "%d").as_deref(), Some("harbour/crates/tide"));

        ed.modeline.clear();
        ed.modeline.push(true, Spec { help: "Line %l of %L".into(), ..Spec::text("%p") });
        assert_eq!(help(&ed, &ed.buffer, true, "%p", None).as_deref(), Some("Line 1 of 2"));
        assert_eq!(help(&ed, &ed.buffer, true, "%q", None), None);
    }

    #[test]
    fn a_message_stays_as_long_as_it_takes_to_read_and_one_that_waits_stays() {
        let mut ed = Editor::new();
        let secs = |ed: &mut Editor, said: &str| {
            ed.status = said.into();
            message_time(ed).map(|t| t.as_secs())
        };
        assert_eq!(secs(&mut ed, "wrote lib.rs"), Some(5));
        assert_eq!(secs(&mut ed, &"word ".repeat(20)), Some(8));
        assert_eq!(secs(&mut ed, "no such buffer: x"), Some(10), "trouble is worth twice as long");
        assert_eq!(secs(&mut ed, "12 passed, 0 failed"), Some(5), "and that is not trouble");
        for waiting in ["pushing to origin…", "delete it?"] {
            assert_eq!(secs(&mut ed, waiting), None, "{waiting}");
        }
        ed.grab_key = Some("avy-pick".into());
        assert_eq!(secs(&mut ed, "avy"), None, "the next key is what it is about");
        ed.grab_key = None;
        ed.settings.message_seconds = 0;
        assert_eq!(secs(&mut ed, "wrote lib.rs"), None);
    }

    #[test]
    fn a_macro_being_recorded_is_said_until_it_is_ended() {
        let mut ed = Editor::new();
        ed.load("hello", None, None);
        ed.apply(EditorCommand::SetMode(Mode::Normal));
        assert_eq!(only(&ed, "recording %q"), None);
        crate::tests::feed(&mut ed, &[crate::Key::Char('q'), crate::Key::Char('a')]);
        assert_eq!(only(&ed, "recording %q").as_deref(), Some("recording @a"));
        crate::tests::feed(&mut ed, &[crate::Key::Char('q')]);
        assert_eq!(only(&ed, "recording %q"), None);
    }

    /// Everything about the focused window is blank in a pane that is not it.
    #[test]
    fn an_inactive_pane_says_nothing_about_the_window_it_is_not() {
        let mut ed = Editor::new();
        ed.load("hello", None, None);
        ed.apply(EditorCommand::SetMode(Mode::Insert));
        ed.status = "saved".into();
        assert_eq!(only(&ed, "%m").as_deref(), Some("INSERT"));
        assert_eq!(only(&ed, "%s").as_deref(), Some("saved"));

        let f = Fields::of(&ed, &ed.buffer, false);
        assert_eq!(f.expand("%m"), None);
        assert_eq!(f.expand("%s"), None);
        // ...but the buffer's own facts are the pane's own and stay.
        assert_eq!(f.expand("%b"), Some(ed.tab(&ed.buffer).label));
    }

    /// The strip and the tab over it are read together, so they use one word, and a
    /// page whose mode has the same one does not say it twice.
    #[test]
    fn a_page_is_named_as_its_tab_is_and_a_file_by_its_file() {
        use crate::tabs::TabEdit;
        let mut ed = Editor::new();
        for (mode, label) in [("leetcode-page-mode", "LeetCode"), ("magit-log-mode", "Log")] {
            ed.apply(EditorCommand::Tabs(TabEdit::Mode {
                mode: mode.into(),
                label: label.into(),
                icon: None,
                passing: false,
            }));
        }
        let said = |ed: &Editor| ["%b", "%M", "%f"].map(|code| only(ed, code));
        let some = |s: &str| Some(s.to_string());
        ed.show_named(BufferKind::Text, Some("*leetcode*"), "");
        ed.buffer.major_mode = "leetcode-page-mode".into();
        assert_eq!(said(&ed), [some("LeetCode"), None, some("*leetcode*")]);
        ed.show_named(BufferKind::Text, Some("magit-log: zemacs"), "");
        ed.buffer.major_mode = "magit-log-mode".into();
        assert_eq!(said(&ed), [some("Log"), None, some("magit-log: zemacs")]);

        // The state of a page goes the same way, and a page Lisp wrote has no dot.
        ed.show_special(BufferKind::Magit, "Head: main");
        ed.apply(EditorCommand::SetMode(Mode::Magit));
        assert_eq!(["%b", "%m"].map(|code| only(&ed, code)), [some("Magit"), None]);
        ed.show_named(BufferKind::Text, Some("*help: Magit*"), "");
        ed.buffer.modified = true;
        assert_eq!(["%b", "%+"].map(|code| only(&ed, code)), [some("Magit"), None]);

        // A file keeps its mode, even one that is called what the mode is.
        ed.load("all:", Some("/src/Makefile".into()), None);
        ed.buffer.major_mode = "Makefile-mode".into();
        assert_eq!(said(&ed), [some("Makefile"), some("Makefile"), some("/src/Makefile")]);
    }

    /// The mode's colour is the one face a format cannot name, because it is a
    /// different one in each state.
    #[test]
    fn the_mode_face_follows_the_mode() {
        let mut ed = Editor::new();
        ed.load("hello", None, None);
        ed.modeline.clear();
        ed.modeline.push(
            false,
            Spec {
                template: " %m ".into(),
                face: Face::Mode,
                bold: true,
                filled: true,
                ..Spec::default()
            },
        );
        let face = |ed: &Editor| segments(ed, &ed.buffer, true).0[0].face;
        ed.apply(EditorCommand::SetMode(Mode::Insert));
        assert_eq!(face(&ed), Some(HlKind::String));
        ed.apply(EditorCommand::SetMode(Mode::Normal));
        assert_eq!(face(&ed), Some(HlKind::Constant));
        // ...and the pill leaves with the mode when the pane is not the focused
        // one, because `%m` is the only code in it.
        assert!(segments(&ed, &ed.buffer, false).0.is_empty());
    }

    /// A modeline nobody configured still says which buffer you are in and
    /// whether it is saved — a headless editor, or a config that failed to load.
    #[test]
    fn the_default_format_names_the_buffer_and_its_state() {
        let mut ed = Editor::new();
        ed.load("hello", None, None);
        ed.apply(EditorCommand::InsertChar('x'));
        let text = joined(&ed, true);
        assert!(text.contains("Untitled"), "{text}");
        assert!(text.contains('●'), "{text}");
        assert!(text.contains("1:2"), "{text}");
    }
}

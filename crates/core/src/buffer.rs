//! [`Buffer`]: one document, its cursor, and everything that travels with it
//! when another takes the screen; and what can be asked of it — its name, why
//! it refuses an edit, where its lines begin and end, which bracket matches.
//! How its text changes is `edit.rs`.

use super::*;
use crate::change::Changes;
use crate::edit::Snapshot;

/// The major mode of a buffer nothing more specific applies to, as in Emacs.
pub const FUNDAMENTAL: &str = "fundamental-mode";

/// The major mode for a language id, by the same convention Emacs uses:
/// `"rust"` -> `"rust-mode"`. `None` means [`FUNDAMENTAL`].
pub fn major_mode_for(language: Option<&str>) -> String {
    match language {
        // Prose with a grammar: what it wants of an editor is `text-mode`.
        Some("markdown") => "text-mode".into(),
        Some(l) => format!("{l}-mode"),
        None => FUNDAMENTAL.to_string(),
    }
}

/// What a buffer is for. The dashboard is a buffer rather than a mode so it
/// shows up in the buffer switcher and can be put in any window, exactly like
/// Emacs' `*scratch*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferKind {
    Text,
    Scratch,
    Dashboard,
    /// The git status buffer. Its text is generated, so it is never saved.
    Magit,
    /// A commit message being written. `C-c C-c` finishes it.
    CommitMessage,
    /// An interactive rebase's todo list being edited. `C-c C-c` hands it to
    /// git; the plan it belongs to is parked in the app's magit state.
    RebaseTodo,
    /// A directory listing.
    Dired,
    /// A shell. Its text is a flattening of the terminal grid, rewritten every
    /// time the child prints; the grid itself is what gets drawn.
    Terminal,
}

impl BufferKind {
    /// The editing mode a buffer of this kind is entered in.
    pub fn mode(self) -> Mode {
        match self {
            BufferKind::Dashboard => Mode::Dashboard,
            BufferKind::Magit => Mode::Magit,
            BufferKind::Dired => Mode::Dired,
            BufferKind::Terminal => Mode::Terminal,
            _ => Mode::Normal,
        }
    }

    /// Generated buffers have no file behind them and must never be written.
    pub fn is_generated(self) -> bool {
        matches!(
            self,
            BufferKind::Dashboard | BufferKind::Magit | BufferKind::Dired | BufferKind::Terminal
        )
    }
}

/// Why a buffer refuses an edit, or [`ReadOnly::No`].
///
/// Two reasons and they are genuinely different, which is the whole reason this
/// is not a bool: a *generated* buffer has no document to edit — its text is a
/// rendering of state and the next refresh would throw an edit away — while a
/// buffer Lisp has *frozen* has a perfectly good file behind it and is refusing
/// on purpose. The user needs to be told which, because one of them is
/// something they can turn off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadOnly {
    No,
    /// `*dashboard*`, `*magit*`, dired, a terminal.
    Generated,
    /// [`EditorCommand::SetReadOnly`] — org-frozen, and anything else that
    /// wants a file on screen without a way to type into it.
    Claimed,
}

/// What kind of thing a [`Definition`] is, as far as an outline cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefKind {
    Function,
    /// A class, and whatever else has members: a struct, an enum, an `impl`.
    Class,
    Namespace,
}

/// One thing a file defines, in char offsets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Definition {
    pub name: String,
    pub kind: DefKind,
    /// Decorators and a `template <...>` included.
    pub start: usize,
    /// The name itself.
    pub at: usize,
    pub end: usize,
    /// How many of the ones before it in the list this is inside of.
    pub depth: u8,
}

impl Buffer {
    /// The definitions `at` is in, outermost first.
    pub fn defs_around(&self, at: usize) -> impl Iterator<Item = &Definition> {
        let n = self.defs.partition_point(|d| d.start <= at);
        self.defs[..n].iter().filter(move |d| at <= d.end)
    }

    /// `Class.method`, `ns::Class::method`: where `at` is. Empty at the top level.
    pub fn place_name(&self, at: usize) -> String {
        let sep = match self.language.as_deref() {
            Some("c" | "cpp" | "rust") => "::",
            _ => ".",
        };
        self.defs_around(at).map(|d| d.name.as_str()).collect::<Vec<_>>().join(sep)
    }

    /// Carry the definitions along with the text after `[start, start + removed)`
    /// became `inserted` characters, as `adjust_highlights` does the colours.
    pub(crate) fn adjust_defs(&mut self, start: usize, removed: usize, inserted: usize) {
        let end = start + removed;
        let moved = |p: usize| match p {
            p if p >= end => p - removed + inserted,
            p => p.min(start),
        };
        for d in &mut self.defs {
            // What is typed right after one is not in it, until the parse says so;
            // what is typed right before one is not either.
            d.end = if d.end == start && removed == 0 { d.end } else { moved(d.end) };
            (d.start, d.at) = (moved(d.start), moved(d.at));
        }
        self.defs.retain(|d| d.start < d.end);
    }
}

/// Does this buffer wrap its long lines?
///
/// The buffer's own answer when it has one, the editor's otherwise. A free
/// function for `zemacs_render::gutter_on`'s reason, one setting along: three callers ask it — `Editor::visual_lines` so `j` counts screen
/// rows, and the renderer's row count and draw loop — and the last time a rule
/// like this lived in more than one place the two disagreed about every org
/// buffer. It is in core rather than beside `gutter_on` because core is one of
/// the three.
pub fn wraps(buf: &Buffer, set: &Settings) -> bool {
    buf.line_overflow.unwrap_or(set.line_overflow) == LineOverflow::Wrap
}

/// A text document plus a cursor expressed as a character index into the rope.
pub struct Buffer {
    /// Stable handle. Windows refer to buffers by this, never by index.
    pub id: BufferId,
    pub kind: BufferKind,
    /// lisp-api: this buffer refuses every edit, because a mode said so.
    ///
    /// Per buffer and not per mode, for the reason [`Buffer::line_numbers`]
    /// gives: a split routinely shows two documents, and "the mode the image
    /// last entered" is not a fact about the one you are typing into. A mode
    /// sets it on entry and clears it on exit, exactly as it would a claim on a
    /// setting, and the flag travels with the buffer between
    /// [`Editor::buffer`] and [`Editor::others`] like the undo history does.
    ///
    /// Deliberately *not* folded into [`BufferKind`]. A generated buffer is a
    /// view with no document behind it; this is an ordinary file buffer whose
    /// mode has decided you are reading rather than writing, and it must still
    /// save, still highlight, and still be an honest `.org` file when the mode
    /// is turned off. See [`ReadOnly`].
    pub read_only: bool,
    pub text: Rope,
    pub cursor: usize,
    /// The other cursors, while there are several: `evil/cursors.rs`.
    pub(crate) carets: Vec<evil::Caret>,
    pub path: Option<PathBuf>,
    /// lisp-api: the name Lisp asked for, for a buffer with no file behind it.
    /// Outranks everything in [`Buffer::name`] — a `*Messages*` made by
    /// `create-buffer` would otherwise be called `*untitled*` like every other
    /// pathless text buffer. `None` for every buffer the editor made itself, so
    /// the existing naming rules are untouched.
    pub given_name: Option<String>,
    pub modified: bool,
    /// Language id for tree-sitter, e.g. `"rust"`, `"lisp"`. `None` = plain text.
    pub language: Option<String>,
    /// The buffer's major mode: `"org-mode"`, `"rust-mode"`, … Exactly one,
    /// derived from the file name unless Lisp sets it. This is a *different*
    /// axis from [`Mode`], which is the modal editing state — a buffer is in
    /// org-mode whether you are in Normal or Insert.
    pub major_mode: String,
    /// Whether *this buffer* shows a line-number gutter. `None` follows the
    /// editor-wide [`Settings::line_numbers`].
    ///
    /// Per buffer and not per editor, because the gutter is drawn per *pane*
    /// and two panes routinely show different kinds of thing. The mode-local
    /// machinery in `runtime/modes/modes.lisp` cannot express that: its
    /// settings are global by construction, so `org-mode` claiming the gutter
    /// off took it off in the code buffer beside it too, and which pane won
    /// depended on which mode was entered last.
    ///
    /// Recomputed whenever the buffer's major mode is set — see
    /// [`Editor::gutter_for_mode`] — so it is a cache of a decision, never a
    /// second place to state one.
    pub line_numbers: Option<bool>,
    /// The column measure *this buffer* is held to and centred in, or `None` to
    /// follow the editor-wide [`Settings::text_width`].
    ///
    /// [`Buffer::line_numbers`]' argument, one setting along, and it arrived the
    /// same way: `org-mode` claims 80 columns, a terminal claims none, and with
    /// one measure in the editor the pane that won was whichever mode had been
    /// entered last. Focusing a shell in a split therefore un-centred the org
    /// document beside it — the text did not move, the *measure* did, in a pane
    /// nobody had touched.
    ///
    /// Stamped by [`EditorCommand::SetTextWidth`] rather than recomputed from a
    /// table, which is the one difference from the gutter and is what keeps a
    /// second policy list out of core: `runtime/modes/modes.lisp` re-pushes
    /// every claimed setting whenever the modes change, and it does that *for
    /// the buffer that just entered one*. So the value arriving here is always
    /// about this buffer, and the editor-wide setting stays what it always was —
    /// the baseline a buffer nobody has claimed anything about is drawn at.
    pub text_width: Option<usize>,
    /// Whether *this buffer* wraps its long lines, or `None` to follow the
    /// editor-wide [`Settings::line_overflow`].
    ///
    /// [`Buffer::text_width`]' argument, one setting along, and reported the
    /// same way: two frames, one on prose with `visual-line` on and one on a
    /// `.rs`, and clicking into the second un-wrapped the *first* — a window
    /// nobody had touched reflowed because the setting behind it was the
    /// editor's and there is one of it. The same thing happens in a split, and
    /// it is the same bug: `wrap` is a fact about the document, and a pane draws
    /// a document.
    ///
    /// Stamped by [`EditorCommand::SetLineOverflow`], exactly as `text_width`
    /// is: `runtime/modes/modes.lisp` re-resolves every claimed setting on each
    /// buffer switch and pushes it *for the buffer that is now on screen*, so
    /// the value arriving here is always about this buffer. The editor-wide
    /// setting stays what it always was — the baseline for a buffer no mode has
    /// claimed anything about.
    pub line_overflow: Option<LineOverflow>,
    /// Minor modes, on top of the major one. Order is the order enabled.
    pub minor_modes: Vec<String>,
    /// Scroll position, parked here while another buffer is on screen.
    pub saved_scroll: usize,
    /// Unix mode bits of the file behind this buffer, for the modeline. Set by
    /// the app when the file is read or written; core cannot stat anything.
    pub file_mode: Option<u32>,
    /// The file's modification time as of the last read or write *by this
    /// buffer* — Emacs' `visited-file-modtime`, and the answer to "has anyone
    /// else touched this since I last looked?"
    ///
    /// Set by the app for the same reason [`Buffer::file_mode`] is: core cannot
    /// stat anything. It lives on the buffer rather than in a side table keyed
    /// by path because the question is about *this document's* view of the file
    /// — two buffers on one path can honestly disagree about when they last
    /// synced, and a path-keyed table would have to pick one of them.
    ///
    /// `None` for a buffer with no file behind it yet, which is what makes
    /// `:w newfile` skip the check instead of asking about a file nobody has
    /// read.
    pub visited: Option<std::time::SystemTime>,
    /// Syntax spans for *this* buffer's text, recomputed by the app.
    ///
    /// Per buffer rather than per editor, and that is the whole point: a split
    /// showing two files draws both, and parking a buffer keeps its colours
    /// rather than throwing them away because some other buffer became live.
    /// Only the live buffer can be edited, so a parked buffer's spans stay
    /// valid for as long as it is parked.
    pub highlights: Vec<Span>,
    /// Where the command was run whose output this is, for an output pane: what the
    /// paths in it are relative to. `None` for every other buffer.
    pub directory: Option<PathBuf>,
    /// The functions, classes and namespaces in it, outermost first and down the
    /// file, from the same parse as [`Buffer::highlights`] and moved by edits in
    /// the same way until the next one lands.
    pub defs: Vec<Definition>,
    /// Errors and warnings in it, as whoever checks it last said: what the
    /// modeline's `%E` and `%W` are. See [`EditorCommand::SetProblems`](crate::EditorCommand).
    pub problems: (usize, usize),
    /// What has happened to this text, for anything that has to keep a copy of
    /// it in step — the syntax thread's tree, the image, a language server.
    ///
    /// Per buffer and travelling with it, for the same reason the undo history
    /// and the markers do: a change log is a fact about a *document*, and a
    /// reader that had one buffer's edits applied to another's copy would be
    /// worse off than a reader with no log at all.
    pub(crate) changes: Changes,
    /// The line being typed on, what its beginning is inside of, and the edit
    /// count that was true at: see [`Buffer::line_within`].
    pub(crate) within: Option<(u64, usize, evil::Within)>,
    /// Undo history lives with the buffer, not the editor: switching files
    /// must not let one buffer's `u` restore another's text.
    pub(crate) undo: Vec<Snapshot>,
    pub(crate) redo: Vec<Snapshot>,
    /// Markers into *this* text, and they travel with it: the buffer is moved
    /// between [`Editor::buffer`] and [`Editor::others`] on every switch, so
    /// riding along is what keeps a marker naming the document it was made in.
    pub(crate) markers: marker::Markers,
    /// Overlays over *this* text, travelling with it for the same reason, and
    /// adjusted by the same `splice`. Per buffer rather than per editor, exactly
    /// as the undo history is — an overlay is about a document, not about the
    /// editor that happens to be showing it.
    pub(crate) overlays: overlay::Overlays,
    /// What git says about these lines, moved by the same `splice` for the same
    /// reason. Filled in by the app; see [`git_marks`].
    pub git: GitMarks,
    /// A pixel-space page drawn *instead of* this buffer's text, or `None` for
    /// every buffer that is a grid of cells — which is nearly all of them.
    ///
    /// On the buffer rather than on the [`Window`], and that is the whole
    /// integration: a scene follows its document from pane to pane, which is
    /// what a split showing the same document twice needs; the modeline, the
    /// buffer list, `switch-to-buffer` and killing all keep working unchanged,
    /// because it is still a buffer; and there is no id space and no editor-side
    /// table, because Lisp never names a scene, it names a buffer. See
    /// [`scene`] for the argument written out.
    ///
    /// Set only through [`EditorCommand::SetScene`], which is also what claims
    /// the buffer read-only: a scene is not an editing surface, and a document
    /// you could type into while looking at a rendering of it would be two
    /// documents.
    pub scene: Option<zemacs_gui::Scene>,
    /// What [`Buffer::read_only`] said before a scene claimed this buffer.
    ///
    /// A scene freezes the buffer it is installed on, so taking one away has to
    /// hand back whatever was there before rather than simply thawing: a mode
    /// that shows a page over a file `org-frozen` had already frozen must not
    /// unfreeze it on the way out. Meaningless while [`Buffer::scene`] is
    /// `None`, which is why it is private — nothing outside this file should be
    /// reading a flag that is only half of a pair.
    read_only_before_scene: bool,
    /// The Lisp function that reads and writes this buffer's file, when its
    /// text is a *rendering* of the file rather than the file itself.
    ///
    /// A notebook is the first: `foo.ipynb` is JSON on disk and cells in the
    /// buffer, and writing the buffer's text over the file would replace the
    /// notebook with a picture of it. So `:w` asks Lisp, `(CODEC :save ID
    /// "PATH")`, which answers with [`EditorCommand::SaveText`]; and a revert
    /// takes the file's text as usual and then asks `(CODEC :load ID "PATH")`
    /// to render it again. Everything else about saving — the read-only
    /// refusal, "no changes", the changed-on-disk question, backups, the
    /// atomic write, remote files — stays where it is and applies unchanged.
    ///
    /// A printed symbol, `ZEMACS::NOTEBOOK-CODEC`, since all core may hold of
    /// Lisp is text. Set by [`EditorCommand::SetCodec`]; never cleared by
    /// leaving a mode, because the buffer's text is still a rendering then.
    pub codec: Option<String>,
}

impl Buffer {
    pub fn from_str(s: &str) -> Self {
        Self {
            id: 0,
            kind: BufferKind::Text,
            read_only: false,
            text: Rope::from_str(s),
            cursor: 0,
            carets: Vec::new(),
            path: None,
            given_name: None,
            modified: false,
            language: None,
            // Follow the editor until something decides otherwise, which is
            // what makes a buffer nobody has an opinion about look like every
            // other one.
            line_numbers: None,
            line_overflow: None,
            text_width: None,
            major_mode: FUNDAMENTAL.into(),
            minor_modes: Vec::new(),
            saved_scroll: 0,
            file_mode: None,
            visited: None,
            highlights: Vec::new(),
            directory: None,
            defs: Vec::new(),
            problems: (0, 0),
            changes: Changes::default(),
            within: None,
            undo: Vec::new(),
            redo: Vec::new(),
            markers: marker::Markers::default(),
            overlays: overlay::Overlays::default(),
            git: GitMarks::default(),
            scene: None,
            read_only_before_scene: false,
            codec: None,
        }
    }

    /// Show a scene instead of this buffer's text, or — with `None` — stop.
    ///
    /// The read-only flag moves with it, because `docs/gui.org` says a scene is
    /// not an editing surface and this is where that is enforced: installing
    /// one claims the buffer exactly as `org-frozen` does, and clearing one
    /// hands back the claim the buffer had before, so a page shown over a file
    /// does not leave the file frozen once the page is gone.
    ///
    /// Idempotent in both directions. Replacing one scene with the next does
    /// *not* re-record the flag — a mode that rebuilds its page whenever
    /// anything changes would otherwise record the read-only it imposed itself
    /// and could never let go — and clearing a scene that was never there
    /// leaves the flag alone, because a mode's exit hook runs whether or not
    /// its entry did.
    ///
    /// **A swap carries the reader's place across.** A scene is built whole and
    /// swapped in, which is the right API and would otherwise mean that a
    /// curriculum re-rendering because one problem's state changed throws
    /// somebody on page nine back to page one. So replacing a scene keeps the
    /// outgoing offset and ignores whatever the incoming one carried; clearing
    /// and installing later starts at the top, which is right, because that is
    /// a different document arriving rather than the same one re-rendered.
    pub(crate) fn set_scene(&mut self, scene: Option<zemacs_gui::Scene>) {
        match (self.scene.is_some(), scene) {
            (false, Some(s)) => {
                self.read_only_before_scene = self.read_only;
                self.read_only = true;
                self.scene = Some(s);
            }
            (true, Some(mut s)) => {
                // Carried raw and deliberately *not* clamped: the new page may
                // be shorter than the offset, and the height that would say so
                // belongs to a laid-out scene, which needs a font this crate
                // cannot see. So this number is a request rather than a
                // position until the app has clamped it — see `scroll_scene` in
                // `crates/app`, which is where every write of a scroll offset on
                // that side goes through.
                s.scroll = self.scene.as_ref().map_or(0, |old| old.scroll);
                self.scene = Some(s);
            }
            (true, None) => {
                self.scene = None;
                self.read_only = self.read_only_before_scene;
            }
            (false, None) => {}
        }
    }

    /// Why this buffer refuses an edit, if it does.
    ///
    /// The one predicate, asked by [`Editor::apply`], by the `i` guard in
    /// `evil/normal.rs` and by `(buffer-read-only-p)` — the same reason
    /// [`overlay::fold_hiding`] is one predicate. A buffer the renderer draws
    /// as read-only and a buffer the keyboard treats as read-only must be the
    /// same buffer, or the modeline lies.
    pub fn read_only(&self) -> ReadOnly {
        match (self.kind.is_generated(), self.read_only) {
            (true, _) => ReadOnly::Generated,
            (false, true) => ReadOnly::Claimed,
            (false, false) => ReadOnly::No,
        }
    }

    /// Every overlay on this buffer, in creation order — which is also the
    /// order the renderer resolves conflicts in, most recent winning. For the
    /// ones on a line, ask [`Buffer::overlays_on`].
    ///
    /// Public where the markers are not, because the renderer draws *inactive*
    /// panes too and reaches their buffers through
    /// [`Editor::buffer_by_id`](Editor::buffer_by_id).
    pub fn overlays(&self) -> &[overlay::Overlay] {
        self.overlays.all()
    }

    /// Display name for the status line and the buffer switcher.
    pub fn name(&self) -> String {
        // lisp-api: a name Lisp gave wins over both, because a buffer it made
        // has neither a path nor a kind of its own to be named after.
        if let Some(name) = &self.given_name {
            return name.clone();
        }
        match (&self.path, self.kind) {
            (Some(p), _) => p
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.display().to_string()),
            (None, BufferKind::Dashboard) => "*dashboard*".into(),
            (None, BufferKind::Scratch) => "*scratch*".into(),
            (None, BufferKind::Magit) => "*magit*".into(),
            (None, BufferKind::Dired) => "*dired*".into(),
            (None, BufferKind::Terminal) => "*terminal*".into(),
            (None, BufferKind::CommitMessage) => "COMMIT_EDITMSG".into(),
            (None, BufferKind::RebaseTodo) => "git-rebase-todo".into(),
            (None, BufferKind::Text) => "*untitled*".into(),
        }
    }

    /// True for a throwaway buffer that opening a file should replace rather
    /// than stack behind. `*dashboard*` and `*scratch*` are never throwaway,
    /// however empty they look — they are named buffers you can come back to.
    pub(crate) fn is_pristine(&self) -> bool {
        self.kind == BufferKind::Text
            && self.path.is_none()
            // lisp-api: and neither is a buffer Lisp named. `(create-buffer
            // "*xref*")` then `find-file` must not quietly reuse the buffer
            // whose name something is about to look up.
            && self.given_name.is_none()
            && !self.modified
            && self.len_chars() == 0
    }

    pub fn len_chars(&self) -> usize {
        self.text.len_chars()
    }

    pub fn len_lines(&self) -> usize {
        self.text.len_lines()
    }

    /// The last line the cursor may sit on — vim's count, not the rope's.
    ///
    /// A rope counts the empty string after a trailing newline as a line, and
    /// very nearly every file ends in one. So `len_lines() - 1` names a line
    /// that is not there, and everything reaching for "the last line" landed on
    /// it: `G` put the cursor on a row with no text, `j` walked onto it, `}`
    /// stopped short of the real last paragraph, and `dd` on the actual last
    /// line computed its range against a phantom.
    ///
    /// `"one\ntwo\n"` is two lines here, as it is in vim and in `wc -l`.
    /// `"one\ntwo"` is also two, and the second one is real — which is the
    /// distinction this has to make and the reason it is not simply a subtract.
    pub fn last_line(&self) -> usize {
        let last = self.len_lines().saturating_sub(1);
        let trailing_newline = self.char_at(self.len_chars().saturating_sub(1)) == Some('\n');
        if last > 0 && trailing_newline && self.line_len(last) == 0 {
            last - 1
        } else {
            last
        }
    }

    /// `line`'s leading whitespace, as the string to repeat.
    ///
    /// What `o` and `O` open the new line with: vim's `autoindent`, which evil
    /// leaves on, and without which every `o` in indented code is followed by
    /// retyping the indent you were already at.
    pub fn line_indent(&self, line: usize) -> String {
        let start = self.line_start(line);
        (0..self.line_len(line))
            .map(|i| self.text.char(start + i))
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect()
    }

    /// True when `line` ends with something that opens a block — see
    /// [`Settings::indent_openers`].
    ///
    /// Tested against the line with its trailing whitespace removed, so a `{`
    /// you left a space after still counts, and against a *comment-free* line it
    /// deliberately does not: `if x: # note` is a line that opens a block and a
    /// suffix test says it does not. That is the known cost of not parsing, and
    /// it fails in the direction that leaves you where you were rather than
    /// indenting text you did not mean to indent.
    fn opens_block(&self, line: usize, openers: &[String]) -> bool {
        if openers.is_empty() {
            return false;
        }
        let start = self.line_start(line);
        let text: String = (0..self.line_len(line))
            .map(|i| self.text.char(start + i))
            .collect();
        let text = text.trim_end();
        openers.iter().any(|o| !o.is_empty() && text.ends_with(o.as_str()))
    }

    /// The indentation a line opened *after* `line` should start with: what
    /// `line` had, plus one step when it opened a block.
    ///
    /// One function because the three keys that open a line — `Enter`, `o` and
    /// `O` — have to agree, and they did not: `o` and `O` carried the previous
    /// indent and `Enter` carried nothing, so the same gesture written two ways
    /// produced two different lines.
    pub fn indent_after(&self, line: usize, openers: &[String], tab: usize) -> String {
        let mut indent = self.line_indent(line);
        if self.opens_block(line, openers) {
            // Spaces, because that is what `Tab` inserts here — see
            // `insert_key`. A buffer indented with tabs keeps its tabs (they came
            // from `line_indent`) and gains a step of spaces, which is what any
            // editor without a tabs-versus-spaces setting does.
            indent.push_str(&" ".repeat(tab.max(1)));
        }
        indent
    }

    /// The bracket matching the one at `pos`, or the one just before it.
    ///
    /// Both directions from one function because both callers want both: `%`
    /// jumps from either end of a pair, and the paren highlight has to light up
    /// the partner whether point is on the opener or just past the closer —
    /// which is where point sits the instant you finish typing one.
    ///
    /// ponytail: brackets in strings and comments count. Skipping them needs the
    /// syntax spans, which arrive on a different thread and a frame late, so a
    /// matcher that consulted them would answer differently depending on when it
    /// was asked. Nesting is honoured, which is what makes it useful at all;
    /// `"("` in a string is the known wrong answer.
    pub fn matching_bracket(&self, pos: usize) -> Option<usize> {
        const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
        // On a bracket, or — for the closer only — just past one. Point after a
        // freshly typed `)` is the case the highlight exists for.
        let at = |i: usize| self.char_at(i);
        let (from, c) = match at(pos).filter(|c| PAIRS.iter().any(|(o, k)| c == o || c == k)) {
            Some(c) => (pos, c),
            None => {
                let back = pos.checked_sub(1)?;
                let c = at(back).filter(|c| PAIRS.iter().any(|(_, k)| c == k))?;
                (back, c)
            }
        };
        let (open, close, forward) = match PAIRS.iter().find(|(o, _)| *o == c) {
            Some(&(o, k)) => (o, k, true),
            None => {
                let &(o, k) = PAIRS.iter().find(|(_, k)| *k == c)?;
                (o, k, false)
            }
        };
        let mut depth = 0i32;
        let n = self.len_chars();
        let mut i = from;
        loop {
            match at(i) {
                Some(ch) if ch == open => depth += 1,
                Some(ch) if ch == close => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                return Some(i);
            }
            i = match forward {
                true if i + 1 < n => i + 1,
                false if i > 0 => i - 1,
                _ => return None,
            };
        }
    }

    /// The zero-based line `pos` falls on, clamped to the document.
    ///
    /// The clamp is the whole reason this is a method: `Rope::char_to_line`
    /// *panics* one past the end, and the offsets asking come from arithmetic in
    /// Lisp, from a motion target computed against a buffer an edit has since
    /// shortened, and from a marker restored across an undo. A dozen callers
    /// spelled the guard out for themselves, which is a dozen chances to be the
    /// one that did not.
    pub(crate) fn line_of(&self, pos: usize) -> usize {
        self.text.char_to_line(pos.min(self.len_chars()))
    }

    /// (line, column) of the cursor, both zero-based.
    pub fn cursor_line_col(&self) -> (usize, usize) {
        let line = self.line_of(self.cursor);
        let line_start = self.text.line_to_char(line);
        (line, self.cursor - line_start)
    }

    pub fn line_start(&self, line: usize) -> usize {
        self.text.line_to_char(line.min(self.len_lines().saturating_sub(1)))
    }

    /// Number of characters on `line`, excluding the trailing newline.
    pub fn line_len(&self, line: usize) -> usize {
        if line >= self.len_lines() {
            return 0;
        }
        let slice = self.text.line(line);
        let mut n = slice.len_chars();
        if n > 0 && slice.char(n - 1) == '\n' {
            n -= 1;
        }
        n
    }

    /// Char index just past the last character of `line`, newline excluded.
    pub fn line_end(&self, line: usize) -> usize {
        self.line_start(line) + self.line_len(line)
    }

    pub fn char_at(&self, i: usize) -> Option<char> {
        (i < self.len_chars()).then(|| self.text.char(i))
    }

    /// First non-whitespace column of `line`.
    pub fn first_non_blank(&self, line: usize) -> usize {
        let start = self.line_start(line);
        let len = self.line_len(line);
        for i in 0..len {
            if !self.text.char(start + i).is_whitespace() {
                return start + i;
            }
        }
        start
    }

    /// The last complete top-level `(...)` form ending at or before `pos`.
    ///
    /// Scanned *forward* from the start of the buffer rather than backward from
    /// the cursor, because `;` comments can only be recognised by reading a
    /// line from its beginning — scanning backward, a `)` inside a comment is
    /// indistinguishable from a real one.
    pub fn last_top_level_form(&self, pos: usize) -> Option<(usize, usize)> {
        let pos = pos.min(self.len_chars());
        let (mut depth, mut start) = (0usize, 0usize);
        let (mut in_string, mut in_comment, mut escaped) = (false, false, false);
        let mut found = None;

        for (i, c) in self.text.chars().take(pos).enumerate() {
            if escaped {
                escaped = false;
                continue;
            }
            match c {
                '\\' if in_string => escaped = true,
                '"' if !in_comment => in_string = !in_string,
                '\n' if in_comment => in_comment = false,
                ';' if !in_string => in_comment = true,
                _ if in_string || in_comment => {}
                '(' => {
                    if depth == 0 {
                        start = i;
                    }
                    depth += 1;
                }
                ')' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        found = Some((start, i + 1));
                    }
                }
                _ => {}
            }
        }
        found
    }

    pub fn slice_string(&self, start: usize, end: usize) -> String {
        let n = self.len_chars();
        let (start, end) = (start.min(n), end.min(n));
        if start >= end {
            return String::new();
        }
        self.text.slice(start..end).to_string()
    }

    pub(crate) fn move_cursor(&mut self, dir: Direction) {
        let (line, col) = self.cursor_line_col();
        match dir {
            Direction::Left => {
                if col > 0 {
                    self.cursor -= 1;
                }
            }
            Direction::Right => {
                if col < self.line_len(line) {
                    self.cursor += 1;
                }
            }
            Direction::Up => {
                if line > 0 {
                    self.move_to_line_col(line - 1, col);
                }
            }
            Direction::Down => {
                if line + 1 < self.len_lines() {
                    self.move_to_line_col(line + 1, col);
                }
            }
        }
    }

    pub fn move_to_line_col(&mut self, line: usize, col: usize) {
        let line = line.min(self.len_lines().saturating_sub(1));
        let target_col = col.min(self.line_len(line));
        self.cursor = self.line_start(line) + target_col;
    }
}

pub(crate) fn line_col_of(buf: &Buffer, at: usize) -> (usize, usize) {
    let line = buf.text.char_to_line(at);
    (line, at - buf.line_start(line))
}

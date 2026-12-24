//! zemacs-core — the pure editor model.
//!
//! No GPU, no Lisp, no filesystem policy. This crate owns the document
//! (`Buffer`), the modal state machine (`Mode`), the single mutation channel
//! (`EditorCommand`), and the input translator (`Editor::handle_key`, in
//! [`evil`]).
//!
//! Design rule, unchanged from v0: every change to the *document* flows through
//! [`Editor::apply`] so there is exactly one writer. `handle_key` is the
//! translator from raw key events into commands; it may touch ephemeral UI
//! state (command line, pending operator, counts) but never the document.

pub mod dashboard;
pub mod display;
pub mod evil;
pub mod frame;
pub mod fuzzy;
pub mod git_marks;
pub mod links;
pub mod marker;
pub mod minibuffer;
pub mod modeline;
pub mod overlay;
pub mod query;
pub mod rows;
pub mod scene;
pub mod session;
pub mod settings;

mod buffer;
mod change;
mod command;
mod edit;
mod handles;
mod keys;
mod popup;
mod selection;
mod switch;
mod theme;
mod view;

use std::collections::HashMap;
use std::path::PathBuf;

pub use ropey::Rope;

use theme::clamp3;

pub use buffer::{major_mode_for, wraps, Buffer, BufferKind, ReadOnly, FUNDAMENTAL};
pub use change::Change;
pub use command::{CompletionEdit, EditorCommand};
pub use dashboard::Dashboard;
pub use evil::Cursors;
pub use frame::{BufferId, Frame, Rect, Window, WindowId};
pub use git_marks::{hunk_at, GitHunk, GitMarks, HunkKind};
pub use keys::{normalize_keys, Direction, Key, Mode};
pub use marker::{Insertion, MarkerId};
pub use minibuffer::{grep_spans, CompletionStyle, Preview, PreviewSource, Prompt, PromptKind};
pub use overlay::{fold_hiding, fold_starts_in, Image, ImageId, Overlay, OverlayEdit, OverlayId};
pub use popup::{Completion, ContextMenu, Notice, Tooltip};
pub use settings::{LineOverflow, Settings};
pub use theme::{FaceStyle, HlKind, Span, Theme};

/// The editor, as the app and the Lisp image both hold it.
///
/// One writer at a time rather than one writer forever: `apply` is still the
/// only way the document changes, but it is now reachable from the Lisp thread
/// too. The lock is meant to be held for a single operation — a read, an
/// `apply`, one frame's drawing — and never across a wait.
pub type Shared = std::sync::Arc<std::sync::Mutex<Editor>>;

/// How a thread that is not the main one says "there is something to draw".
///
/// The main loop parks in `SDL_WaitEventTimeout` and every other thread reaches
/// the editor through the mutex above, raising no window event. Without this
/// the loop's only way to notice a change made off the event queue was to wake
/// on a timer and look — sixty times a second, forever, for the once an hour
/// something is actually there. This is that timer, replaced by the signal it
/// was standing in for.
///
/// A global rather than a handle threaded through six constructors, for the
/// same reason [`Editor::generation`] is a counter rather than a callback: the
/// producers are in four crates that have no business knowing what a window is,
/// and there is exactly one editor per process by construction. `None` until
/// the app installs one, which is what keeps every test and every headless
/// caller working with no waker at all.
static WAKE: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

/// Install the process's waker. The second call is ignored.
pub fn set_waker(f: impl Fn() + Send + Sync + 'static) {
    let _ = WAKE.set(Box::new(f));
}

/// Ask the main loop to come round. Cheap enough to call per primitive: the
/// installed waker coalesces, so a Lisp loop calling `(point)` ten thousand
/// times raises one event, not ten thousand.
pub fn wake() {
    if let Some(f) = WAKE.get() {
        f();
    }
}

/// When the Lisp work now running first wrote to the editor, as milliseconds
/// since [`hold_origin`] plus one; 0 when nothing is half-written.
///
/// Every primitive takes the editor lock on its own, so a redraw written as
/// "delete this line's overlays, make them again" could be drawn between the two
/// halves: the markup flashed bare under every keystroke, and a full org-modern
/// pass or a notebook redecorate flashed the whole buffer. The draw loop asks
/// [`frame_held`] and waits for the work to finish instead — bounded, so a
/// long-running form (a cold LaTeX pass) still shows its progress.
static HELD_SINCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn hold_origin() -> std::time::Instant {
    static ORIGIN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    *ORIGIN.get_or_init(std::time::Instant::now)
}

/// The Lisp thread wrote to the editor. The first write since it was last idle
/// starts the hold; later ones do not extend it.
pub fn lisp_wrote() {
    let now = hold_origin().elapsed().as_millis() as u64 + 1;
    let _ = HELD_SINCE.compare_exchange(
        0,
        now,
        std::sync::atomic::Ordering::Relaxed,
        std::sync::atomic::Ordering::Relaxed,
    );
}

/// The Lisp thread has nothing left queued: what it wrote is whole.
pub fn lisp_idle() {
    if HELD_SINCE.swap(0, std::sync::atomic::Ordering::Relaxed) != 0 {
        wake();
    }
}

/// True while Lisp is part-way through writing and has been for less than `cap`.
///
/// ponytail: one cap for every form, 32 ms — two frames at 60 Hz, long enough
/// for a line or a whole-buffer org-modern pass and short enough that a key
/// typed meanwhile is not felt. A form slower than that is drawn as it goes, as
/// before; per-form budgets are the upgrade if one needs to stay atomic longer.
pub fn frame_held(cap: std::time::Duration) -> bool {
    let since = HELD_SINCE.load(std::sync::atomic::Ordering::Relaxed);
    since != 0 && hold_origin().elapsed().as_millis() as u64 + 1 - since < cap.as_millis() as u64
}

/// The whole editor model: document, mode, settings, and ephemeral input state.
pub struct Editor {
    /// The buffer on screen. Kept as a plain field (rather than an index into
    /// a list) so the renderer and every motion stay written against one
    /// obvious thing.
    pub buffer: Buffer,
    /// The other open buffers, most recently visited first.
    pub others: Vec<Buffer>,
    /// One per OS window. Always at least one.
    pub frames: Vec<frame::Frame>,
    pub focus_frame: usize,
    next_buffer_id: BufferId,
    next_marker_id: MarkerId,
    next_overlay_id: OverlayId,
    /// Every bitmap an overlay can point at, keyed by what produced it — a hash
    /// of the LaTeX source, the dpi and the colour, so previewing the same
    /// fragment twice is one entry and the renderer's texture for it survives.
    ///
    /// Per *editor* rather than per buffer: it is a cache of rendered pixels,
    /// like the theme is a table of colours, and nothing about it belongs to one
    /// document. This said "nothing evicts" for a long time and no longer does:
    /// [`Editor::prune_images`] drops every entry no buffer's overlays, no
    /// buffer's scene and not the dashboard still names, and it runs whenever an
    /// edit or an overlay command actually let go of one.
    images: HashMap<ImageId, Image>,
    /// The em, in the device pixels the renderer draws with — `font_size` times
    /// the display's scale factor, which core cannot know and the renderer parks
    /// here once a frame, exactly as it does `viewport_lines`. A LaTeX preview
    /// has to be rasterised at this size or it comes out half-height on a
    /// Retina display.
    pub font_px: f32,
    /// The focused pane's page area in device pixels, `(width, height)` — the
    /// box a scene is laid out in. Parked by the renderer beside `font_px`, and
    /// for the same reason: a PDF page fitted to the window has to be rendered
    /// at a size only the renderer knows.
    pub viewport_px: (i32, i32),
    /// Command names published by the Lisp image, for `M-x` completion.
    pub commands: Vec<String>,
    /// What has been answered to prompts before, oldest first, so `M-p` in a
    /// prompt can walk back through it.
    ///
    /// One flat log tagged by kind rather than a list per kind: walking filters
    /// it, which is a scan of at most [`HISTORY_LIMIT`] entries on a keypress a
    /// human made, and it costs no map, no `Hash` on [`PromptKind`] and no
    /// decision about what to do with a kind nobody has typed into yet.
    pub prompt_history: Vec<(PromptKind, String)>,
    /// Mode hooks waiting to be run. Core records that a hook is due; the app
    /// drains this and asks the Lisp image to run each one, since core cannot
    /// call Lisp itself.
    pub pending_hooks: Vec<String>,
    /// Buffers whose text was replaced under them and which want a fresh parse.
    /// The same division of labour as [`Editor::pending_hooks`] one line up, and
    /// for the same reason: highlighting happens on a thread core does not own,
    /// so core can only record that it is due.
    ///
    /// A *parked* buffer is what this exists for. The live one bumps the
    /// revision and gets re-parsed for that alone; the buffer nobody is looking
    /// at has no such signal and used to sit uncoloured until it was visited.
    pub pending_highlight: Vec<BufferId>,
    /// Lisp forms the app should evaluate, in order, on its next pass.
    ///
    /// What a codec buffer's save and revert are asked through (see
    /// [`Buffer::codec`]): those run in the app's file code, which has an
    /// `&mut Editor` and no handle on the image. Forms rather than names,
    /// unlike [`Editor::pending_hooks`], because the call is meaningless
    /// without the buffer and path it is about.
    pub pending_lisp: Vec<String>,
    /// Codec saves asked of Lisp and not yet answered — what lets `:wq` on a
    /// notebook wait for its file to be written instead of quitting first.
    pub codec_saves: usize,
    pub mode: Mode,
    pub settings: Settings,
    pub theme: Theme,
    pub dashboard: Dashboard,

    /// User keymap: (mode, "g d") -> Lisp function name. Consulted before the
    /// built-in Evil grammar, which is how Lisp config wins.
    pub keymap: HashMap<(Mode, String), String>,
    /// Bindings for a *major or minor* mode, keyed by its name. `define-key`
    /// picks this map when the mode name is not an editing mode, so
    /// `(define-key "org-mode" ...)` needs no new primitive.
    pub mode_keymap: HashMap<(String, String), String>,
    /// Major modes whose buffers show no gutter, lowercased. Set from Lisp; see
    /// [`Editor::gutter_for_mode`].
    pub no_gutter_modes: Vec<String>,

    /// `Some` while the `:` or `/` prompt is active.
    pub prompt: Option<Prompt>,
    /// The picker's preview pane, filled by the app. See [`Preview`].
    pub preview: Option<Preview>,
    /// What a [`PromptKind::Confirm`] runs if the answer is `yes`. Parked here
    /// for exactly as long as that prompt is open — [`Editor::confirm`] sets it,
    /// and both accepting and cancelling take it back out, so a question that
    /// was answered "no" cannot leave a loaded gun behind for the next one.
    pub pending_confirm: Option<Box<EditorCommand>>,
    /// Last message, shown in the status line.
    pub status: String,
    /// A line a *mode* keeps on the modeline, drawn by `%N`.
    ///
    /// The difference from [`Editor::status`] is how long it is true for.
    /// `status` is the last thing that *happened* and is replaced by the next
    /// thing; this is a standing fact about a mode that is running — how many
    /// files a watcher has seen, that a transcription is in flight — and it stays
    /// until the mode itself takes it down. A mode reporting that through
    /// `message` would either be talking over every other message in the editor
    /// or be silent by the time you looked.
    ///
    /// Empty is the ordinary state, and a `%N` segment vanishes when it is empty
    /// — see [`Fields::expand`], which drops a segment whose every code came back
    /// blank. So a mode that has nothing to say costs no space on the strip.
    pub modeline_note: String,
    /// Every message, oldest first, capped at [`MESSAGE_LIMIT`]. The status line
    /// only ever shows the last one, so this is the only record that a message
    /// which was immediately replaced was ever produced at all.
    pub messages: Vec<String>,
    pub should_quit: bool,

    /// Bumped on every document mutation; the app re-highlights when it moves.
    pub revision: u64,
    /// Bumped whenever *anything the screen is made of* changes — the document,
    /// the cursor, the mode, a prompt, a message, an overlay, the frame layout.
    ///
    /// [`Editor::revision`]'s coarser sibling, and it exists for the app's draw
    /// loop rather than for the highlighter: an editor nobody is touching used
    /// to redraw at the display's refresh rate and throw every frame away when a
    /// digest of the draw calls said it was identical. That is correct and it is
    /// a couple of milliseconds of CPU per display frame spent proving nothing
    /// happened.
    ///
    /// **Conservative on purpose.** Over-counting costs a frame that was going
    /// to be drawn anyway; under-counting leaves a stale screen. So every
    /// [`Editor::apply`] bumps it whether or not the command changed anything,
    /// every keystroke bumps it, and every Lisp primitive that takes the editor
    /// mutably bumps it — which is the one signal that catches the image editing
    /// the buffer through the shared mutex, since that raises no window event.
    ///
    /// Writers outside core call [`Editor::touch`]. The app's draw loop pairs
    /// this with a periodic forced draw, so a writer that forgets costs a
    /// fraction of a second of staleness rather than a screen that never
    /// updates — see `App::draw`.
    pub generation: u64,

    /// First visible line, and how many lines fit (set by the renderer).
    pub scroll: usize,
    /// Display rows of line `scroll` above the pane's top edge: the view may
    /// start partway down a wrapped line, a heading or a figure — the only way a
    /// match deep in a line taller than the pane can be shown at all, and what
    /// lets the wheel move through a picture smoothly. See `rows.rs`.
    pub scroll_row: usize,
    /// Pixels of the top row above the pane's edge, as `(scroll, scroll_row,
    /// px)`: it counts only while the view is still at the position it was set
    /// for, so whatever else moves the view voids it without having to know it
    /// exists. Read it through [`rows::sub_row_px`].
    pub scroll_px: (usize, usize, i32),
    /// An overlay changed since the view was last made to hold point. See
    /// [`Editor::settle_view`].
    view_stale: bool,
    /// The focused pane as the renderer last measured it. See [`rows::Pane`].
    pub pane: rows::Pane,
    pub viewport_lines: usize,
    /// Cells of text the focused window has across — the renderer parks it here
    /// every frame beside `viewport_lines`, and for the same reason: a *visual*
    /// line is a row of cells, and how many cells fit is a fact about a font and
    /// a pane that core cannot possibly know.
    ///
    /// This is the entire channel by which layout reaches the command loop. `0`
    /// means nothing has drawn yet, which every reader takes as "no wrapping" —
    /// so a headless `Editor` (every test, every Lisp-only path) moves by buffer
    /// line exactly as it always did.
    pub wrap_cols: usize,

    /// Evil pending state: counts, operators, multi-key prefixes.
    pub(crate) pending: evil::Pending,
    /// Keys typed in a terminal that may yet turn out to be a bound sequence,
    /// kept back from the program until the next key settles it. See
    /// `terminal_key`.
    pub(crate) term_held: Vec<Key>,
    /// Anchor of the visual selection.
    pub(crate) visual_anchor: Option<usize>,
    /// Window labels waiting to be picked — `ace-window` is up. The renderer
    /// draws these over each pane; the next key chooses one.
    pub ace: Option<Vec<(char, WindowId)>>,
    /// which-key panel: one `"KEY LABEL"` row per continuation of the key
    /// sequence currently half-typed, composed by the image. Empty means no
    /// panel, which is every frame in which nothing is pending.
    ///
    /// Filed beside `ace` rather than beside `prompt`, and that placement is the
    /// design: this is a *label drawn over the frame*, like the ace-window
    /// letters, and not a thing that owns the keyboard. A prompt would swallow
    /// the next keystroke, and the next keystroke is exactly what which-key
    /// exists to help you choose.
    ///
    /// Core only ever *empties* it — [`Editor::handle_key`], the moment nothing
    /// is pending any more. Filling it is the image's job, because what a prefix
    /// means is Lisp's opinion and not core's.
    pub which_key: Vec<String>,
    /// What the modeline says, as a list of templates the image set.
    ///
    /// Filed beside `which_key` and `dashboard`, which are the other two
    /// surfaces whose *content* is Lisp's and whose drawing is not. It differs
    /// from both in being read every frame for every pane, which is why it is a
    /// format expanded here rather than rows pushed across — see
    /// [`modeline`](crate::modeline).
    pub modeline: modeline::Format,
    /// corfu: candidates for the word being typed, filed here for
    /// [`Completion`]'s reasons and read through [`Editor::completion`] rather
    /// than directly.
    ///
    /// Private, unlike `which_key`, because "is there a popup" and "is there a
    /// popup that still describes where you are typing" are different questions
    /// and only the second one is ever the right one to ask. See
    /// [`Editor::completion`].
    completion: Option<Completion>,
    /// A Lisp function the image parked here to receive the *next* keystroke —
    /// avy. See [`EditorCommand::GrabKey`], which is where the design is.
    ///
    /// Filed beside `ace` and `which_key` for their reason and with one
    /// difference: those two are a *surface* core draws, and this is only the
    /// keyboard half. Nothing reads it but [`Editor::dispatch_key`], which takes
    /// it — so the flag is spent by the keystroke that satisfies it and no path
    /// through the image can leave the keyboard captured.
    pub grab_key: Option<String>,
    /// The right-click menu, if one is up. See [`ContextMenu`].
    pub context_menu: Option<ContextMenu>,
    /// The box under the pointer, if it is resting on something that has
    /// anything to say. See [`Tooltip`].
    pub tooltip: Option<Tooltip>,
    /// The image's floating text box, if one is up. See [`Notice`].
    pub notice: Option<Notice>,
    /// The socket `(server-start)` is listening on, written by the app and read
    /// back by the `server-socket` reader. `None` when no server is running.
    pub server_socket: Option<String>,
    /// Column a run of `j`/`k` is trying to hold.
    ///
    /// Without it, passing through a short line permanently forgets how far
    /// right you were — and a block selection spanning a ragged region is
    /// impossible, because getting to the far side clamps the column on the way.
    pub(crate) desired_col: Option<usize>,

    register: std::sync::Arc<str>,
    register_linewise: bool,
    /// clipboard: bumped on every write to the unnamed register, so the app
    /// layer can tell "the register changed" from "the register is big" with an
    /// integer compare rather than by diffing the text once a frame.
    register_revision: u64,
    last_search: String,
    /// The hits of `last_search` are not to be drawn: Esc or `:noh` put them
    /// away, and the next search or `n` brings them back.
    hits_hidden: bool,
    /// Which way `n` goes. Set by `/` and `?` and by `*` and `#`: a search
    /// started backwards has to *repeat* backwards, or `?` is not a backward
    /// search at all, only a one-shot jump.
    search_backward: bool,
    /// vim-agent: named registers, macros and marks. One field rather than
    /// five, and the struct lives in [`evil`] with everything else that reads
    /// it — none of this is the document, so none of it belongs to `apply`.
    pub(crate) vim: evil::Vim,
    /// Set while a key is being carried out at several cursors.
    fan: Option<evil::Fan>,
}

impl Default for Editor {
    fn default() -> Self {
        Self::new()
    }
}

/// How many messages [`Editor::messages`] keeps before dropping the oldest.
pub const MESSAGE_LIMIT: usize = 500;

/// How many prompt answers are kept. Emacs' own default for a history ring is
/// 100 and nobody scrolls past the last few; the cap exists so a long session
/// does not grow a list forever, not because the tail is precious.
pub const HISTORY_LIMIT: usize = 100;

impl Editor {
    pub fn new() -> Self {
        // Buffer 0 is *dashboard*, buffer 1 is *scratch*. Both are real
        // buffers, so both appear in the switcher.
        let mut dash = Buffer::from_str("");
        dash.kind = BufferKind::Dashboard;
        let mut scratch = Buffer::from_str("");
        scratch.id = 1;
        scratch.kind = BufferKind::Scratch;
        scratch.language = Some("lisp".into());

        Self {
            buffer: dash,
            others: vec![scratch],
            pending_confirm: None,
            frames: vec![frame::Frame::new(0)],
            focus_frame: 0,
            next_buffer_id: 2,
            // 1, so 0 is never a live marker and whatever Lisp coerces to zero
            // reads as "gone" rather than as somebody else's position.
            next_marker_id: 1,
            next_overlay_id: 1,
            images: HashMap::new(),
            font_px: Settings::default().font_size,
            viewport_px: (0, 0),
            commands: Vec::new(),
            prompt_history: Vec::new(),
            pending_hooks: Vec::new(),
            pending_highlight: Vec::new(),
            pending_lisp: Vec::new(),
            codec_saves: 0,
            mode: Mode::Dashboard,
            settings: Settings::default(),
            theme: Theme::default(),
            dashboard: Dashboard::default(),
            keymap: HashMap::new(),
            mode_keymap: HashMap::new(),
            no_gutter_modes: Vec::new(),
            prompt: None,
            preview: None,
            status: String::from("zemacs — Common Lisp inside."),
            modeline_note: String::new(),
            messages: Vec::new(),
            should_quit: false,
            revision: 0,
            generation: 0,
            scroll: 0,
            scroll_row: 0,
            scroll_px: (0, 0, 0),
            view_stale: false,
            pane: rows::Pane::default(),
            viewport_lines: 24,
            wrap_cols: 0,
            pending: evil::Pending::default(),
    term_held: Vec::new(),
            visual_anchor: None,
            ace: None,
            which_key: Vec::new(), // which-key panel
            // Almost nothing until `runtime/init.lisp` says otherwise — see
            // `modeline::Format::default`.
            modeline: modeline::Format::default(),
            completion: None,      // corfu
            grab_key: None,        // avy
            context_menu: None,
            tooltip: None,
            notice: None,
            server_socket: None,
            desired_col: None,
            register: "".into(),
            register_linewise: false,
            register_revision: 0,
            last_search: String::new(),
            hits_hidden: false,
            search_backward: false,
            vim: evil::Vim::default(), // vim-agent
            fan: None,
        }
    }

    /// Say that something the screen is made of has changed, for a writer
    /// outside core — the app adopting highlight spans, a terminal grid moving,
    /// a picker being refilled from the filesystem. See [`Editor::generation`].
    ///
    /// Free to call when nothing changed. Costing a frame that was going to be
    /// drawn anyway is the *cheap* mistake here; the expensive one is a screen
    /// that stops updating.
    pub fn touch(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    /// The one and only document mutator.
    pub fn apply(&mut self, cmd: EditorCommand) {
        // Before the read-only refusal below and before every early return in
        // the match: a command that was *refused* still put a message on the
        // status line, and a command that did nothing at all costs one frame
        // rather than a wrong one. See [`Editor::generation`].
        self.touch();
        if let EditorCommand::Overlay(edit) = cmd {
            return self.apply_overlay(edit);
        }
        self.settle_view();
        // Generated buffers are views, not documents: *dashboard* and *magit*
        // are re-rendered from state, so an edit would be silently discarded on
        // the next refresh and `:w` would write a screenshot of a status list.
        // Refuse the edit and say so, rather than letting it look like it took.
        //
        // ...and a buffer a *mode* has frozen is refused by the same line, which
        // is the whole of `SetReadOnly` reaching the keyboard: there is one
        // place the document is mutated, so there is one place to guard.
        if self.buffer.read_only() != ReadOnly::No && cmd.mutates_document() {
            self.status = format!("{} is read-only", self.buffer.name());
            return;
        }
        let before = self.revision;
        // Undo/redo move the revision too, but must not wipe the stack they feed.
        let history = matches!(cmd, EditorCommand::Undo | EditorCommand::Redo);
        match cmd {
            // Once for all the cursors a key was typed at, so `u` is once too.
            EditorCommand::Checkpoint => {
                let saved = self.fan.as_mut().map(|f| std::mem::replace(&mut f.saved, true));
                if saved != Some(true) {
                    Self::checkpoint_buffer(&mut self.buffer);
                }
            }
            EditorCommand::InsertChar(c) => self.edit(|b| b.insert_char(c)),
            EditorCommand::InsertText(s) => self.edit(|b| b.insert_text(&s)),
            EditorCommand::InsertNewline => self.edit(|b| b.insert_char('\n')),
            EditorCommand::DeleteBackward => self.edit(Buffer::delete_backward),
            EditorCommand::DeleteForward => self.edit(Buffer::delete_forward),
            EditorCommand::DeleteRange(a, b) => self.edit(|buf| buf.delete_range(a, b)),
            EditorCommand::InsertAt(at, text) => self.edit(|buf| buf.insert_at(at, &text)),
            EditorCommand::Yank {
                start,
                end,
                linewise,
            } => {
                self.register = self.buffer.slice_string(start, end).into();
                self.register_linewise = linewise;
                self.register_revision += 1; // clipboard
                let n = self.register.chars().count();
                self.status = format!("yanked {n} chars");
            }
            EditorCommand::SetRegister { text, linewise } => {
                let n = text.chars().count();
                self.register = text.into();
                self.register_linewise = linewise;
                self.share_register();
                self.register_revision += 1; // clipboard
                self.status = format!("yanked {n} chars");
            }
            EditorCommand::Paste { after } => self.paste(after),
            // Arrows are the same motion `j`/`k` are, so they follow the same
            // rows: which key you reached for must not change what a wrapped
            // paragraph does.
            EditorCommand::MoveCursor(d @ (Direction::Up | Direction::Down))
                if self.visual_lines() =>
            {
                self.buffer.cursor = self.visual_target(d == Direction::Down, 1, self.cursor_vcol());
            }
            EditorCommand::MoveCursor(d) => self.buffer.move_cursor(d),
            EditorCommand::MoveTo(i) => self.buffer.cursor = i.min(self.buffer.len_chars()),
            EditorCommand::Cursors(what) => self.set_cursors(what),
            EditorCommand::ReplaceBefore { len, text } => self.replace_before(len, text),
            EditorCommand::ScrollLines(d) => self.scroll_lines(d),
            EditorCommand::ScrollPixels(d) => self.scroll_pixels(d),
            EditorCommand::Undo => self.undo(),
            EditorCommand::Redo => self.redo(),

            EditorCommand::SetMode(m) => self.set_mode(m),
            // The buffer, and not only its mode: `g h` over a file used to leave
            // the file on screen with the dashboard's keys on it.
            EditorCommand::ShowDashboard => {
                self.switch_buffer_id(self.dashboard_buffer_id());
                self.mode = Mode::Dashboard;
                self.dashboard.selected = 0;
            }
            EditorCommand::SetModelineNote(note) => self.modeline_note = note,
            EditorCommand::Message(m) => {
                // The status line shows one message; the log keeps the rest.
                // Without it a burst — a config load, a command that reports
                // twice — is indistinguishable from its last line, and there is
                // nothing to look at afterwards. This is what `*Messages*` is.
                //
                // The empty one is how Esc and a cancelled ace *clear* the echo
                // area, which is not something that happened — so it takes the
                // status line down without leaving a blank row in the log.
                if !m.is_empty() {
                    if self.messages.len() == MESSAGE_LIMIT {
                        self.messages.remove(0);
                    }
                    self.messages.push(m.clone());
                }
                self.status = m;
            }
            EditorCommand::Status(m) => self.status = m,
            EditorCommand::Quit => self.should_quit = true,

            EditorCommand::Set { name, value } => {
                if let Err(e) = settings::set(&mut self.settings, &name, &value) {
                    self.status = e;
                }
            }
            // Not checked for existence here: core does no IO, so a path that
            // is not a font is the renderer's to refuse — and it refuses by
            // keeping the face it already has, which is the only failure mode
            // that leaves an editor you can still read.
            EditorCommand::SetFontPath(p) => self.settings.font_path = p,
            EditorCommand::SetBackground(c) => self.settings.background = clamp3(c),
            EditorCommand::SetForeground(c) => {
                self.settings.foreground = clamp3(c);
                self.theme.set(HlKind::Default, c);
            }
            EditorCommand::SetSyntaxColor(name, rgb) => match HlKind::from_name(&name) {
                Some(k) => self.theme.set(k, rgb),
                None => self.status = format!("unknown syntax face: {name}"),
            },
            // The same complaint, word for word, as the colour setter's: a
            // misspelled face is one mistake, and which of the two primitives
            // happened to catch it is not the reader's problem.
            EditorCommand::SetFaceStyle(name, bold, italic) => match HlKind::from_name(&name) {
                Some(k) => self.theme.set_style(k, FaceStyle { bold, italic }),
                None => self.status = format!("unknown syntax face: {name}"),
            },
            // The pane's own background and foreground are *settings*, not
            // faces, and are deliberately left alone: a theme sets both on its
            // first two lines, and clearing them here would flash the previous
            // ground for the length of one `load'.
            EditorCommand::ResetFaces => self.theme.reset(),
            EditorCommand::SetLineNumbers(on) => self.settings.line_numbers = on,
            // Space-separated, because an opener is a token like `:` or `{` or
            // `do` and none of them contains a space. One string is what the
            // write envelope carries; splitting it here is what keeps this off
            // the list of things that needed a C primitive.
            EditorCommand::SetIndentOpeners(s) => {
                self.settings.indent_openers =
                    s.split_whitespace().map(str::to_string).collect();
            }
            // Not clamped at the low end past zero, which is the "off" value:
            // a measure of one or two columns is silly rather than dangerous,
            // and the renderer never lets the inset exceed the pane anyway.
            // Both, and the pair is the whole fix for a split losing its
            // centring — see [`Buffer::text_width`]. The editor-wide value is
            // the baseline for a buffer no mode has spoken for; the stamp is
            // what makes the pane beside a terminal keep its own measure.
            EditorCommand::SetTextWidth(n) => {
                let n = n.min(1000);
                self.settings.text_width = n;
                self.buffer.text_width = Some(n);
            }
            EditorCommand::SetLineOverflow(name) => match LineOverflow::from_name(&name) {
                Some(o) => {
                    self.settings.line_overflow = o;
                    self.buffer.line_overflow = Some(o);
                }
                None => self.status = format!("unknown line overflow: {name}"),
            },
            EditorCommand::ClearCommands => self.commands.clear(),
            EditorCommand::RegisterCommand(name) => {
                if !self.commands.contains(&name) {
                    self.commands.push(name);
                }
            }
            EditorCommand::SwitchBuffer(i) => self.switch_buffer(i),
            EditorCommand::SwitchBufferId(id) => self.switch_buffer_id(id),
            EditorCommand::SetMajorMode(name) => {
                self.buffer.major_mode = name.clone();
                self.buffer.line_numbers = Some(self.gutter_for_mode(&name));
                self.pending_hooks.push(format!("{name}-hook"));
                self.status = format!("major mode: {name}");
            }
            // Set the policy, then re-decide for every buffer that already
            // exists — a config reload must not leave the buffers you opened
            // before it obeying the old list.
            EditorCommand::SetNoGutterModes(modes) => {
                self.no_gutter_modes = modes
                    .split_whitespace()
                    .map(|s| s.to_ascii_lowercase())
                    .collect();
                let decide = |m: &str| !self.no_gutter_modes.iter().any(|x| x == m);
                self.buffer.line_numbers = Some(decide(&self.buffer.major_mode));
                for b in &mut self.others {
                    b.line_numbers = Some(!self.no_gutter_modes.iter().any(|x| *x == b.major_mode));
                }
            }
            EditorCommand::SetMinorMode(name, on) => {
                self.buffer.minor_modes.retain(|m| *m != name);
                if on {
                    self.buffer.minor_modes.push(name.clone());
                }
                self.pending_hooks
                    .push(format!("{name}-{}-hook", if on { "on" } else { "off" }));
            }
            EditorCommand::ZoomWindow(by) => {
                let w = self.frame_mut().current_window_mut();
                w.zoom = match by {
                    0 => 100,
                    by => frame::zoom_step(w.zoom, by),
                };
                let at = w.zoom;
                self.status = format!("window zoom {at}%");
            }
            EditorCommand::SplitWindow(dir) => {
                self.sync_window();
                let id = self.frames[self.focus_frame].split(dir);
                self.status = format!("split window {id}");
            }
            EditorCommand::OpenFloat => {
                self.sync_window();
                self.frame_mut().open_float();
            }
            EditorCommand::ToggleFloat => {
                self.sync_window();
                let frame = self.frame_mut();
                let id = frame.current;
                match frame.is_floating(id) {
                    true => frame.snap(id, (1, 0)),
                    false => frame.float(id),
                }
            }
            EditorCommand::CloseWindow => {
                self.sync_window();
                if self.frames[self.focus_frame].close_current() {
                    self.adopt_window();
                } else {
                    self.status = "cannot close the last window".into();
                }
            }
            EditorCommand::FocusNextWindow => {
                self.sync_window();
                self.frames[self.focus_frame].focus_next();
                self.adopt_window();
            }
            EditorCommand::FocusWindow(id) => {
                if self.frames[self.focus_frame].window(id).is_some()
                    && self.frames[self.focus_frame].current != id
                {
                    self.sync_window();
                    self.frames[self.focus_frame].focus(id);
                    self.adopt_window();
                }
            }
            EditorCommand::NewFrame => {
                self.sync_window();
                let dashboard = self.dashboard_buffer_id();
                self.frames.push(frame::Frame::new(dashboard));
                self.focus_frame = self.frames.len() - 1;
                self.adopt_window();
            }
            EditorCommand::FocusFrame(i) => {
                if i < self.frames.len() && i != self.focus_frame {
                    self.sync_window();
                    self.focus_frame = i;
                    self.adopt_window();
                }
            }
            EditorCommand::CloseFrame => {
                if self.frames.len() > 1 {
                    self.frames.remove(self.focus_frame);
                    self.focus_frame = self.focus_frame.min(self.frames.len() - 1);
                    self.adopt_window();
                } else {
                    self.should_quit = true;
                }
            }

            EditorCommand::SetDashboardBanner(b) => self.dashboard.banner = b,
            EditorCommand::SetDashboardLogo(id) => self.dashboard.logo = id,
            EditorCommand::SetThemeCharacter { tagline, art } => {
                self.dashboard.set_character(tagline, art)
            }
            EditorCommand::AddThemeFrames { text, first, count } => {
                self.dashboard.take_frames(&text, first, count)
            }
            // Both of these can strand `selected` past the end of the list —
            // init.lisp rewrites the items several hundred ms after startup,
            // by which time you may already have moved the selection down.
            // A stranded index highlights nothing and activates nothing.
            EditorCommand::ClearDashboardItems => {
                self.dashboard.items.clear();
                self.dashboard.clamp_selection();
            }
            EditorCommand::AddDashboardItem {
                key,
                label,
                action,
                hint,
            } => {
                self.dashboard.items.push(dashboard::Item {
                    key,
                    label,
                    action,
                    hint,
                });
                self.dashboard.clamp_selection();
            }

            EditorCommand::BindKey {
                mode,
                keys,
                command,
            } => {
                let keys = normalize_keys(&keys);
                match Mode::from_name(&mode) {
                    Some(m) => {
                        // Insert is the one map where a whole key stays whole:
                        // a sequence hung off it would make the key *wait*
                        // rather than fire, and `C-c` evaluates while you type
                        // precisely because `(define-key "insert" "C-c" ...)`
                        // says so — while `define-key-everywhere "C-c d"`
                        // lands in this map too, later, meaning nothing here.
                        displace(&mut self.keymap, &m, &keys, m != Mode::Insert);
                        self.keymap.insert((m, keys), command);
                    }
                    // Not an editing mode, so it names a major or minor mode.
                    // Unknown names are *not* an error: a binding may be made
                    // before the mode it belongs to is ever entered.
                    None => {
                        displace(&mut self.mode_keymap, &mode, &keys, true);
                        self.mode_keymap.insert((mode, keys), command);
                    }
                }
            }
            EditorCommand::Overlay(_) => unreachable!("answered above"),

            // --- lisp-api ----------------------------------------------------
            EditorCommand::CreateBuffer(name) => self.create_buffer(name),
            EditorCommand::KillBuffer(index) => self.kill_buffer(index),
            EditorCommand::SetLanguage(lang) => {
                self.buffer.language = lang;
                // The app re-highlights off the revision counter, so a language
                // that changed with the text untouched would not be seen until
                // the next keystroke.
                self.buffer.highlights.clear();
                self.revision += 1;
            }
            // The revision is deliberately *not* bumped: nothing about the text
            // changed, and moving it would throw away the highlight spans the
            // syntax thread has already computed for a buffer that is about to
            // be typeset rather than edited.
            EditorCommand::SetReadOnly(on) => self.buffer.read_only = on,
            EditorCommand::SetCodec(codec) => self.buffer.codec = codec,
            EditorCommand::LoadText { buffer, text } => {
                if self.revert_buffer(buffer, &text) {
                    if let Some(b) = self.buffer_by_id_mut(buffer) {
                        b.undo.clear();
                        b.redo.clear();
                        b.modified = false;
                    }
                } else {
                    self.status = format!("no buffer {buffer} to load into");
                }
            }
            // The revision is left alone for the same reason `SetReadOnly`
            // leaves it alone, and it matters more here: a buffer showing a
            // scene is being typeset rather than edited, and bumping the
            // counter would throw away the highlight spans the syntax thread
            // computed for text that has not changed — the very spans a mode
            // built the scene's runs out of. What has to notice a new scene is
            // the *renderer*, and it notices through its frame digest.
            EditorCommand::SetScene(scene) => {
                // The sizes are filled in *before* the scene is installed, so
                // nothing downstream — layout, hit testing, paint — ever sees a
                // figure of no size and has to decide what to do about it.
                let scene = scene.map(|s| self.with_image_sizes(s));
                self.buffer.set_scene(scene);
            }
            EditorCommand::SetSceneIn { buffer, scene, top } => {
                let scene = scene.map(|s| self.with_image_sizes(s));
                // A buffer killed while its page was on the way has nobody to
                // tell.
                if let Some(buffer) = self.buffer_by_id_mut(buffer) {
                    buffer.set_scene(scene);
                    if let Some(scene) = buffer.scene.as_mut().filter(|_| top) {
                        scene.scroll = 0;
                    }
                }
            }
            EditorCommand::SceneScroll(y) => {
                if let Some(scene) = self.buffer.scene.as_mut() {
                    scene.scroll = y.max(0);
                }
            }
            EditorCommand::ReadFromMinibuffer {
                id,
                label,
                completing,
                previewing,
            } => {
                let kind = PromptKind::Lisp {
                    id,
                    completing,
                    previewing,
                };
                let mut prompt = Prompt::new(kind, &label, Vec::new());
                // Still nothing for *core* to restore on Escape, even when this
                // one previews: what a Lisp preview disturbed is not a cursor
                // and not a buffer, and the callback puts it back on the NIL.
                prompt.origin = None;
                self.prompt = Some(prompt);
            }
            EditorCommand::PromptItem(text) => {
                if let Some(p) = self.prompt.as_mut() {
                    if matches!(p.kind, PromptKind::Lisp { .. }) {
                        p.push_item(text);
                    }
                }
            }
            // Gated the same way and for the same reason. A trailing newline is
            // how `~{~a~^~%~}` prints an empty list and how a text file ends, so
            // the empty tail it leaves is dropped rather than offered as a
            // candidate with no name.
            EditorCommand::PromptItems(text) => {
                if let Some(p) = self.prompt.as_mut() {
                    if matches!(p.kind, PromptKind::Lisp { .. }) {
                        p.extend_items(text.lines().map(str::to_string));
                    }
                }
            }
            // Not gated: seeding is asked for *by* the code that opened the
            // prompt, one command earlier in the same batch, and the prompt it
            // means may be any kind — `project-open` seeds the app's file
            // picker, which is the case the verb exists for.
            EditorCommand::SetPromptText(text) => {
                if let Some(p) = self.prompt.as_mut() {
                    p.text = text;
                    p.refilter();
                }
            }
            EditorCommand::SetPromptLabel(label) => {
                if let Some(p) = self.prompt.as_mut() {
                    p.label = label;
                }
            }
            EditorCommand::WhichKey(row) => match row {
                Some(r) => self.which_key.push(r),
                None => self.which_key.clear(),
            },
            EditorCommand::Notice(n) => self.notice = n,
            // Only reachable with no app under core, and so no socket to open.
            EditorCommand::Server(_) => self.status = "no server here".into(),
            EditorCommand::ControlReply { .. } => {}
            EditorCommand::Modeline(seg) => match seg {
                Some((right, spec)) => self.modeline.push(right, spec),
                None => self.modeline.clear(),
            },
            // avy. A plain assignment and not a push: there is one next
            // keystroke, so a second `GrabKey` before the first is spent is a
            // change of mind rather than a queue.
            EditorCommand::GrabKey(f) => self.grab_key = f,
            EditorCommand::Completion(edit) => match edit {
                CompletionEdit::Show(None) => self.completion = None,
                CompletionEdit::Show(Some((at, selected))) => {
                    // Kept only if the anchor is the same one: see
                    // [`CompletionEdit::Show`]. Clamped to the document because
                    // the number came out of the image, and an anchor past the
                    // end would be a range `accept` could not replace.
                    let at = at.min(self.buffer.len_chars());
                    let mut c = self
                        .completion
                        .take()
                        .filter(|c| c.at == at)
                        .unwrap_or_default();
                    c.at = at;
                    c.selected = selected.min(c.rows.len().saturating_sub(1));
                    self.completion = Some(c);
                }
                CompletionEdit::Row(row) => {
                    if let Some(c) = self.completion.as_mut() {
                        match row {
                            Some(r) => c.rows.push(r),
                            None => {
                                c.rows.clear();
                                c.selected = 0;
                            }
                        }
                    }
                }
                CompletionEdit::Doc(line) => {
                    if let Some(c) = self.completion.as_mut() {
                        match line {
                            Some(l) => c.doc.push(l),
                            None => c.doc.clear(),
                        }
                        // Stale the moment the text changes, and re-derived by
                        // the app from `doc` — see [`Completion::doc_spans`].
                        c.doc_spans = None;
                    }
                }
            },
            // --- end of the lisp-api block ------------------------------------

            // The app intercepts these; reaching `apply` means nothing is listening.
            EditorCommand::CallLisp(name) => {
                self.status = format!("no Lisp runtime to call {name}")
            }
            EditorCommand::Git(verb) => self.status = format!("no git backend for {verb}"),
            EditorCommand::Dired(verb) => {
                self.status = format!("no filesystem backend for {verb}")
            }
            EditorCommand::Term(verb) => self.status = format!("no terminal backend for {verb}"),
            EditorCommand::Project(verb) => {
                self.status = format!("no project backend for {verb}")
            }
            // Silent, unlike its neighbours: a prompt with no candidates is a
            // prompt you can still type an answer into, which is what a
            // headless core should do with one. Saying "no backend" would put
            // an error over a picker that is working.
            EditorCommand::PromptSource(_) => {}
            EditorCommand::ListFonts => self.status = "no font backend".into(),
            // Headless, there is no pasteboard to read. Same shape as the line
            // above: core answers the request by saying it cannot, rather than
            // leaving the caller waiting for a reply that never comes.
            EditorCommand::ClipboardImage => self.status = "no clipboard here".into(),
            EditorCommand::Restart => self.status = "cannot restart: no app".into(),
            // Only reachable with no app under core — a keystroke aimed at a
            // shell that is not there is nothing, not an error worth reporting
            // on every key.
            EditorCommand::TermKey(_) => {}
            EditorCommand::OpenFile(p) => self.status = format!("cannot open {}", p.display()),
            EditorCommand::OpenAt(hit) => self.status = format!("cannot open {hit}"),
            EditorCommand::SaveFile(_) | EditorCommand::SaveText { .. } => {
                self.status = "cannot save: no file backend".into()
            }
            EditorCommand::RevertBuffer => {
                self.status = "cannot revert: no file backend".into()
            }
            EditorCommand::Confirmed(_) => {
                self.status = "cannot confirm: no file backend".into()
            }
        }
        if self.revision != before && !history {
            self.buffer.redo.clear();
        }
        // An ordinary edit drops overlays too: select the text under a LaTeX
        // preview, delete it, and the overlay that named the bitmap collapses
        // inside `splice` with nobody above it any the wiser. Asked once here,
        // for every command rather than the editing ones, because taking a
        // `bool` is free and remembering which arms edit is exactly the mistake
        // that left this hole. See [`Editor::prune_images`].
        if self.buffer.overlays.take_dropped() {
            self.prune_images();
        }
        self.clamp_cursor();
        // The view follows the lead, who may not be the one whose turn it is.
        if self.fan.is_none() {
            self.ensure_cursor_visible();
        }
    }

    /// The text the status / prompt line should display.
    /// The half-typed key sequence, for the modeline. `pending` is private, so
    /// this is how anything outside core sees a which-key trail.
    pub fn pending_hint(&self) -> String {
        self.pending.hint()
    }

    pub fn status_line(&self) -> String {
        if let Some(p) = &self.prompt {
            return p.line();
        }
        let name = self.buffer.name();
        let dirty = if self.buffer.modified { " [+]" } else { "" };
        let (line, col) = self.buffer.cursor_line_col();
        let pending = self.pending.hint();
        format!(
            "-- {} --  {name}{dirty}  {}:{}  {}{pending}",
            self.mode.label(),
            line + 1,
            col + 1,
            self.status,
        )
    }
}

/// Emacs' rule for a binding that conflicts with one already in the same map:
/// the later definition wins, whole. Binding `c` whole where `c c` exists
/// removes the family, because the whole key is what was asked for. Binding
/// `c c` where `c` is bound whole removes `c` when `prefix_too` — the lookup
/// resolves an exact binding before it asks whether the sequence is a prefix,
/// so `c c` could otherwise never be typed, and a config that copied
/// `(define-key "magit" "c" "magit-commit")` from an old `init.lisp` had every
/// `c <letter>` the runtime later bound silently dead. Same map only: across
/// maps a mode-local prefix outranks a global exact binding, and that rule
/// lives in the lookup.
fn displace<K: Eq + std::hash::Hash>(
    map: &mut HashMap<(K, String), String>,
    owner: &K,
    keys: &str,
    prefix_too: bool,
) {
    let under = format!("{keys} ");
    map.retain(|(m, bound), _| {
        m != owner
            || !(bound.starts_with(&under)
                || (prefix_too && keys.starts_with(&format!("{bound} "))))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame waits while Lisp is half-way through writing, and only so long:
    /// a form that runs past the cap is drawn as it goes, as before.
    #[test]
    fn a_frame_waits_for_lisp_to_finish_writing_but_not_for_ever() {
        let cap = std::time::Duration::from_millis(40);
        lisp_idle();
        assert!(!frame_held(cap), "nothing written, nothing to wait for");
        lisp_wrote();
        assert!(frame_held(cap), "half-written: wait");
        std::thread::sleep(cap + std::time::Duration::from_millis(10));
        assert!(!frame_held(cap), "past the cap: draw what there is");
        lisp_idle();
        lisp_wrote();
        lisp_idle();
        assert!(!frame_held(cap), "finished: draw");
    }

    /// Feed keys, applying every produced command — the real app loop.
    pub(crate) fn feed(ed: &mut Editor, keys: &[Key]) {
        for &k in keys {
            for cmd in ed.handle_key(k) {
                ed.apply(cmd);
            }
        }
    }

    pub(crate) fn fresh(text: &str) -> Editor {
        let mut ed = Editor::new();
        ed.mode = Mode::Normal;
        ed.buffer = Buffer::from_str(text);
        ed.status.clear();
        ed
    }

    #[test]
    fn a_status_is_shown_but_not_logged() {
        let mut ed = fresh("");
        let logged = ed.messages.len();
        ed.apply(EditorCommand::Status("12 tokens".into()));
        assert_eq!(ed.status, "12 tokens");
        assert_eq!(ed.messages.len(), logged);
    }

    #[test]
    fn insert_mode_types_text() {
        let mut ed = fresh("");
        feed(&mut ed, &[Key::Char('i'), Key::Char('h'), Key::Char('i')]);
        assert_eq!(ed.mode, Mode::Insert);
        assert_eq!(ed.buffer.text.to_string(), "hi");
    }

    /// An editor in Insert mode with one marker, so an edit can be aimed
    /// anywhere in the text without the Normal-mode cursor clamp getting in the
    /// way.
    pub(crate) fn marked(text: &str, at: usize) -> (Editor, MarkerId) {
        let mut ed = fresh(text);
        ed.apply(EditorCommand::SetMode(Mode::Insert));
        let m = ed.make_marker(at, Insertion::Stay);
        (ed, m)
    }
}

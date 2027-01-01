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
//!
//! The files, many of them one more `impl Editor` block over the struct
//! declared here:
//!
//! - `lib.rs` — `Editor`, its fields and `new`; `Shared`, the lock it is held
//!   in; and what another thread tells the draw loop: that there is something
//!   to draw (`wake`), and that Lisp is half-way through writing it
//!   (`frame_held`).
//! - `command.rs` — `EditorCommand`, every command there is, and which of them
//!   change the text or need the app.
//! - `apply.rs` — `Editor::apply`, which carries a command out.
//! - `buffer.rs` — `Buffer`: its fields, its name, why it refuses an edit, where
//!   its lines are; `BufferKind`, and the major mode of a language.
//! - `edit.rs` — how a buffer's text changes: `splice` and the edits made of it,
//!   undo and redo, a revert.
//! - `change.rs` — `Change`, and the log a reader of the text catches up from.
//! - `switch.rs` — which buffer is on screen in which window: switching,
//!   opening, creating and killing one, and moving between windows.
//! - `selection.rs` — changing mode, what Visual mode covers, the unnamed
//!   register and `p`.
//! - `view.rs` — `j` over wrapped text, the cursor kept on screen, how far the
//!   view may scroll.
//! - `rows.rs`, `display.rs` — the arithmetic under it: how many rows a line
//!   takes and scrolling by them; characters to cells, and where a line wraps.
//! - `handles.rs` — markers, overlays and bitmaps as Lisp holds them, by number.
//! - `marker.rs`, `overlay.rs` — one buffer's table of each.
//! - `page.rs` — a whole page drawn in one go, what each of its lines is, and
//!   how the lines of a *sheet* are drawn: their height, their card, their cells.
//! - `page_style.rs` — what each kind of row and cell looks like: the one table of it.
//! - `listing.rs` — what dired has on screen, where Lisp can read it.
//! - `file_kind.rs` — the icon and the colour a file's name gets, in a list and on a tab.
//! - `keys.rs` — `Key` and its tokens, `Mode`, how a sequence is spelled.
//! - `evil/` — what a key does. It has a map of its own.
//! - `minibuffer.rs`, `fuzzy.rs` — the prompt and its candidates, and the matcher
//!   behind them.
//! - `frame.rs` — OS windows, the windows inside one, and their layout;
//!   `frame/moving.rs` moves them about in it, by the pointer or a key.
//! - `tabs.rs` — which buffers a frame has a tab for, their order, and what each
//!   is called.
//! - `popup.rs` — the completion popup, the right-click menu, the hover box and
//!   the notice.
//! - `modeline.rs`, `dashboard.rs` — what the modeline and the startup screen
//!   say.
//! - `scene.rs` — a page in pixels shown in place of a buffer's text.
//! - `video.rs` — a film, shown in place of it or among it: what it is asked to
//!   do; `video_tags.rs`, where a document asks for one.
//! - `theme.rs` — faces, and the colour and weight each is drawn in.
//! - `settings.rs` — `Settings`, and the table Lisp writes it through.
//! - `look.rs` — what a theme says besides its colours: shape, shadow, motion.
//! - `query.rs` — the readers: what Lisp can ask about all of this.
//! - `git_marks.rs`, `links.rs` — what git says about a buffer's lines; the links
//!   in one.
//! - `session.rs` — the whole model as text, for `load-new-build`.
//!
//! Each file's tests are at its end; the grammar's are in `evil/tests/`.

pub mod dashboard;
pub mod display;
pub mod evil;
pub mod file_kind;
pub mod frame;
pub mod fuzzy;
pub mod git_marks;
pub mod links;
pub mod listing;
pub mod look;
pub mod marker;
pub mod minibuffer;
pub mod modeline;
pub mod overlay;
pub mod page;
pub mod page_style;
pub mod query;
pub mod rows;
pub mod scene;
pub mod section;
pub mod session;
pub mod settings;
pub mod tabs;
pub mod transient;
pub mod video;
mod video_tags;

mod apply;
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

pub use buffer::{major_mode_for, wraps, Buffer, BufferKind, ReadOnly, FUNDAMENTAL};
pub use change::Change;
pub use command::{CompletionEdit, EditorCommand};
pub use dashboard::Dashboard;
pub use evil::Cursors;
pub use file_kind::{FileKind, FileKinds};
pub use frame::{BufferId, Frame, Rect, Viewport, Window, WindowId};
pub use git_marks::{hunk_at, GitHunk, GitMarks, HunkKind};
pub use listing::{FileRow, Listing};
pub use look::Look;
pub use keys::{normalize_keys, Direction, Key, Mode};
pub use marker::{Insertion, MarkerId};
pub use minibuffer::{grep_spans, CompletionStyle, Preview, PreviewSource, Prompt, PromptKind};
pub use overlay::{
    fold_hiding, fold_starts_in, Align, Hide, Image, ImageId, ImagePlace, Intangible, Overlay, OverlayEdit, OverlayId, Panel,
};
pub use page::{unit, CellEdit, CellLook, PageCell, PageCursor, PageLine, PageRow, RowLook};
pub use popup::{Completion, ContextMenu, MenuItem, Notice, Tooltip};
pub use section::{Section, Sections};
pub use settings::{LineOverflow, Settings};
pub use theme::{FaceStyle, HlKind, Span, Theme};
pub use transient::{TransientEdit, Transients};
pub use video::{Film, Room, Video, VideoControls, VideoEdit};
pub use video_tags::{video_tags, VideoTag};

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

/// Ask the main loop to come round. Cheap enough to call per write: the
/// installed waker coalesces, so a Lisp loop making ten thousand overlays
/// raises one event, not ten thousand.
///
/// It also asks for a frame, which is what makes it the one to reach for: a
/// producer whose result changes the picture without saying so still gets it
/// drawn. See [`wake_quietly`] for the other kind.
pub fn wake() {
    NEWS.store(true, std::sync::atomic::Ordering::Release);
    wake_quietly();
}

/// Ask the main loop to come round, and leave it to what it finds whether there
/// is anything to draw.
///
/// Only for a producer whose result calls [`Editor::touch`] wherever it changes
/// something, or whose result is a call into Lisp, whose writes do. A parse is
/// the case it is for: one lands after every typed letter and nearly always says
/// what is on the screen already, and a frame for each was every other frame
/// drawn while typing.
pub fn wake_quietly() {
    if let Some(f) = WAKE.get() {
        f();
    }
}

/// Whether a [`wake`] has asked for a frame since the last call to this.
static NEWS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Take the answer to that. For the loop, once per turn.
pub fn take_news() -> bool {
    NEWS.swap(false, std::sync::atomic::Ordering::AcqRel)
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
        // Quietly: each write asked for its frame when it was made.
        wake_quietly();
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
    /// Whether the command being applied is a program's rather than the user's. A
    /// program that goes to a place and writes there means that place, drawn or
    /// not, so its cursor is left where it put it until [`Editor::settle_point`].
    pub by_program: bool,
    /// Where the cursor was before a program left it somewhere it cannot stay.
    unsettled: Option<usize>,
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
    /// The rows a page's lists are of, by the number Lisp gave the table.
    tables: HashMap<i64, std::sync::Arc<zemacs_gui::Rows>>,
    /// The em, in the device pixels the renderer draws with — `font_size` times
    /// the display's scale factor, which core cannot know and the renderer parks
    /// here once a frame, exactly as it does `viewport_lines`. A LaTeX preview
    /// has to be rasterised at this size or it comes out half-height on a
    /// Retina display.
    pub font_px: f32,
    /// Device pixels to a point on the focused window's display, in percent. The
    /// renderer's to know, as `font_px` is.
    pub display_scale: u32,
    /// The focused pane's page area in device pixels, `(width, height)` — the
    /// box a scene is laid out in. Parked by the renderer beside `font_px`, and
    /// for the same reason: a PDF page fitted to the window has to be rendered
    /// at a size only the renderer knows.
    pub viewport_px: (i32, i32),
    /// ...and its width in characters, for a page of text laid out to fit.
    pub viewport_cols: usize,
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
    /// What a tab is called and which icon it has, by mode and by file name.
    pub tab_types: tabs::Types,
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
    /// What dired has on screen, for the Lisp that draws it. See [`listing`].
    pub listing: Listing,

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

    /// What the focused window shows of the live buffer.
    pub view: Viewport,
    /// An overlay changed since the view was last made to hold point. See
    /// [`Editor::settle_view`].
    view_stale: bool,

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
    /// Which page of them, when there are more than a window has room for. Counted
    /// up without an end here, since only the renderer knows how many there are.
    pub which_key_page: usize,
    /// What a file's name says it is, for lists that are not drawn by Lisp.
    pub file_kinds: FileKinds,
    /// The menus commands are, and the one that is up. See `transient.rs`.
    pub transients: Transients,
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
    /// What is behind the text when `backdrop` is `"paint"`.
    pub backdrop_paint: Option<std::sync::Arc<zemacs_paint::Paint>>,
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
            display_scale: 100,
            font_px: Settings::default().font_size,
            viewport_px: (0, 0),
            tables: HashMap::new(),
            viewport_cols: 0,
            commands: Vec::new(),
            prompt_history: Vec::new(),
            pending_hooks: Vec::new(),
            tab_types: Default::default(),
            pending_highlight: Vec::new(),
            pending_lisp: Vec::new(),
            codec_saves: 0,
            mode: Mode::Dashboard,
            settings: Settings::default(),
            theme: Theme::default(),
            dashboard: Dashboard::default(),
            listing: Listing::default(),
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
            view: Viewport::default(),
            view_stale: false,
            pending: evil::Pending::default(),
    term_held: Vec::new(),
            visual_anchor: None,
            ace: None,
            which_key: Vec::new(), // which-key panel
            which_key_page: 0,
            file_kinds: FileKinds::default(),
            transients: Transients::default(),
            // Almost nothing until `runtime/init.lisp` says otherwise — see
            // `modeline::Format::default`.
            modeline: modeline::Format::default(),
            completion: None,      // corfu
            grab_key: None,        // avy
            context_menu: None,
            tooltip: None,
            notice: None,
            backdrop_paint: None,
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
            by_program: false,
            unsettled: None,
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

    /// The half-typed key sequence, for the modeline. `pending` is private, so
    /// this is how anything outside core sees a which-key trail.
    pub fn pending_hint(&self) -> String {
        self.pending.hint()
    }

    /// The text the status / prompt line should display.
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

    /// The plain one is for a producer that has not said it knows better.
    #[test]
    fn a_wake_asks_for_a_frame_unless_it_is_the_quiet_one() {
        take_news();
        wake_quietly();
        assert!(!take_news(), "quiet, and a frame was asked for");
        wake();
        wake_quietly();
        assert!(take_news(), "a quiet wake after it is no reason to forget the first");
        assert!(!take_news(), "asked once, drawn once");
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

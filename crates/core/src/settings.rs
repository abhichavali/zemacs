//! The editor's settings: [`Settings`], the typed fields the renderer and the
//! grammar read, and the table that says which of them Lisp can write by name.
//!
//! A setting used to be spelled in five places that nothing tied together: a
//! field on [`Settings`], an `EditorCommand::SetX` and its clamp in
//! `Editor::apply`, a C primitive or a `%do` verb, a reader arm in `query.rs`
//! with its name in the shim's `*readers*`, and the rows in `docs/`. This table
//! is the one place a setting is declared now; everything else is derived:
//!
//! - writing goes through [`EditorCommand::Set`](crate::EditorCommand::Set),
//!   reached from Lisp by the one `%do` verb `"set"`, and the clamp is here;
//! - reading is the `query.rs` fallback, keyed by [`Setting::reader`], and
//!   `(%query "settings")` is the whole table as plists ([`describe_all`]);
//! - the shim's `QUERIES_FORM` reads that table at image start and defines
//!   `(set-NAME value)` and the reader for each row, so the Lisp API
//!   (`(set-tab-width 4)`, `(tab-width)`, `(scroll-past-end-p)`) is unchanged;
//! - `runtime/modes/modes.lisp` takes its claimable settings from `(settings)`;
//! - a test below fails when `docs/config.org` or `docs/reference.org` disagree
//!   with a row's range or default.
//!
//! The default is not written here: it is [`Settings::default`], read through
//! the row's own getter, so there is one source for it.
//!
//! Settings that are *not* rows, and why — each has behaviour a plain "store a
//! value on `Settings`" row would lose:
//!
//! - `text-width` and `line-overflow` are stamped on the live *buffer* as well
//!   as on the editor (`Buffer::text_width`, `Buffer::line_overflow`), which is
//!   what keeps a split's measure when another pane takes focus.
//! - `line-numbers`: the writer sets the editor-wide default, but the reader
//!   `line-numbers-p` answers the *buffer's* effective value, with
//!   `set-no-gutter-modes` overriding it.
//! - `no-gutter-modes` and `indent-openers` take a list.
//! - `background` / `foreground` are three floats, and the foreground also
//!   sets the `default` face.
//! - the font (`set-font`) is resolved from a family name in Lisp and stored as
//!   a path.

use crate::query::lisp_string;
use crate::look::*;
use crate::{CompletionStyle, VideoControls};
#[cfg(doc)]
use crate::{Buffer, Editor};

/// What a window does with a line wider than it is.
///
/// Emacs' `truncate-lines`, named for what you see rather than for a boolean
/// nobody remembers the polarity of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LineOverflow {
    /// Cut the line at the pane edge and mark it, so a hidden tail is visible
    /// as a fact rather than as silence.
    Truncate,
    /// Continue the line on the next row. The default: text you cannot read is
    /// worse than text that took two rows to show you, and the `→` marking the
    /// tail tells you a line is long without telling you what is on it.
    #[default]
    Wrap,
}

impl LineOverflow {
    pub fn from_name(s: &str) -> Option<LineOverflow> {
        match s.to_ascii_lowercase().as_str() {
            "truncate" | "truncated" | "off" | "nil" => Some(LineOverflow::Truncate),
            "wrap" | "wrapped" | "on" | "t" => Some(LineOverflow::Wrap),
            _ => None,
        }
    }

    /// Drawn in the last column of a truncated line. `→` rather than Emacs'
    /// `$` because it says "there is more that way" without looking like text.
    pub const MARKER: char = '→';
}

// `Clone` but no longer `Copy`: `font_path` is a `String`, and every reader in
// the tree already takes `&Settings` — so the bound was costing nothing and
// keeping it would have meant putting the font somewhere other than the settings
// it plainly is one of.
//
// Typed fields, read directly by the renderer. Which of them Lisp can write by
// name, with what range, is [`settings::SETTINGS`]; a field there takes its
// default from `impl Default` below, which is the only place one is written.
#[derive(Clone, Debug)]
pub struct Settings {
    pub font_size: f32,
    /// The file the body text is set in, or `None` for the renderer's own
    /// search. A *path* and not a family name, because that is what opening a
    /// font takes and core has no font library to resolve a name with — see
    /// `set-font` in `runtime/library.lisp`, which is where a name becomes one.
    pub font_path: Option<String>,
    /// The files typeset pages and the editor's own words are set in, when a
    /// theme or a config has named one: see [`FontRole`].
    pub prose_path: Option<String>,
    pub ui_path: Option<String>,
    /// Shape, shadow, motion: what a theme may say besides its colours.
    pub look: Look,
    pub background: [f32; 3],
    pub foreground: [f32; 3],
    pub line_numbers: bool,
    pub tab_width: usize,
    /// What, at the end of a line, means the next line is *inside* something —
    /// so a newline after it indents one step further.
    ///
    /// `":"` for Python, `"{"` for the C family, `"("`, `"["`, `"do"`, `"then"`
    /// for the shells. A **table rather than a parser**, and deliberately: this
    /// runs on the Enter key, where a tree-sitter query would be a parse per
    /// keystroke to answer a question a suffix test gets right almost always. It
    /// is also the half a config has an opinion about, which is why it arrives
    /// from Lisp — `runtime/modes/modes.lisp` claims it per major mode, exactly
    /// as it claims the tab width beside it.
    ///
    /// Empty by default, which is *only* copy-the-previous-indent. A plain text
    /// buffer where `Notes:` opened a block would be worse than one that does
    /// nothing clever at all.
    ///
    /// Global rather than per buffer, unlike [`Buffer::text_width`], and the
    /// difference is which question is being asked: a measure is *drawn* for
    /// every pane at once, and this is only ever read for the buffer being typed
    /// into, which is by construction the live one.
    pub indent_openers: Vec<String>,
    /// Where completing prompts (`M-x`, find-file, buffer switch) are drawn.
    pub completion_style: CompletionStyle,
    /// Modeline bevel, in pixels, following Emacs' `:box :line-width`:
    /// positive raises, **negative sinks** (highlight and shadow swap), zero is
    /// flat. The sign is the whole feature, so this is deliberately signed and
    /// deliberately not clamped at zero.
    pub modeline_relief: i32,
    /// Padding inside the modeline, in pixels.
    pub modeline_pad: i32,
    /// Row height as a percentage of the font's own line spacing — CSS
    /// `line-height`, Emacs' `line-spacing`. 100 is the font's metric and what
    /// every terminal draws; 120–140 is what a modern editor ships, and is most
    /// of the difference between a page that reads as cramped and one that does
    /// not. The extra is split above and below the glyphs by the renderer.
    pub line_spacing: i32,
    /// Draw `!=` and `->` as the one glyph the font has for them, where it has
    /// one. Pixels only: a ligature covers the cells its characters did.
    pub ligatures: bool,
    /// Truncate a too-wide line with a marker, or wrap it.
    pub line_overflow: LineOverflow,
    /// Count from the cursor rather than from the top of the file. Orthogonal
    /// to `line_numbers`, which is whether the gutter is drawn at all.
    pub relative_line_numbers: bool,
    /// Columns the text column is held to, centred in its pane — Emacs'
    /// `olivetti-mode`, and what makes a prose buffer read like a page rather
    /// than like a terminal. **0 is off** and means the full width of the pane,
    /// which is what every code buffer wants: indentation is structure, and
    /// centring it puts the structure in the middle of nowhere.
    ///
    /// In columns rather than pixels because a measure is a count of
    /// characters — "66 characters per line" is the typographic rule, and it
    /// stays true when the font size changes.
    pub text_width: usize,
    /// Let the view keep going after the last line, into rows the document does
    /// not reach — Emacs, vim's `~` filler, VSCode's `scrollBeyondLastLine`.
    ///
    /// **Nothing is inserted.** The buffer is untouched and the empty rows are
    /// not a place: point cannot go there, the gutter does not number them, and
    /// a click in them lands at `point-max`. The whole feature is one number,
    /// [`Editor::max_scroll`], and this is the switch on it.
    pub scroll_past_end: bool,
    /// Play the loaded theme's ASCII animation on the dashboard. Off puts the
    /// logo back in its place; the tagline stays either way.
    pub theme_animation: bool,
    /// Milliseconds the drawn view takes to slide to where a key moved it, 0
    /// for at once. The renderer's alone: the editor's
    /// [`Viewport`](crate::Viewport) and everything read off it always jump.
    pub scroll_animation: u32,
    /// Milliseconds between presses of a movement key held down, 0 to leave it
    /// to the system. The app's alone: here a repeat is a key like any other.
    pub key_repeat: u32,
    /// Mark the lines git's index does not have, beside the text.
    pub git_gutter: bool,
    /// Say who last changed the cursor's line, after its end.
    pub inline_blame: bool,
    /// Show the diff a commit message is about beside it.
    pub commit_diff: bool,
    /// The longest a line of code may be. Not [`Settings::text_width`], which
    /// is a measure the text is *drawn* at, and wins for `gq` when it is set.
    pub fill_column: usize,
    /// The typing in `evil/code.rs`, in the languages it knows.
    pub smart_keys: bool,
    /// The typing in `evil/prose.rs`: lists that go on by themselves.
    pub continue_lists: bool,
    /// A stripe behind the line the cursor is on.
    pub current_line: bool,
    /// How loud every film is, in percent: one volume for the editor, as a
    /// machine has one.
    pub video_volume: u32,
    pub video_muted: bool,
    /// When the time and the bar are drawn over a film.
    pub video_controls: VideoControls,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font_size: 18.0,
            font_path: None,
            prose_path: None,
            ui_path: None,
            look: Look::default(),
            background: [0.06, 0.06, 0.09],
            foreground: [0.86, 0.90, 1.00],
            line_numbers: true,
            tab_width: 4,
            indent_openers: Vec::new(),
            completion_style: CompletionStyle::default(),
            modeline_relief: 0,
            modeline_pad: 8,
            line_spacing: 100,
            ligatures: true,
            line_overflow: LineOverflow::default(),
            relative_line_numbers: false,
            text_width: 0,
            // On, because both editors this one is measured against do it and
            // neither offers a way not to: vim draws `~` past the end and Emacs
            // lets the last line reach the top of the window. It is the switch
            // to turn it *off* that is the feature here.
            scroll_past_end: true,
            theme_animation: true,
            // Short enough that a held key's lag stays under a row, long enough
            // for half a page to be seen going past.
            scroll_animation: 100,
            // Twenty-five lines a second: fast enough to cross a screen in two,
            // slow enough to let go on the line you meant.
            key_repeat: 40,
            git_gutter: true,
            inline_blame: false,
            commit_diff: true,
            fill_column: 79, // PEP 8's
            smart_keys: true,
            continue_lists: false,
            current_line: true,
            video_volume: 100,
            video_muted: false,
            video_controls: VideoControls::default(),
        }
    }
}

/// What a setting holds, its bounds, and how it sits on [`Settings`].
///
/// The accessors are per kind so the generic write can parse and clamp once,
/// here, and hand the field a value that is already in range.
pub enum Kind {
    Integer {
        min: i64,
        max: i64,
        get: fn(&Settings) -> i64,
        set: fn(&mut Settings, i64),
    },
    Float {
        min: f32,
        max: f32,
        get: fn(&Settings) -> f32,
        set: fn(&mut Settings, f32),
    },
    Boolean {
        get: fn(&Settings) -> bool,
        set: fn(&mut Settings, bool),
    },
    /// `values` are the canonical spellings, which the reader answers; `set`
    /// takes those and any alias the field's own parser knows, and answers
    /// whether it knew the word.
    OneOf {
        values: &'static [&'static str],
        get: fn(&Settings) -> &'static str,
        set: fn(&mut Settings, &str) -> bool,
    },
}

pub struct Setting {
    /// The Lisp-facing name: the writer is `set-NAME`, the reader [`Setting::reader`].
    pub name: &'static str,
    /// One sentence, for `(settings)` and so for `describe-setting` and Claude.
    pub doc: &'static str,
    pub kind: Kind,
}

/// Every setting that is a plain value on [`Settings`]. Adding one is a row
/// here plus the field (and its default) on `Settings` and whatever code reads
/// it; the Lisp writer, reader, `(settings)` row and mode-local claim follow.
pub const SETTINGS: &[Setting] = &[
    Setting {
        name: "font-size",
        doc: "Body text size in points. Set *font-size* beside it (or call set-scale) so zooming steps from it.",
        kind: Kind::Float {
            min: 4.0,
            max: 400.0,
            get: |s| s.font_size,
            set: |s, v| s.font_size = v,
        },
    },
    Setting {
        name: "line-spacing",
        doc: "Row height as a percentage of the font's own line spacing, split above and below the glyphs.",
        kind: Kind::Integer {
            min: 100,
            max: 200,
            get: |s| s.line_spacing as i64,
            set: |s, v| s.line_spacing = v as i32,
        },
    },
    Setting {
        name: "ligatures",
        doc: "Draw operators like != and -> joined, where the font has ligatures; apart under the cursor.",
        kind: Kind::Boolean {
            get: |s| s.ligatures,
            set: |s, v| s.ligatures = v,
        },
    },
    Setting {
        name: "relative-line-numbers",
        // Editor-wide, unlike `line-numbers-p`, and deliberately: counting from
        // the cursor is about how you navigate, not about what a buffer holds.
        doc: "Number lines from the cursor, in visual rows, rather than from the top of the file.",
        kind: Kind::Boolean {
            get: |s| s.relative_line_numbers,
            set: |s, v| s.relative_line_numbers = v,
        },
    },
    Setting {
        name: "tab-width",
        doc: "Columns in a tab stop, and in one step of auto-indent.",
        kind: Kind::Integer {
            min: 1,
            max: 16,
            get: |s| s.tab_width as i64,
            set: |s, v| s.tab_width = v as usize,
        },
    },
    Setting {
        name: "fill-column",
        doc: "The longest a line of code may be: where Enter splits a line, and where gq wraps.",
        kind: Kind::Integer {
            min: 20,
            max: 400,
            get: |s| s.fill_column as i64,
            set: |s, v| s.fill_column = v as usize,
        },
    },
    Setting {
        name: "smart-keys",
        doc: "In Python and C++: Enter splits a long line, a comment or a string properly, and brackets and quotes close themselves.",
        kind: Kind::Boolean {
            get: |s| s.smart_keys,
            set: |s, v| s.smart_keys = v,
        },
    },
    Setting {
        name: "continue-lists",
        doc: "While typing: Enter in a list item starts the next one, Tab and S-Tab nest it, and both move between a table's cells. Org turns it on for itself.",
        kind: Kind::Boolean {
            get: |s| s.continue_lists,
            set: |s, v| s.continue_lists = v,
        },
    },
    Setting {
        name: "highlight-line",
        doc: "Draw a stripe behind the line the cursor is on. Org turns it off for itself, where a line is a paragraph.",
        kind: Kind::Boolean {
            get: |s| s.current_line,
            set: |s, v| s.current_line = v,
        },
    },
    Setting {
        name: "scroll-past-end",
        doc: "Let the view scroll past the last line into empty rows; generated buffers keep the full-pane clamp.",
        kind: Kind::Boolean {
            get: |s| s.scroll_past_end,
            set: |s, v| s.scroll_past_end = v,
        },
    },
    Setting {
        name: "theme-animation",
        doc: "Play the theme's ASCII animation on the dashboard; off shows the logo there instead.",
        kind: Kind::Boolean {
            get: |s| s.theme_animation,
            set: |s, v| s.theme_animation = v,
        },
    },
    Setting {
        name: "scroll-animation",
        doc: "Milliseconds the view slides for when a key moves it (C-d, z z, n, j at the edge); 0 jumps.",
        kind: Kind::Integer {
            min: 0,
            max: 2000,
            get: |s| s.scroll_animation as i64,
            set: |s, v| s.scroll_animation = v as u32,
        },
    },
    Setting {
        name: "key-repeat",
        doc: "Milliseconds between steps of a held arrow, h, j, k or l; never slower than the system's rate, 0 is exactly it.",
        kind: Kind::Integer {
            min: 0,
            max: 1000,
            get: |s| s.key_repeat as i64,
            set: |s, v| s.key_repeat = v as u32,
        },
    },
    Setting {
        name: "completion-style",
        doc: "Where completing prompts are drawn: a floating box, a panel at the bottom, or one line.",
        kind: Kind::OneOf {
            values: &["center", "bottom", "minibuffer"],
            get: |s| match s.completion_style {
                CompletionStyle::Minibuffer => "minibuffer",
                CompletionStyle::Bottom => "bottom",
                CompletionStyle::Center => "center",
            },
            set: |s, w| CompletionStyle::from_name(w).map(|c| s.completion_style = c).is_some(),
        },
    },
    Setting {
        name: "modeline-relief",
        // Signed on purpose, and clamped symmetrically: the sign is the
        // feature (Emacs' `:box :line-width`), so squashing negatives would
        // silently drop "sunken".
        doc: "Modeline bevel in pixels: positive raises it, negative sinks it, 0 is flat.",
        kind: Kind::Integer {
            min: -16,
            max: 16,
            get: |s| s.modeline_relief as i64,
            set: |s, v| s.modeline_relief = v as i32,
        },
    },
    Setting {
        name: "modeline-pad",
        doc: "Padding inside the modeline in pixels; more makes the bar taller.",
        kind: Kind::Integer {
            min: 0,
            max: 64,
            get: |s| s.modeline_pad as i64,
            set: |s, v| s.modeline_pad = v as i32,
        },
    },
    // The look. A theme may say any of these: see `crate::look`.
    Setting {
        name: "corner-radius",
        doc: "How round panels, tabs, selections and panes are, in points; 0 is square.",
        kind: Kind::Integer {
            min: 0,
            max: 24,
            get: |s| s.look.radius as i64,
            set: |s, v| s.look.radius = v as i32,
        },
    },
    Setting {
        name: "border-width",
        doc: "The line round a panel, in points; 0 draws none.",
        kind: Kind::Integer {
            min: 0,
            max: 4,
            get: |s| s.look.border as i64,
            set: |s, v| s.look.border = v as i32,
        },
    },
    Setting {
        name: "border-style",
        doc: "What is round a panel or a button: a line, or the two tones of an old workstation's, which go in when it is pressed.",
        kind: Kind::OneOf {
            values: BorderStyle::WORDS,
            get: |s| s.look.border_style.name(),
            set: |s, w| BorderStyle::from_name(w).map(|v| s.look.border_style = v).is_some(),
        },
    },
    Setting {
        // Not `shadow`, whose reader would be `cl:shadow`.
        name: "shadow-strength",
        doc: "How strong a panel's shadow is, in percent; 0 casts none.",
        kind: Kind::Integer {
            min: 0,
            max: 100,
            get: |s| s.look.shadow as i64,
            set: |s, v| s.look.shadow = v as i32,
        },
    },
    Setting {
        name: "shadow-style",
        doc: "What a panel casts: a blurred shadow, a solid one down and to the right, or the accent's light.",
        kind: Kind::OneOf {
            values: ShadowStyle::WORDS,
            get: |s| s.look.shadow_style.name(),
            set: |s, w| ShadowStyle::from_name(w).map(|v| s.look.shadow_style = v).is_some(),
        },
    },
    Setting {
        name: "density",
        doc: "How much air there is around text, in the document's rows and in the chrome.",
        kind: Kind::OneOf {
            values: Density::WORDS,
            get: |s| s.look.density.name(),
            set: |s, w| Density::from_name(w).map(|v| s.look.density = v).is_some(),
        },
    },
    Setting {
        name: "page-margin",
        doc: "Points between a window's edge and its text.",
        kind: Kind::Integer {
            min: 0,
            max: 96,
            get: |s| s.look.page_margin as i64,
            set: |s, v| s.look.page_margin = v as i32,
        },
    },
    Setting {
        name: "pane-gap",
        doc: "Points between windows, which are then cards on a darker ground; 0 leaves a hairline between them.",
        kind: Kind::Integer {
            min: 0,
            max: 32,
            get: |s| s.look.pane_gap as i64,
            set: |s, v| s.look.pane_gap = v as i32,
        },
    },
    Setting {
        name: "tab-bar",
        doc: "Whether the open files are tabs along the top of the frame: always, once there are two, or never.",
        kind: Kind::OneOf {
            values: TabBar::WORDS,
            get: |s| s.look.tab_bar.name(),
            set: |s, w| TabBar::from_name(w).map(|v| s.look.tab_bar = v).is_some(),
        },
    },
    Setting {
        name: "tab-style",
        doc: "How the current tab is told from the others.",
        kind: Kind::OneOf {
            values: TabStyle::WORDS,
            get: |s| s.look.tab_style.name(),
            set: |s, w| TabStyle::from_name(w).map(|v| s.look.tab_style = v).is_some(),
        },
    },
    Setting {
        name: "modeline-style",
        doc: "What the strip at the foot of a window is made of.",
        kind: Kind::OneOf {
            values: ModelineStyle::WORDS,
            get: |s| s.look.modeline.name(),
            set: |s, w| ModelineStyle::from_name(w).map(|v| s.look.modeline = v).is_some(),
        },
    },
    Setting {
        name: "modeline-scope",
        doc: "Whether every window has a modeline or the frame has one.",
        kind: Kind::OneOf {
            values: ModelineScope::WORDS,
            get: |s| s.look.modeline_scope.name(),
            set: |s, w| ModelineScope::from_name(w).map(|v| s.look.modeline_scope = v).is_some(),
        },
    },
    Setting {
        name: "dashboard-style",
        doc: "The startup screen: a page of text, or a panel of an application.",
        kind: Kind::OneOf {
            values: DashboardStyle::WORDS,
            get: |s| s.look.dashboard.name(),
            set: |s, w| DashboardStyle::from_name(w).map(|v| s.look.dashboard = v).is_some(),
        },
    },
    Setting {
        name: "cursor-style",
        doc: "The cursor's shape in Normal state; Insert's is always a bar.",
        kind: Kind::OneOf {
            values: CursorStyle::WORDS,
            get: |s| s.look.cursor.name(),
            set: |s, w| CursorStyle::from_name(w).map(|v| s.look.cursor = v).is_some(),
        },
    },
    Setting {
        name: "cursor-animation",
        doc: "Milliseconds the cursor takes to travel to where a key put it; 0 jumps.",
        kind: Kind::Integer {
            min: 0,
            max: 500,
            get: |s| s.look.cursor_ms as i64,
            set: |s, v| s.look.cursor_ms = v as u32,
        },
    },
    Setting {
        name: "cursor-blink",
        doc: "Whether a cursor left alone stays lit, goes on and off, or fades in and out.",
        kind: Kind::OneOf {
            values: CursorBlink::WORDS,
            get: |s| s.look.cursor_blink.name(),
            set: |s, w| CursorBlink::from_name(w).map(|v| s.look.cursor_blink = v).is_some(),
        },
    },
    Setting {
        name: "motion",
        doc: "How panels, tabs and hovers come and go.",
        kind: Kind::OneOf {
            values: Motion::WORDS,
            get: |s| s.look.motion.name(),
            set: |s, w| Motion::from_name(w).map(|v| s.look.motion = v).is_some(),
        },
    },
    Setting {
        name: "current-line-style",
        doc: "How the line the cursor is on is marked, where highlight-line is on.",
        kind: Kind::OneOf {
            values: LineStyle::WORDS,
            get: |s| s.look.line.name(),
            set: |s, w| LineStyle::from_name(w).map(|v| s.look.line = v).is_some(),
        },
    },
    Setting {
        name: "indent-guides",
        doc: "The lines down the indentation of code.",
        kind: Kind::OneOf {
            values: IndentGuides::WORDS,
            get: |s| s.look.guides.name(),
            set: |s, w| IndentGuides::from_name(w).map(|v| s.look.guides = v).is_some(),
        },
    },
    Setting {
        name: "scroll-bar",
        doc: "When a window's scroll bar is drawn: while it is of use, always, or never.",
        kind: Kind::OneOf {
            values: ScrollBar::WORDS,
            get: |s| s.look.scroll_bar.name(),
            set: |s, w| ScrollBar::from_name(w).map(|v| s.look.scroll_bar = v).is_some(),
        },
    },
    Setting {
        name: "backdrop",
        doc: "What is drawn behind the text.",
        kind: Kind::OneOf {
            values: Backdrop::WORDS,
            get: |s| s.look.backdrop.name(),
            set: |s, w| Backdrop::from_name(w).map(|v| s.look.backdrop = v).is_some(),
        },
    },
    Setting {
        name: "backdrop-strength",
        doc: "How much of the backdrop there is, in percent.",
        kind: Kind::Integer {
            min: 0,
            max: 100,
            get: |s| s.look.backdrop_strength as i64,
            set: |s, v| s.look.backdrop_strength = v as i32,
        },
    },
    Setting {
        name: "screen-scanlines",
        doc: "How dark it is between the rows an old screen draws the window in, in percent; 0 is no such screen.",
        kind: Kind::Integer {
            min: 0,
            max: 100,
            get: |s| s.look.scanlines as i64,
            set: |s, v| s.look.scanlines = v as i32,
        },
    },
    Setting {
        name: "screen-glow",
        doc: "How much light text and blocks spill on the glass round them, in percent; 0 is none.",
        kind: Kind::Integer {
            min: 0,
            max: 100,
            get: |s| s.look.phosphor as i64,
            set: |s, v| s.look.phosphor = v as i32,
        },
    },
    Setting {
        name: "screen-curve",
        doc: "How far the glass of the window bulges, in percent; 0 is flat.",
        kind: Kind::Integer {
            min: 0,
            max: 100,
            get: |s| s.look.curve as i64,
            set: |s, v| s.look.curve = v as i32,
        },
    },
    Setting {
        name: "screen-vignette",
        doc: "How much darker the window is towards its corners, in percent; 0 is not at all.",
        kind: Kind::Integer {
            min: 0,
            max: 100,
            get: |s| s.look.vignette as i64,
            set: |s, v| s.look.vignette = v as i32,
        },
    },
    Setting {
        name: "ui-face",
        doc: "What the editor's own words are set in: the system's font, the serif of a typeset page, or the coding font.",
        kind: Kind::OneOf {
            values: UiFace::WORDS,
            get: |s| s.look.ui_face.name(),
            set: |s, w| UiFace::from_name(w).map(|v| s.look.ui_face = v).is_some(),
        },
    },
    Setting {
        name: "ui-size",
        doc: "The size of the editor's own words, in percent of the text's.",
        kind: Kind::Integer {
            min: 60,
            max: 120,
            get: |s| s.look.ui_size as i64,
            set: |s, v| s.look.ui_size = v as i32,
        },
    },
    Setting {
        name: "font-scale",
        doc: "The text's size in percent of font-size, for a font that is drawn small or large for its points.",
        kind: Kind::Integer {
            min: 50,
            max: 200,
            get: |s| s.look.font_scale as i64,
            set: |s, v| s.look.font_scale = v as i32,
        },
    },
    Setting {
        name: "git-gutter",
        doc: "Mark added, changed and deleted lines beside the text, against git's index and unsaved edits included.",
        kind: Kind::Boolean {
            get: |s| s.git_gutter,
            set: |s, v| s.git_gutter = v,
        },
    },
    Setting {
        name: "inline-blame",
        doc: "Say after the cursor's line who last changed it, when, and in which commit.",
        kind: Kind::Boolean {
            get: |s| s.inline_blame,
            set: |s, v| s.inline_blame = v,
        },
    },
    Setting {
        name: "commit-diff",
        doc: "Show the diff that a commit message is about beside it while it is written.",
        kind: Kind::Boolean {
            get: |s| s.commit_diff,
            set: |s, v| s.commit_diff = v,
        },
    },
    Setting {
        name: "video-volume",
        doc: "How loud videos play, in percent of the system's volume.",
        kind: Kind::Integer {
            min: 0,
            max: 100,
            get: |s| s.video_volume as i64,
            set: |s, v| s.video_volume = v as u32,
        },
    },
    Setting {
        name: "video-muted",
        doc: "Play videos without their sound.",
        kind: Kind::Boolean {
            get: |s| s.video_muted,
            set: |s, v| s.video_muted = v,
        },
    },
    Setting {
        name: "video-controls",
        doc: "When the time and the progress bar are drawn over a video: when paused and just after a key, always, or never.",
        kind: Kind::OneOf {
            values: &["auto", "always", "never"],
            get: |s| match s.video_controls {
                VideoControls::Auto => "auto",
                VideoControls::Always => "always",
                VideoControls::Never => "never",
            },
            set: |s, w| {
                s.video_controls = match w {
                    "auto" => VideoControls::Auto,
                    "always" => VideoControls::Always,
                    "never" => VideoControls::Never,
                    _ => return false,
                };
                true
            },
        },
    },
];

impl Setting {
    /// The zero-argument reader's name: `NAME-p` for a flag, as Lisp spells a
    /// predicate (`scroll-past-end-p`), else the name itself.
    pub fn reader(&self) -> String {
        match self.kind {
            Kind::Boolean { .. } => format!("{}-p", self.name),
            _ => self.name.to_string(),
        }
    }

    /// The current value, as Lisp source.
    pub fn read(&self, s: &Settings) -> String {
        match &self.kind {
            Kind::Integer { get, .. } => get(s).to_string(),
            // `{:?}` always prints the point, so 18.0 reads back as a float and
            // `(set-font-size (font-size))` round-trips.
            Kind::Float { get, .. } => format!("{:?}", get(s)),
            Kind::Boolean { get, .. } => if get(s) { "t" } else { "nil" }.into(),
            Kind::OneOf { get, .. } => lisp_string(get(s)),
        }
    }

    /// Parse `text`, clamp it to the row's range and store it. Out of range is
    /// clamped, not refused, as every setter always has; only a value of the
    /// wrong shape is an error.
    pub fn write(&self, s: &mut Settings, text: &str) -> Result<(), String> {
        let text = text.trim();
        let bad = |want: &str| Err(format!("set-{}: expected {want}, got {text:?}", self.name));
        match &self.kind {
            Kind::Integer { min, max, set, .. } => match text.parse::<i64>() {
                Ok(v) => set(s, v.clamp(*min, *max)),
                Err(_) => return bad("an integer"),
            },
            Kind::Float { min, max, set, .. } => match text.parse::<f32>() {
                Ok(v) if !v.is_nan() => set(s, v.clamp(*min, *max)),
                _ => return bad("a number"),
            },
            // Lisp sends exactly these two; anything else is a caller that did
            // not go through the generated writer, and guessing would be worse.
            Kind::Boolean { set, .. } => match text.to_ascii_lowercase().as_str() {
                "t" => set(s, true),
                "nil" => set(s, false),
                _ => return bad("t or nil"),
            },
            Kind::OneOf { values, set, .. } => {
                if !set(s, text) {
                    return bad(&format!("one of {}", values.join(" ")));
                }
            }
        }
        Ok(())
    }

    /// One `(settings)` row: `(:name :kind :range :default :value :reader
    /// :writer :doc)`. `:range` is `(MIN MAX)`, the allowed words, or NIL.
    pub fn describe(&self, s: &Settings) -> String {
        let (kind, range) = match &self.kind {
            Kind::Integer { min, max, .. } => (":integer", format!("({min} {max})")),
            Kind::Float { min, max, .. } => (":float", format!("({min:?} {max:?})")),
            Kind::Boolean { .. } => (":boolean", "nil".into()),
            Kind::OneOf { values, .. } => (
                ":one-of",
                format!("({})", values.iter().map(|v| lisp_string(v)).collect::<Vec<_>>().join(" ")),
            ),
        };
        format!(
            "(:name {} :kind {kind} :range {range} :default {} :value {} :reader {} :writer {} :doc {})",
            lisp_string(self.name),
            self.read(&Settings::default()),
            self.read(s),
            lisp_string(&self.reader()),
            lisp_string(&format!("set-{}", self.name)),
            lisp_string(self.doc),
        )
    }
}

pub fn find(name: &str) -> Option<&'static Setting> {
    SETTINGS.iter().find(|s| s.name == name)
}

/// The row whose reader is `name` — what the `query.rs` fallback asks.
pub fn by_reader(name: &str) -> Option<&'static Setting> {
    SETTINGS.iter().find(|s| s.reader() == name)
}

/// What [`EditorCommand::Set`](crate::EditorCommand::Set) does.
pub fn set(s: &mut Settings, name: &str, text: &str) -> Result<(), String> {
    match find(name) {
        Some(row) => row.write(s, text),
        None => Err(format!("no such setting: {name}")),
    }
}

/// `(settings)`: every row, in table order.
pub fn describe_all(s: &Settings) -> String {
    let rows: Vec<String> = SETTINGS.iter().map(|r| r.describe(s)).collect();
    format!("({})", rows.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_writes_clamps_and_reads_back() {
        let mut s = Settings::default();
        assert!(set(&mut s, "tab-width", "99").is_ok());
        assert_eq!(s.tab_width, 16);
        assert!(set(&mut s, "modeline-relief", "-99").is_ok());
        assert_eq!(s.modeline_relief, -16, "signed: the floor is -16, not 0");
        assert!(set(&mut s, "font-size", "1").is_ok());
        assert_eq!(find("font-size").unwrap().read(&s), "4.0");
        assert!(set(&mut s, "scroll-past-end", "nil").is_ok());
        assert_eq!(by_reader("scroll-past-end-p").unwrap().read(&s), "nil");
        // An alias is accepted, and read back as the canonical word.
        assert!(set(&mut s, "completion-style", "telescope").is_ok());
        assert_eq!(find("completion-style").unwrap().read(&s), "\"center\"");
        assert!(set(&mut s, "completion-style", "sideways").is_err());
        assert!(set(&mut s, "tab-width", "four").is_err());
        assert!(set(&mut s, "no-such-thing", "1").unwrap_err().contains("no such setting"));
    }

    /// The docs are hand-written, so they are checked: every row must appear in
    /// the Appearance table of both `docs/config.org` and `docs/reference.org`,
    /// on a line naming its writer and reader, saying its range and its default
    /// the way this table does. Fix the doc row, not this test.
    #[test]
    fn the_appearance_tables_in_the_docs_agree_with_this_one() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/");
        let defaults = Settings::default();
        for doc in ["config.org", "reference.org"] {
            let text = std::fs::read_to_string(format!("{root}{doc}")).unwrap();
            let section: Vec<&str> = text
                .lines()
                .skip_while(|l| *l != "* Appearance")
                .skip(1)
                .take_while(|l| !l.starts_with("* "))
                .filter(|l| l.starts_with('|'))
                .collect();
            for row in SETTINGS {
                let writer = format!("(set-{} ", row.name);
                let reader = format!("({})", row.reader());
                let line = section
                    .iter()
                    .find(|l| l.contains(&writer) && l.contains(&reader))
                    .unwrap_or_else(|| panic!("{doc}: no Appearance row with {writer}…) and {reader}"));
                let mut want = vec![format!("default ={}=", row.read(&defaults))];
                match &row.kind {
                    Kind::Integer { min, max, .. } => want.push(format!("{min}–{max}")),
                    Kind::Float { min, max, .. } => want.push(format!("{min}–{max}")),
                    Kind::Boolean { .. } => {}
                    Kind::OneOf { values, .. } => {
                        want.extend(values.iter().map(|v| format!("=\"{v}\"=")))
                    }
                }
                for w in want {
                    assert!(line.contains(&w), "{doc}: the {} row must say {w}: {line}", row.name);
                }
            }
        }
    }
}

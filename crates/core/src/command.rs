//! [`EditorCommand`]: everything that can be asked of the editor, and the two
//! questions asked of a command before it is carried out — does it change the
//! text, and does it need the app. Carrying one out is `apply.rs`.

use super::*;

/// The single channel of document mutation. Keyboard input and the Lisp
/// runtime both produce these; [`Editor::apply`] is the only consumer.
#[derive(Clone, Debug, PartialEq)]
pub enum EditorCommand {
    /// Snapshot the document for undo. Emitted as the first command of any
    /// mutating group so one `u` reverses one user-level edit.
    Checkpoint,
    InsertChar(char),
    InsertText(String),
    InsertNewline,
    DeleteBackward,
    DeleteForward,
    /// Delete `[start, end)` in char offsets.
    DeleteRange(usize, usize),
    /// Insert `text` at a char offset, leaving point after it. The insert twin
    /// of [`EditorCommand::DeleteRange`] — for an edit whose position is
    /// computed rather than "wherever the cursor is". See `Buffer::insert_at`.
    InsertAt(usize, String),
    /// Copy `[start, end)` into the unnamed register.
    Yank {
        start: usize,
        end: usize,
        linewise: bool,
    },
    /// Put literal text in the register — a block yank is several disjoint
    /// runs, so there is no single range to copy.
    SetRegister {
        text: String,
        linewise: bool,
    },
    Paste {
        after: bool,
    },
    MoveCursor(Direction),
    MoveTo(usize),
    /// Add, drop or place the other cursors. See [`Cursors`].
    Cursors(Cursors),
    /// Put `text` in place of the `len` characters before the cursor, and
    /// before every other cursor that has the same characters there — an
    /// accepted completion, which is typed at all of them or at one.
    ReplaceBefore {
        len: usize,
        text: String,
    },
    /// Scroll the view by whole lines; negative is toward the top of the file.
    /// The mouse wheel produces these.
    ScrollLines(i32),
    /// Scroll the view by pixels, for a wheel that glides rather than jumps.
    /// Whole rows go to `scroll`/`scroll_row`; the rest is `scroll_px`.
    ScrollPixels(i32),
    /// Put line `.0` at the top of the view, less the thousandths `.1` of it that
    /// are above the edge: where a hand on the scroll bar has taken it.
    ScrollTo(usize, u32),
    Undo,
    Redo,

    SetMode(Mode),
    ShowDashboard,
    Message(String),
    /// What the status line shows, *without* a line in [`Editor::messages`].
    /// For progress — a stream's running count, a spinner's word — which is
    /// true for half a second and would otherwise flood the log a reader opens
    /// to find out what went wrong. `--control`'s `message` events read the
    /// log, so this is also invisible to `wait_for_message`; poll `status`.
    Status(String),
    /// Set the `%N` modeline note. Empty takes it down.
    SetModelineNote(String),
    Quit,

    // --- settings, all reachable from Lisp ---
    /// Any setting in [`settings::SETTINGS`], by its Lisp name, with the value
    /// spelled as text (`"4"`, `"t"`, `"center"`); the table parses and clamps
    /// it. A wrong name or shape reports in the status line.
    Set { name: String, value: String },
    /// Set one of the three faces by file path, or `None` to go back to the
    /// renderer's own search. Takes effect on the next frame — see
    /// `Renderer::sync`.
    SetFontPath(crate::look::FontRole, Option<String>),
    /// Ask the app what fonts are installed. Answered asynchronously, by calling
    /// `(%fonts-listed ...)` in the image: core does no IO and has no font
    /// library, so this is a *request* rather than a query, in the shape
    /// [`EditorCommand::Term`] and [`EditorCommand::Project`] already have.
    ListFonts,
    /// Write whatever picture is on the clipboard to a file, and tell the image
    /// where it went by calling `(%clipboard-image "PATH")` — or with NIL when
    /// there is none.
    ///
    /// A *request*, in `ListFonts`' shape and for its reason: core does no IO
    /// and has no clipboard, and the layer that owns a window is the only one
    /// that can reach the pasteboard. Answered asynchronously, so the command
    /// that asked has already returned by the time the path arrives — which is
    /// why the answer is a call into Lisp rather than a value.
    ClipboardImage,
    SetBackground([f32; 3]),
    SetForeground([f32; 3]),
    SetSyntaxColor(String, [f32; 3]),
    /// The face's weight and slant, by name: bold then italic. Separate from
    /// [`EditorCommand::SetSyntaxColor`] rather than folded into it because a
    /// theme overwhelmingly wants to set a colour and say nothing about weight,
    /// and one command carrying both would make every such line say `nil nil`.
    SetFaceStyle(String, bool, bool),
    /// Empty the face table — see [`Theme::reset`]. `load-theme` sends this
    /// before it loads the file, so nothing survives from the theme before.
    ResetFaces,
    SetLineNumbers(bool),
    /// Space-separated line endings that open a block, for auto-indent — see
    /// [`Settings::indent_openers`]. Empty is "only copy the previous indent".
    SetIndentOpeners(String),
    /// Columns of text to centre in the pane; 0 turns it off. See
    /// [`Settings::text_width`].
    SetTextWidth(usize),
    /// `"truncate"` or `"wrap"`.
    SetLineOverflow(String),

    /// Names offered by `M-x`. The Lisp image publishes these at startup and
    /// after a config reload.
    ClearCommands,
    RegisterCommand(String),
    /// Index into [`Editor::buffer_names`]; 0 is the current buffer.
    SwitchBuffer(usize),
    /// The same, by id. What the switcher's preview uses, because switching
    /// reorders the list and an index taken before one is stale after it.
    SwitchBufferId(BufferId),

    // --- major and minor modes ---
    /// Replace the current buffer's major mode. Fires `<name>-hook` in Lisp.
    SetMajorMode(String),
    /// Major modes whose buffers show no line-number gutter, space-separated.
    /// One string rather than a list because the write envelope carries one.
    SetNoGutterModes(String),
    /// Turn a minor mode on or off in the current buffer.
    SetMinorMode(String, bool),

    // --- windows and frames ---
    /// Magnify the focused window by `n` steps of [`frame::ZOOM_STEPS`]; `0`
    /// puts it back to 100%.
    ///
    /// The window and not the frame, and not the `font-size` setting: `font_size` is the
    /// size of text everywhere and stays exactly that, while this is one pane
    /// asking to be larger than its neighbour. Reading a paper beside the code
    /// you are writing about it is the case, and it is the case a per-frame
    /// zoom cannot serve at all.
    ZoomWindow(i32),
    /// Split the focused window; the new one shows the same buffer.
    SplitWindow(frame::Split),
    /// A new window over the others, on the buffer the current one shows.
    OpenFloat,
    /// Float the current window, or put it back into the tree.
    ToggleFloat,
    /// Do one of [`frame::Arrange`] to it.
    Arrange(frame::Arrange),
    /// The tabs at the top of the frame, and what goes on one. See [`crate::tabs`].
    Tabs(crate::tabs::TabEdit),
    CloseWindow,
    FocusNextWindow,
    FocusWindow(frame::WindowId),
    /// A new OS window, opening on the dashboard.
    NewFrame,
    CloseFrame,
    /// Replace the running process with a fresh start of its own binary —
    /// `load-new-build` — carrying the editor across in a [`session`] snapshot,
    /// so the buffers, unsaved text, cursors and layout come back as they were.
    ///
    /// The app's alone: core cannot exec anything, and the window geometry and
    /// the OS windows the frames live in are the app's to save and remake.
    Restart,
    /// Move focus to another frame. Not a bare assignment to `focus_frame`:
    /// the live buffer belongs to the *focused* window, so switching frames
    /// has to park it and adopt the new frame's window, or clicking between
    /// two frames swaps the buffers they were showing.
    FocusFrame(usize),

    /// A git verb — `"status"`, `"stage"`, `"unstage"`, `"stage-all"`,
    /// `"unstage-all"`, `"commit"`, `"commit-finish"`, `"push"`, `"pull"`,
    /// `"refresh"`. Core has no git in it; the app runs these and feeds the
    /// result back as buffer text, the same shape as `OpenFile`.
    Git(String),

    /// A project verb — `"find-file"`, `"find-dir"`, `"switch"`, `"open"`,
    /// `"dired"`, `"compile"`, `"test"`, `"root"`, `"forget"`. Core has no
    /// filesystem in it.
    Project(String),
    /// A terminal verb — `"open"` or `"close"`. Core has no processes in it.
    Term(String),
    /// A keystroke bound for the shell rather than for the editor. Produced by
    /// `handle_key` in [`Mode::Terminal`] and consumed by the app, which owns
    /// the PTY; core never encodes it, since what a terminal wants for a given
    /// key is terminal knowledge.
    TermKey(Key),

    /// A dired verb — `"open"`, `"up"`, `"enter"`, `"mark"`, `"unmark"`,
    /// `"toggle-marks"`, `"flag-delete"`, `"execute"`, `"rename"`, `"copy"`,
    /// `"mkdir"`, `"create-file"`, `"toggle-hidden"`, `"refresh"`. Core has no
    /// filesystem in it.
    Dired(String),

    // --- dashboard, configured from Lisp ---
    SetDashboardBanner(String),
    /// The picture above the banner. `None` takes it away again.
    SetDashboardLogo(Option<ImageId>),
    /// The loaded theme's tagline and animation. One command because they are
    /// one theme's: two would let a frame show the old picture over the new line.
    SetThemeCharacter {
        tagline: String,
        art: Option<dashboard::Art>,
    },
    /// Some frames of that animation; see [`dashboard::Dashboard::take_frames`].
    AddThemeFrames {
        text: String,
        first: usize,
        count: usize,
    },
    /// The game in that animation. `on` with no frame starts it, `on` with one
    /// shows it, and off ends it; see [`dashboard::Play`].
    PlayTheme {
        on: bool,
        frame: String,
    },
    ClearDashboardItems,
    AddDashboardItem {
        key: char,
        label: String,
        action: String,
        /// The global key sequence for the same command, drawn flush right.
        /// Empty for none — see [`dashboard::Item::hint`].
        hint: String,
    },

    // --- keymap, configured from Lisp ---
    BindKey {
        mode: String,
        keys: String,
        command: String,
    },
    /// Run a Lisp function by name. Produced by core, consumed by the app,
    /// which forwards it to the Lisp thread.
    CallLisp(String),

    // --- files ---
    OpenFile(PathBuf),
    /// Open a file and jump to a line, from a `path:line:text` hit — what
    /// ripgrep prints, and what `consult-ripgrep` picking a match means. One
    /// command rather than an open followed by a jump, because the jump has to
    /// happen after the file is read and core cannot do the reading.
    OpenAt(String),
    SaveFile(Option<PathBuf>),

    /// Re-read the live buffer from the file it is visiting, discarding what is
    /// in it.
    ///
    /// The manual half of auto-revert, and it exists because the automatic half
    /// deliberately refuses one case: a buffer with unsaved changes is never
    /// silently clobbered, so a file rewritten underneath it — by a formatter,
    /// by `git checkout`, by an agent editing the file you are sitting in — is
    /// announced and *not* taken. This is how you then say "take it anyway",
    /// and it is guarded by a [`EditorCommand::Confirmed`] in exactly that case
    /// because the text it discards has never been written down anywhere.
    ///
    /// The app's, not core's: the file is the app's to read, and the splice that
    /// keeps markers and overlays alive is [`Editor::revert_buffer`].
    RevertBuffer,

    /// "The user has already said yes to this" — the answer to a
    /// [`PromptKind::Confirm`], carrying the command it was guarding.
    ///
    /// The wrapper exists because the guard lives at the same place that runs
    /// the action: a bare `SaveFile` coming back from the prompt would be
    /// checked again and ask again, forever. Wrapping is what lets one guarded
    /// site both ask the question and recognise its own answer, instead of every
    /// guarded command needing a twin variant that skips the check.
    Confirmed(Box<EditorCommand>),

    /// Change or remove an overlay. Deliberately *not* in
    /// [`EditorCommand::mutates_document`]: an overlay is drawing rather than
    /// text, so a face can be put on dired's listing or magit's status without
    /// the read-only guard refusing it.
    ///
    /// Making one is not here — it has to hand a handle back, which a command
    /// cannot do, so [`Editor::make_overlay`] is a method the way
    /// [`Editor::make_marker`] is.
    Overlay(OverlayEdit),

    // --- lisp-api: the variants the image could not work around --------------
    //
    // Each of these was a row of the "genuinely unreachable from Lisp" table in
    // `docs/boundary.org`. They are here rather than scattered because the enum
    // is the one file the Lisp side cannot route around, and because they share
    // an argument: none of them needs the app layer, so all of them are applied
    // on the spot and a read that follows one sees it.

    /// A buffer with no file behind it, named by the string — `*Messages*`,
    /// `*xref*`, a scratchpad. Switches to it if a buffer of that name is
    /// already open, so calling it twice is a *show*, not a second copy.
    ///
    /// Deliberately not [`BufferKind`]-flavoured: a generated buffer is
    /// read-only and re-rendered from state, and this one is an ordinary text
    /// buffer that Lisp owns. It is `*scratch*`, not `*magit*`.
    CreateBuffer(String),
    /// Call the live buffer something else: one that Lisp made, and shows one thing
    /// after another in, as help does a topic. Refused for a file, whose name is where it
    /// is, and for a name another buffer has, by which that one would be meant.
    RenameBuffer(String),
    /// Kill the buffer at that index in [`Editor::buffer_names`] — 0 is the live
    /// one. The last remaining buffer is refused: Emacs always has one, and an
    /// editor showing nothing has no state to draw.
    ///
    /// No confirmation, ever, whatever the buffer's `modified` flag says. Asking
    /// is policy and policy is Lisp's — `(buffer-modified-p)` is a reader.
    KillBuffer(usize),
    /// The live buffer's tree-sitter language, or `None` for plain text. The
    /// missing writer beside [`EditorCommand::SetMajorMode`]: a mode is what
    /// Lisp dispatches on, a language is what gets highlighted, and a buffer
    /// created from Lisp had no way to ask for colour.
    SetLanguage(Option<String>),
    /// Refuse, or stop refusing, every edit to the live buffer.
    ///
    /// The writer that made [`BufferKind::is_generated`] stop being the only
    /// answer to "may I type here". A mode that renders rather than edits — the
    /// first is `org-frozen-mode` — sets it on entry and clears it on exit, and
    /// gets `i`, `x`, `p`, `u` and every Lisp `insert` refused for as long as it
    /// is on. See [`Buffer::read_only`] for why this is not a [`BufferKind`].
    ///
    /// Deliberately *not* [`EditorCommand::mutates_document`]: turning the flag
    /// off would then be the one edit a read-only buffer could never accept, and
    /// the mode could never be left.
    SetReadOnly(bool),
    /// Name the Lisp function that converts the live buffer's file — see
    /// [`Buffer::codec`]. `None` hands the file back to the plain text path.
    SetCodec(Option<String>),
    /// What a mode says after its name on the modeline, for buffer `buffer` or the
    /// live one. See [`Buffer::mode_process`].
    SetModeProcess { buffer: Option<BufferId>, text: String },
    /// Replace buffer `buffer`'s text as though it had just been read from
    /// its file: unmodified, with no undo history to walk back into.
    ///
    /// What a codec's `:load` answers with. Through
    /// [`Editor::revert_buffer`], so markers and overlays outside the change
    /// survive; the undo list goes because its snapshots describe the *file's*
    /// text, and `u` would otherwise put raw JSON back into a notebook.
    LoadText { buffer: BufferId, text: String },
    /// Write `text` to `path` as buffer `buffer`'s save — a codec's `:save`
    /// answer. The app's: it is the ordinary save with the text supplied,
    /// skipping only the questions the save that asked for it already put.
    /// `at` is the buffer's [`Buffer::change_count`] the text was made from:
    /// anything typed since stays modified, since it is not in the file.
    SaveText { buffer: BufferId, path: PathBuf, text: String, at: u64 },
    /// Show a pixel-space page on the live buffer instead of its text, or —
    /// with `None` — go back to drawing the text.
    ///
    /// The whole of the scene integration, and there is only one verb because a
    /// scene is described in one form and swapped in whole: the alternative —
    /// mutate this node, now this one — is the API that makes every caller hold
    /// ids it has to keep in step with the document.
    ///
    /// Installing one claims the buffer read-only and clearing one gives the
    /// claim back; see [`Buffer::set_scene`], which is where that is spelled and
    /// why. No buffer is named because the live one is meant: `scene-set` is
    /// `(current-buffer)`-shaped in Lisp, and a command that could aim at a
    /// parked buffer would be the only one here that can.
    ///
    /// Deliberately *not* [`EditorCommand::mutates_document`]. Nothing about the
    /// text changes, and if it were, a buffer already showing a scene — and
    /// therefore already read-only — could never be handed a new one or have
    /// this one taken away.
    SetScene(Option<zemacs_gui::Scene>),
    /// The same for a buffer named by id, live or not — the exception to the
    /// paragraph above, for a page whose content *arrives*: `leetcode-mode`'s
    /// test results land seconds after the key that asked, while you type in the
    /// code beside them. Going through the live buffer would move the focus to
    /// the page and back, which drops you out of Insert and can send a keystroke
    /// to the page. `top` starts the new page at its beginning, for a page that
    /// is a different document rather than the same one again.
    SetSceneIn {
        buffer: BufferId,
        scene: Option<zemacs_gui::Scene>,
        top: bool,
    },
    /// Scroll the live buffer's scene to this many pixels from the top. Written
    /// raw, as a swap writes it: the draw clamps it against the laid-out height
    /// before the frame is painted, because only the renderer can measure one.
    SceneScroll(i32),
    /// What to draw behind the text, or nothing: the setting `backdrop` follows it.
    BackdropPaint(Option<std::sync::Arc<zemacs_paint::Paint>>),
    /// Something the reader does to the live buffer's page: choose an item, type in
    /// its field.
    SceneEdit(crate::scene::SceneEdit),
    /// Rows for the lists of pages, under a number of Lisp's. The pages already up
    /// that show the table before it are given this one.
    SceneTable(i64, std::sync::Arc<zemacs_gui::Rows>),
    /// Something for a film to do: the live buffer's own, or the one on this
    /// overlay. Core carries it out, and the app's player follows what core then
    /// says.
    Video(Option<OverlayId>, VideoEdit),

    /// Put a prompt up whose answer goes **back to Lisp**, as
    /// `(%prompt-reply ID ANSWER)` through [`EditorCommand::CallLisp`]. `id`
    /// names the continuation parked in the image's table; `completing` says
    /// whether to draw a candidate box, which the renderer asks
    /// [`PromptKind::completes`] and which cannot be inferred from the items
    /// because they arrive afterwards, one [`EditorCommand::PromptItem`] each.
    ///
    /// This is `read-string` and `completing-read`. It is a *continuation* and
    /// not a blocking read for the reason in `docs/threading.org`: the Lisp
    /// thread must never wait on the user, or a prompt would freeze the image
    /// the way a slow elisp function freezes Emacs.
    ReadFromMinibuffer {
        id: u64,
        label: String,
        completing: bool,
        /// Send the highlighted candidate back as `%prompt-preview` every time
        /// the selection moves — consult's live preview, with the *meaning* of
        /// it left in the image. See [`PromptKind::Lisp`].
        previewing: bool,
    },
    /// Append one candidate to the open Lisp prompt. Ignored for any other
    /// prompt — the file and grep pickers get their candidates from the app,
    /// and a stray item from a continuation that has already been cancelled
    /// must not land in somebody else's list.
    PromptItem(String),
    /// The same, for a whole list at once: one candidate per line.
    ///
    /// [`EditorCommand::PromptItem`] is one lock and one crossing of the shim
    /// *per candidate*, which `shim.c` says outright is fine for the few hundred
    /// a command offers and wants a different route for a list long enough to
    /// feel. A project's file list is that list — tens of thousands of paths —
    /// and this is that route: `completing-read` sends its candidates in one
    /// string, whatever the length.
    ///
    /// Newline-separated because the write envelope carries one string and a
    /// candidate is a row in a one-line-per-row popup, so it has nowhere to put
    /// a newline of its own.
    // ponytail: a candidate containing a newline splits into two. Nothing in the
    // tree produces one; the upgrade is a separator the payload cannot hold,
    // which means not a C string.
    PromptItems(String),
    /// Replace what has been typed into the open prompt, and re-rank against it.
    ///
    /// The seeding half of the gap `docs/boundary.org` recorded as *"Seed a
    /// prompt with text or candidates core owns"*. `project-open` wants the file
    /// picker to start at an expanded `~/` so the app's absolute completions
    /// match; `dired-rename` wants the name being renamed. Neither could be said
    /// from Lisp, so both were Rust that only existed to set one field.
    SetPromptText(String),
    /// Retitle the open prompt. The other half: a picker that Lisp filled owes
    /// the reader a label naming what it filled it with.
    SetPromptLabel(String),
    /// Fill the open prompt from a list **the app owns** — `"SOURCE ARGUMENT"`,
    /// split at the first space.
    ///
    /// The candidates never enter the image, which is the whole point. A
    /// project's files come off a cached tree walk that has to answer between
    /// two keystrokes; handing them to Lisp so Lisp could hand them back would
    /// be two crossings of a list that exists precisely because walking it is
    /// too slow to do twice. So Lisp owns the verb, the label and what accepting
    /// one means, and says *which* list it wants by name.
    ///
    /// See [`EditorCommand::needs_app`]: the sources are the app's, as
    /// [`EditorCommand::Dired`] and [`EditorCommand::Git`] are.
    PromptSource(String),

    /// Append one `"KEY LABEL"` row to the which-key panel, or — with `None` —
    /// empty it. Rows arrive one at a time for the same reason
    /// [`EditorCommand::PromptItem`]'s do: the write envelope carries a single
    /// string, and a list is many.
    ///
    /// Deliberately *not* a prompt and deliberately not an overlay. A prompt
    /// eats the next keystroke and which-key's whole job is to help you aim one;
    /// an overlay anchors to a range of buffer text and moves with it, and a
    /// panel describing the keyboard is not about the document at all.
    WhichKey(Option<String>),

    /// What files with these names, or endings, are drawn as: a row of dired's
    /// table, for the pickers. See `file_kind.rs`.
    FileKind { names: Vec<String>, kind: crate::FileKind },

    /// Declare a transient, or change the one that is open. See `transient.rs`.
    Transient(crate::TransientEdit),

    /// Append one segment to the modeline's format, or — with `None` — empty
    /// both sides of it.
    ///
    /// [`EditorCommand::WhichKey`]'s shape, for its reason: the write envelope
    /// carries one string, a format is many, and clearing has to be sayable so a
    /// config can build a strip rather than append to the shipped one.
    ///
    /// The difference from which-key is what happens next. A which-key row is
    /// text that gets drawn; this is a *template* that gets expanded per pane per
    /// frame, so the image speaks once and pays nothing per frame. See
    /// [`modeline`](crate::modeline) for the codes and for why it is not a
    /// callback.
    Modeline(Option<(bool, modeline::Spec)>),
    /// What a buffer's page has to say on its modeline under one name, or nothing any
    /// more. See [`modeline::Fact`].
    Fact { buffer: BufferId, key: String, fact: Option<modeline::Fact> },

    /// corfu: the in-buffer completion popup, which is which-key's sibling and
    /// is filled the same way — see [`CompletionEdit`] and [`Completion`].
    Completion(CompletionEdit),

    /// Hand the **next keystroke** to the image, as `(FUNCTION "a")`, instead of
    /// to the editor. `None` stops wanting it. The key is spelled the way
    /// [`Key::token`] spells one, so `<esc>` arrives as `"<esc>"` and what counts
    /// as a label is entirely the image's opinion.
    ///
    /// avy, and the fourth answer to "a label drawn over the frame". The other
    /// three all draw *in core* — [`Editor::ace`]'s window letters,
    /// [`EditorCommand::WhichKey`]'s panel, [`Completion`]'s popup — and this one
    /// draws nothing at all, because avy's labels are `display` overlays and the
    /// image has owned those since overlays landed. What is left over is the one
    /// fact the image cannot have for itself: *the next keystroke, whatever it
    /// is.* So that is the whole of what crosses.
    ///
    /// **Not a prompt**, which is which-key's and corfu's objection and is
    /// sharpest here: a prompt opens a minibuffer and owns the keyboard, and
    /// avy's entire gesture is one key pressed against the *document*.
    ///
    /// **Not `ace`**, though it is the closest relative and was tried first:
    /// `ace` resolves the label itself, into a [`WindowId`] core owns. A jump
    /// target is a buffer offset hung off an overlay, which lives in the image —
    /// so core resolving it means core keeping a second copy of a label table
    /// Lisp already has, and the two disagreeing is exactly the half-cleared
    /// screenful of labels this feature must never leave behind.
    ///
    /// **Not a Lisp-only transient keymap**, which was the laziest candidate and
    /// is wrong on the case that matters: a keymap catches the keys that are *in*
    /// it, so a key that is not a label falls through and edits the buffer with
    /// the labels still up. "Anything else cancels" is not expressible as a
    /// keymap; it is expressible as three lines here.
    ///
    /// A function *name* rather than a bool, which costs the same one field and
    /// keeps the word "avy" out of core — core is not the layer that knows what a
    /// label means, and this is the second caller's door as well as the first's.
    GrabKey(Option<String>),

    /// Put up, replace or — with `None` — take down the [`Notice`].
    ///
    /// Replaced whole rather than appended to, unlike which-key's rows: the
    /// caller is a stream that resends its growing answer, and a replace is one
    /// command per update with no half-filled frame between a clear and the
    /// last row arriving.
    Notice(Option<Notice>),

    // --- end of the lisp-api block -------------------------------------------

    /// Start listening for control clients on `~/.zemacs.d/server/NAME.sock`,
    /// or with `None` stop. The app's, because a socket is IO and core has none;
    /// see `crates/app/src/control.rs`.
    Server(Option<String>),
    /// The answer to a control client's `eval_value`, from the image back to the
    /// connection waiting on it. `token` is the one the app handed the form, so
    /// the image never sees a client or a request id; token 0 is the probe that
    /// says the init file has finished loading.
    ControlReply { token: u64, text: String, error: bool },
}

/// One change to the in-buffer completion popup.
///
/// Two verbs rather than four, and the split is between *where the popup is*
/// and *what is in it*, because those two facts change at different rates: the
/// candidate list is fetched once per word and the selection moves once per
/// `C-n`. Folding them together would mean resending the whole list — one
/// command per candidate, since the write envelope carries a single string — on
/// every press of the key whose entire job is to be cheap.
#[derive(Clone, Debug, PartialEq)]
pub enum CompletionEdit {
    /// Put the popup under the text starting at the first field with the
    /// second's row highlighted, or — with `None` — take it down.
    ///
    /// The rows survive a re-`Show` *at the same anchor* and are dropped when
    /// the anchor moves, because a row list is a claim about the word starting
    /// there. So moving the selection is one command, and starting a new
    /// completion cannot inherit the last one's candidates even if the caller
    /// forgets to clear them.
    Show(Option<(usize, usize)>),
    /// Append one candidate, or — with `None` — empty the list without taking
    /// the popup down. Exactly [`EditorCommand::WhichKey`]'s idiom, and for
    /// exactly its reason: one string per call is what the envelope carries.
    ///
    /// A row is tab-separated into *kind glyph*, *label* and *detail*, and a row
    /// with no tabs in it is all label — so a caller that knows nothing about
    /// the columns still draws correctly. The split is here rather than in the
    /// image because the columns have to be *aligned*, which means measuring
    /// cells, which is the renderer's side of the boundary.
    Row(Option<String>),
    /// Append one line of documentation for the *selected* candidate, or — with
    /// `None` — empty it. Resent whenever the selection moves, which is the one
    /// place this differs from [`CompletionEdit::Row`]: a doc is a fact about
    /// one candidate rather than about the list, and there is no anchor to hang
    /// its lifetime on.
    Doc(Option<String>),
}

impl EditorCommand {
    /// True for anything that changes the text, or that is only a prelude to
    /// changing it. Used to keep generated buffers read-only.
    ///
    /// `SetMode(Insert)` counts: letting you into Insert on a buffer that
    /// refuses every keystroke afterwards is a worse experience than refusing
    /// the mode change itself.
    pub fn mutates_document(&self) -> bool {
        matches!(
            self,
            EditorCommand::InsertChar(_)
                | EditorCommand::InsertText(_)
                | EditorCommand::InsertNewline
                | EditorCommand::DeleteBackward
                | EditorCommand::DeleteForward
                | EditorCommand::DeleteRange(..)
                | EditorCommand::InsertAt(..)
                | EditorCommand::ReplaceBefore { .. }
                | EditorCommand::Paste { .. }
                | EditorCommand::Undo
                | EditorCommand::Redo
                | EditorCommand::Checkpoint
                | EditorCommand::SetMode(Mode::Insert)
        )
    }

    /// True for the commands `Editor::apply` cannot carry out alone — they need
    /// the filesystem, a subprocess, the Lisp image, or an OS window, all of
    /// which live in the app layer.
    ///
    /// This is the line the Lisp bridge splits on: everything else a primitive
    /// applies on the spot, so a read that follows a write sees it. These land
    /// on the next turn of the main loop instead, which is why
    /// `(find-file "x")` immediately followed by `(buffer-name)` still reports
    /// the old buffer. Making them synchronous would mean blocking Lisp on the
    /// UI thread, and that trade is the whole reason zemacs is not elisp.
    pub fn needs_app(&self) -> bool {
        matches!(
            self,
            EditorCommand::OpenFile(_)
                | EditorCommand::SaveFile(_)
                | EditorCommand::SaveText { .. }
                | EditorCommand::RevertBuffer
                // Whatever it wraps was guarded by a layer that only the app
                // has — the filesystem, or git.
                | EditorCommand::Confirmed(_)
                | EditorCommand::Git(_)
                | EditorCommand::Dired(_)
                | EditorCommand::OpenAt(_)
                | EditorCommand::Project(_)
                // The list is the app's — a cached tree walk core has no crate
                // for. See [`EditorCommand::PromptSource`].
                | EditorCommand::PromptSource(_)
                | EditorCommand::ListFonts
                | EditorCommand::ClipboardImage
                | EditorCommand::Term(_)
                | EditorCommand::TermKey(_)
                | EditorCommand::CallLisp(_)
                | EditorCommand::CloseFrame
                | EditorCommand::Restart
                | EditorCommand::Server(_)
                | EditorCommand::ControlReply { .. }
        )
    }
}

//! zemacs-lisp — the embedded Common Lisp image.
//!
//! zemacs is "a Common Lisp machine that edits text": ECL is the extension and
//! configuration language, the way elisp is for Emacs. The image is *not* a
//! scripting sidecar — `init.lisp` is the config file, and any function defined
//! there can be named by a keybinding or a dashboard item.
//!
//! ECL brings its own conservative GC and wants a thread it can register, so it
//! gets a dedicated one, and the editor can call back into the image
//! (`CallLisp`, `M-x`-style eval) without ever running Lisp on the UI thread.
//!
//! # Reading and writing editor state
//!
//! The image shares the [`Editor`] with the main thread through a mutex, and a
//! primitive takes that lock for the duration of *one primitive* — long enough
//! to read a slice or apply an edit, never longer.
//!
//! **Lisp is deliberately not synchronous with the command loop**, which is the
//! single biggest thing wrong with elisp: there, a slow function freezes
//! redisplay and input until it returns. Here nothing waits on a Lisp form.
//! Input keeps being handled and frames keep being drawn while it runs, because
//! the only thing it ever holds is a lock nobody keeps across a redraw. A
//! runaway `(loop)` in your config costs you that one command, not the editor.
//!
//! What that buys costs one guarantee: a Lisp function is **not atomic** with
//! respect to the user. Two primitives can have a keystroke land between them.
//! That is the right default — a command that reads point, thinks, and inserts
//! is doing what you meant — and where a sequence genuinely must not be
//! interleaved, the fix is to make it *one* primitive rather than to hold a
//! lock across arbitrary Lisp: `replace-region` is that, and is why it exists
//! next to `delete-region` and `insert`.
//!
//! The exception is the handful of commands that need the app layer rather than
//! the core: opening a file, git, dired, closing an OS window. Those cannot run
//! on this thread, so they go down a channel and land on the next turn of the
//! main loop — see [`EditorCommand::needs_app`].
//!
//! The Lisp-facing ABI lives in `shim.c` rather than in `extern "C"` blocks
//! here: ECL's API is largely macros (`ECL_NIL`, `cl_object` tagging), which
//! don't survive translation to Rust declarations.
//!
//! The editor handle and the channel sender live in a process-wide static
//! because ECL's C-function ABI carries no user-data pointer. **Process-wide,
//! and not a thread-local**, so that a primitive means the same thing on every
//! thread in the image: ECL has threads of its own
//! (`mp:process-run-function`), a config that starts one is entitled to call
//! `message` from it, and with the host installed on one thread only that call
//! would reach nothing at all — no error, no message, and no way to find out.
//! Silence is the worst failure a primitive can have.
//!
//! What it costs is nothing new: the lock is per primitive, exactly as it is
//! for the Lisp thread, so a form running on a worker thread is interleaved
//! with the editor in precisely the way [`Lisp`]'s own forms already are. The
//! rule stays what `docs/threading.org` says — when a sequence must be
//! all-or-nothing, make it one primitive.
//!
//! The Lisp-facing reference — every primitive, reader and helper, the recipes,
//! and the list of what is deliberately out of reach — lives in `docs/` at the
//! repository root.

// A scene arrives from the image as printed source, the way every other
// structure does, so reading one is this crate's job rather than the GUI
// crate's — `crates/gui` has no idea Lisp exists and is not about to learn.
pub mod graphics;
pub mod scene;

use std::ffi::{c_char, c_double, c_int, c_long, CStr, CString};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread::{self, JoinHandle};

use crossbeam_channel::Sender;
use zemacs_core::{
    Align, BufferId, CompletionEdit, Editor, EditorCommand, Hide, HlKind, Image, ImageId, ImagePlace, Intangible, OverlayEdit,
    OverlayId, Panel, Shared, VideoEdit,
};
use zemacs_core::scene::SceneEdit;

extern "C" {
    fn zemacs_boot();
    fn zemacs_load_init(path: *const c_char);
    fn zemacs_eval(src: *const c_char);
}

/// What a primitive has to work with. Both halves are `Sync`, which is what
/// lets one static serve every thread in the image.
struct Host {
    editor: Shared,
    /// For the few commands only the app layer can carry out.
    tx: Sender<EditorCommand>,
}

/// Installed once, by [`spawn`], and read from whichever thread a primitive
/// happens to be called on — the boot thread, or one ECL made itself.
static HOST: OnceLock<Host> = OnceLock::new();

/// How deep the running Lisp command is inside undo groups — nonzero while it
/// is collecting several edits into one undo step.
///
/// Every primitive that writes takes a checkpoint for itself, which is right
/// for a command that edits once and wrong for the several that do not: ticking
/// a checkbox rewrites the box and then every statistics cookie above it, and
/// demoting a subtree rewrites a headline per line — so `u` walked back out of
/// them one `replace-region` at a time. The group takes the one checkpoint at
/// its start and the writers inside it take none.
///
/// A depth and not a flag, because the groups nest in practice: `M-RET' under a
/// checkbox opens a line and then recounts every cookie above it, and the
/// recount is itself a group because it is also reached on its own. A flag would
/// have the inner one switch checkpoints back *on* while the outer was still
/// open.
static UNDO_GROUP: AtomicUsize = AtomicUsize::new(0);

/// True when the checkpoint has already been taken for this group of edits.
fn grouped() -> bool {
    UNDO_GROUP.load(Ordering::Relaxed) > 0
}

/// Run `f` with the editor locked, to *write* to it.
///
/// This is the one to reach for: it tells the draw loop three things, and they
/// are the only signs it gets that the image changed anything, because the Lisp
/// thread raises no window event. [`zemacs_core::lisp_wrote`] holds the frame
/// until the form is done, [`Editor::touch`] makes the next one be drawn, and
/// [`zemacs_core::wake_quietly`] brings the parked loop round to draw it. A primitive
/// that only looks can use [`read_editor`] and say none of them. Which of the
/// two a primitive is, the compiler checks: a reader is handed `&Editor`, so it
/// cannot be a writer that forgot.
///
/// A poisoned lock is stepped over rather than propagated: the main thread
/// having panicked mid-edit is bad, but it is not a reason for every subsequent
/// keystroke to panic too. `None` before [`spawn`] has installed the host.
fn with_editor<T>(f: impl FnOnce(&mut Editor) -> T) -> Option<T> {
    let host = HOST.get()?;
    zemacs_core::lisp_wrote();
    let out = {
        let mut guard = host.editor.lock().unwrap_or_else(|e| e.into_inner());
        // Whether or not `f` turns out to change something: a frame too many is
        // the cheap mistake. See [`Editor::generation`].
        guard.touch();
        guard.by_program = true;
        let out = f(&mut guard);
        guard.by_program = false;
        out
    };
    // Outside the lock: waking while still holding the guard would only have
    // the main thread wake up and block on us. Quietly, since the `touch` above
    // has asked for the frame, and asking twice is a second one when the loop
    // was quick enough to draw in between.
    zemacs_core::wake_quietly();
    Some(out)
}

/// Run `f` with the editor locked, to look at it and nothing else.
///
/// It neither touches nor wakes, and that is worth a second function. A
/// keystroke's hooks ask some forty questions and most of them write nothing
/// afterwards; when every question asked for a frame too, moving through an org
/// file drew most of its frames twice and threw the second one away, and an idle
/// loop came round once for each.
fn read_editor<T>(f: impl FnOnce(&Editor) -> T) -> Option<T> {
    let host = HOST.get()?;
    let guard = host.editor.lock().unwrap_or_else(|e| e.into_inner());
    Some(f(&guard))
}

/// Pure commands are applied on the spot, so a read that follows one sees it.
/// The rest need the app layer and land on the next turn of the main loop.
fn emit(cmd: EditorCommand) {
    if cmd.needs_app() {
        // The rest of what `with_editor` does for a command applied here: the
        // app performs this one on the loop's next turn, and the frame waits for
        // the form that asked. See [`zemacs_core::frame_held`].
        zemacs_core::lisp_wrote();
        if let Some(host) = HOST.get() {
            let _ = host.tx.send(cmd);
            // The app drains this channel from the main loop, which has to be
            // awake to do it. Same reason as `with_editor`.
            zemacs_core::wake();
        }
        return;
    }
    with_editor(|ed| ed.apply(cmd));
}

/// Answer a query as Lisp source for the shim to READ — see
/// [`zemacs_core::query`] for why it is source rather than a tagged value.
/// `"nil"` covers every failure, so a query can never panic a Lisp form.
fn ask(name: &str, a: i64, b: i64) -> String {
    if let Some(answer) = ask_here(name) {
        return answer;
    }
    read_editor(|ed| zemacs_core::query::query(ed, name, a, b)).unwrap_or_else(|| "nil".into())
}

/// A [`zemacs_syntax::Document`] as the image reads one. `ITEMS` is in the order of
/// the text, each one a keyword and what goes with it:
///
/// ```text
/// (:setting BEG END KEY VALUE)
/// (:comment BEG END)
/// (:drawer BEG END NAME)
/// (:heading BEG END LEVEL NUMBER)
/// (:equation BEG END COUNTER)
/// (:block BEG END NAME ARGS OPAQUE TITLED TAIL CAPTION REST NUMBER)
/// (:figure BEG END LINK PATH WIDTH CAPTION REST NUMBER)
/// (:table BEG END CAPTION REST NUMBER)
/// ```
///
/// `BEG END` of a block is its `#+begin_` line; `TAIL`, `LINK` and each of `REST`
/// are `(BEG END)`, and `CAPTION` is `(BEG END TEXT-BEG)`. A label is
/// `(NAME KIND NUMBER AT TEXT)`, and a mention `(BEG END KIND NAME)`.
fn org_document(doc: &zemacs_syntax::Document) -> String {
    use zemacs_syntax::{About, Item};
    let string = zemacs_core::query::lisp_string;
    let maybe = |s: &Option<String>| s.as_deref().map_or("nil".into(), string);
    let lines = |l: &(usize, usize)| format!("({} {})", l.0, l.1);
    let flag = |on: bool| if on { "t" } else { "nil" };
    let about = |a: &About| {
        let caption = a.caption.map_or("nil".into(), |((b, e), text)| format!("({b} {e} {text})"));
        let rest: Vec<String> = a.rest.iter().map(lines).collect();
        format!("{caption} ({}) {}", rest.join(" "), maybe(&a.number))
    };
    let item = |item: &Item| match item {
        Item::Setting { at, key, value } => format!("(:setting {} {} {} {})", at.0, at.1, string(key), string(value)),
        Item::Comment { at } => format!("(:comment {} {})", at.0, at.1),
        Item::Drawer { at, name } => format!("(:drawer {} {} {})", at.0, at.1, string(name)),
        Item::Heading { at, level, number } => format!("(:heading {} {} {level} {})", at.0, at.1, maybe(number)),
        Item::Equation { at, counter } => format!("(:equation {} {} {counter})", at.0, at.1),
        Item::Block(b) => format!(
            "(:block {} {} {} {} {} {} {} {})",
            b.head.0,
            b.head.1,
            string(&b.name),
            string(&b.args),
            flag(b.opaque),
            flag(b.titled),
            b.tail.as_ref().map_or("nil".into(), lines),
            about(&b.about),
        ),
        Item::Figure { at, link, path, width, about: a } => {
            format!("(:figure {} {} {} {} {} {})", at.0, at.1, lines(link), string(path), maybe(width), about(a))
        }
        Item::Table { at, about: a } => format!("(:table {} {} {})", at.0, at.1, about(a)),
    };
    let items: Vec<String> = doc.items.iter().map(item).collect();
    let labels: Vec<String> = doc
        .labels
        .iter()
        .map(|l| format!("({} {} {} {} {})", string(&l.name), string(&l.kind), maybe(&l.number), l.at, string(&l.text)))
        .collect();
    let mentions: Vec<String> =
        doc.mentions.iter().map(|m| format!("({} {} {} {})", m.at.0, m.at.1, string(m.kind), string(&m.name))).collect();
    format!("(({}) ({}) ({}))", items.join("\n"), labels.join("\n"), mentions.join("\n"))
}

/// The readers core cannot answer, because answering them needs a crate that
/// depends *on* core.
///
/// Both live in `zemacs-syntax`, which is downstream of `zemacs-core`, so
/// neither arm can go in `query.rs` without a dependency cycle. They answer in
/// the same shape as everything there and are spelled like every other reader
/// from Lisp; only the file they live in differs.
///
/// The buffer text is copied under the lock and scanned outside it: each scan is
/// a pass over the whole buffer, and no keystroke should wait behind one.
fn ask_here(name: &str) -> Option<String> {
    match name {
        // Whether the binary this process was started from has been replaced
        // since — a `cargo build` or `scripts/install.sh` — which is what
        // `load-new-build` asks before restarting into it. By modification time
        // against the one noted at boot: the path is the same, the file is not.
        "new-build-p" => {
            let now = std::env::current_exe().ok().and_then(|p| p.metadata().ok()?.modified().ok());
            Some(match (now, BOOT_EXE_STAMP.get().copied().flatten()) {
                (Some(now), Some(then)) if now != then => "t".into(),
                _ => "nil".into(),
            })
        }
        "latex-fragments" => {
            let text = read_editor(|ed| ed.buffer.text.to_string())?;
            let rows: Vec<String> = zemacs_syntax::latex_fragments(&text)
                .iter()
                .map(|f| format!("({} {} {})", f.start, f.end, if f.display { "t" } else { "nil" }))
                .collect();
            Some(format!("({})", rows.join(" ")))
        }
        // What the live org buffer is made of, and what in it can be referred to:
        // `(ITEMS LABELS MENTIONS)`. See [`org_document`].
        "org-parse" => {
            let text = read_editor(|ed| ed.buffer.text.to_string())?;
            Some(org_document(&zemacs_syntax::org_document(&text)))
        }
        // Structural folding: the tree-sitter parse the buffer is already
        // coloured by, asked a different question. The *language* comes from the
        // buffer rather than from the caller, so a config never has to know which
        // grammar its file is — and a buffer with no grammar answers `()`, which
        // is what a plain-text buffer honestly has to say about its structure.
        "fold-ranges" => {
            let (lang, text) =
                read_editor(|ed| (ed.buffer.language.clone(), ed.buffer.text.to_string()))?;
            let rows: Vec<String> = match lang {
                Some(lang) => zemacs_syntax::fold_ranges(&lang, &text)
                    .iter()
                    .map(|(a, b)| format!("({a} {b})"))
                    .collect(),
                // No grammar, so nothing structural to say. `()` rather than a
                // failure: a plain-text buffer is a buffer with no folds in it,
                // not a buffer the question is invalid for.
                None => Vec::new(),
            };
            Some(format!("({})", rows.join(" ")))
        }
        // The projects visited before, newest first — what `project-switch'
        // offers. A *reader* and not a `prompt-source` like the file and
        // directory lists beside it, and the difference is length: this is a few
        // dozen paths off a persisted list, so it can cross the shim as a Lisp
        // list and the picker over it is an ordinary `completing-read`. That
        // buys the thing the source verb cannot — Lisp can see the list is
        // *empty* and hand over to `project-open` instead of opening a picker
        // onto nothing.
        "project-recent" => {
            let rows: Vec<String> = zemacs_project::recent()
                .iter()
                .map(|p| zemacs_core::query::lisp_string(&p.to_string_lossy()))
                .collect();
            Some(format!("({})", rows.join(" ")))
        }
        // What a git prompt completes over: every ref for a revision (`b b`,
        // `m m`, `r e`), the local branches alone for a branch (`b k`). The
        // repository is the one behind the nearest file — asked from the
        // status buffer, which has no file, that is the buffer `magit-status`
        // was pressed in, exactly as `Magit::locate` finds it — and no
        // repository answers `()`: the prompt then completes over nothing and
        // takes what was typed, which is what it did before this reader.
        //
        // git is run outside the lock: the path is copied under it and the
        // subprocess spawned after, so a slow filesystem costs the Lisp thread
        // and not the keystroke behind it.
        "git-refs" | "git-branches" => {
            let names: Vec<String> = repo_here()
                .and_then(|repo| match name {
                    "git-refs" => zemacs_git::refs(&repo).ok(),
                    _ => zemacs_git::branches(&repo)
                        .ok()
                        .map(|bs| bs.into_iter().map(|b| b.name).collect()),
                })
                .unwrap_or_default();
            let rows: Vec<String> = names
                .iter()
                .map(|n| zemacs_core::query::lisp_string(n))
                .collect();
            Some(format!("({})", rows.join(" ")))
        }
        _ => None,
    }
}

/// The repository a git question is about: the one this magit page shows, or
/// the one the nearest file is in.
fn repo_here() -> Option<PathBuf> {
    let (page, near) = read_editor(|ed| {
        (ed.buffer.sections.as_ref().map(|s| s.root.clone()), ed.nearest_path())
    })?;
    page.or_else(|| zemacs_git::repo_root(&near.or_else(|| std::env::current_dir().ok())?))
}

/// `(%git ARGS)`: what a git command prints, or `NIL` when it fails or there is
/// no repository. ARGS is one string with a unit separator between arguments.
///
/// For *questions*: where a branch is pushed to, whether anything is staged. It
/// blocks the Lisp thread for as long as git takes, which for these is a few
/// milliseconds, and it goes past the funnel that asks before work is lost, so
/// anything that changes a repository goes through `(magit "run")` instead. That
/// is checked here: a command the funnel would stop is refused.
#[no_mangle]
pub extern "C" fn rs_git(args: *const c_char) -> *mut c_char {
    let args = unsafe { str_or_empty(args) };
    let argv: Vec<String> = args.split('\u{1f}').map(str::to_string).collect();
    let answer = repo_here()
        .filter(|repo| zemacs_git::danger::question(repo, &argv).is_none())
        .and_then(|repo| zemacs_git::git(&repo, &argv).ok())
        .and_then(|out| CString::new(String::from_utf8_lossy(&out).replace('\0', "\n")).ok());
    answer.map_or(std::ptr::null_mut(), CString::into_raw)
}

/// Owned copy of a shim string. `NULL` means the Lisp argument was `NIL`.
unsafe fn opt_str(p: *const c_char) -> Option<String> {
    (!p.is_null()).then(|| CStr::from_ptr(p).to_string_lossy().into_owned())
}

unsafe fn str_or_empty(p: *const c_char) -> String {
    opt_str(p).unwrap_or_default()
}

// --- Primitives called from shim.c ---------------------------------------
// One per EditorCommand whose arguments do not fit the `%do` envelope — three
// floats, a handle coming back. The rest go through
// [`command_for`] further down, dispatched on a verb the way `%query` is.
// Argument checking and type coercion already happened on the C side.

#[no_mangle]
pub extern "C" fn rs_set_background(r: c_double, g: c_double, b: c_double) {
    emit(EditorCommand::SetBackground([r as f32, g as f32, b as f32]));
}

#[no_mangle]
pub extern "C" fn rs_set_foreground(r: c_double, g: c_double, b: c_double) {
    emit(EditorCommand::SetForeground([r as f32, g as f32, b as f32]));
}

#[no_mangle]
pub extern "C" fn rs_set_syntax_color(face: *const c_char, r: c_double, g: c_double, b: c_double) {
    let face = unsafe { str_or_empty(face) };
    emit(EditorCommand::SetSyntaxColor(
        face,
        [r as f32, g as f32, b as f32],
    ));
}

/// The other half of a face. `bold`/`italic` arrive as C ints because the shim
/// has already flattened Lisp's generalised booleans — anything non-`NIL` is
/// true, exactly as `set-line-numbers` treats its argument.
#[no_mangle]
pub extern "C" fn rs_set_face_style(face: *const c_char, bold: c_int, italic: c_int) {
    let face = unsafe { str_or_empty(face) };
    emit(EditorCommand::SetFaceStyle(face, bold != 0, italic != 0));
}

/// Forget every face. `load-theme` sends this before it loads a theme file, so
/// a face the incoming theme does not name falls back to the renderer's own
/// ratio rather than to whatever the outgoing theme happened to say.
#[no_mangle]
pub extern "C" fn rs_reset_faces() {
    emit(EditorCommand::ResetFaces);
}

#[no_mangle]
pub extern "C" fn rs_set_line_numbers(on: c_int) {
    emit(EditorCommand::SetLineNumbers(on != 0));
}

/// Columns to hold the text column to, centred in the pane. 0 is off, and a
/// negative is the same thing said clumsily rather than an error.
#[no_mangle]
pub extern "C" fn rs_set_text_width(n: c_long) {
    emit(EditorCommand::SetTextWidth(n.max(0) as usize));
}

#[no_mangle]
pub extern "C" fn rs_message(text: *const c_char) {
    emit(EditorCommand::Message(unsafe { str_or_empty(text) }));
}

#[no_mangle]
pub extern "C" fn rs_quit() {
    emit(EditorCommand::Quit);
}

#[no_mangle]
pub extern "C" fn rs_dashboard_banner(text: *const c_char) {
    emit(EditorCommand::SetDashboardBanner(unsafe {
        str_or_empty(text)
    }));
}

/// The picture above the banner, by the id `image-file` answered. `0` — which
/// is what that primitive returns when it could not read the file — takes the
/// logo away rather than leaving a dangling id, so `(dashboard-logo
/// (image-file "gone.png"))` degrades to the text banner instead of a blank.
#[no_mangle]
pub extern "C" fn rs_dashboard_logo(id: c_long) {
    emit(EditorCommand::SetDashboardLogo(
        (id > 0).then_some(id as ImageId),
    ));
}

#[no_mangle]
pub extern "C" fn rs_clear_dashboard_items() {
    emit(EditorCommand::ClearDashboardItems);
}

#[no_mangle]
pub extern "C" fn rs_dashboard_item(
    key: *const c_char,
    label: *const c_char,
    action: *const c_char,
    hint: *const c_char,
) {
    // The shim PRINCs the key, so `#\f` and `"f"` arrive identically.
    let key = unsafe { str_or_empty(key) }.chars().next().unwrap_or('?');
    emit(EditorCommand::AddDashboardItem {
        key,
        label: unsafe { str_or_empty(label) },
        action: unsafe { str_or_empty(action) },
        // Empty for "no hint". The shim maps NIL to that rather than letting it
        // PRINC as the three characters "NIL", which would be set flush right
        // as if it were a key sequence.
        hint: unsafe { str_or_empty(hint) },
    });
}

#[no_mangle]
pub extern "C" fn rs_define_key(mode: *const c_char, keys: *const c_char, command: *const c_char) {
    emit(EditorCommand::BindKey {
        mode: unsafe { str_or_empty(mode) },
        keys: unsafe { str_or_empty(keys) },
        command: unsafe { str_or_empty(command) },
    });
}

#[no_mangle]
pub extern "C" fn rs_find_file(path: *const c_char) {
    emit(EditorCommand::OpenFile(PathBuf::from(unsafe {
        str_or_empty(path)
    })));
}

#[no_mangle]
pub extern "C" fn rs_save_file(path: *const c_char) {
    emit(EditorCommand::SaveFile(
        unsafe { opt_str(path) }.map(PathBuf::from),
    ));
}

#[no_mangle]
pub extern "C" fn rs_show_dashboard() {
    emit(EditorCommand::ShowDashboard);
}

#[no_mangle]
pub extern "C" fn rs_insert(text: *const c_char) {
    // Checkpoint first: text a Lisp command inserts is one user-level edit, so
    // a single `u` must take it back out. Without this, undo would jump past it
    // to whenever the user last typed. Unless a group already took it — see
    // [`UNDO_GROUP`].
    if !grouped() {
        emit(EditorCommand::Checkpoint);
    }
    emit(EditorCommand::InsertText(unsafe { str_or_empty(text) }));
}

#[no_mangle]
pub extern "C" fn rs_clear_commands() {
    emit(EditorCommand::ClearCommands);
}

#[no_mangle]
pub extern "C" fn rs_set_line_overflow(mode: *const c_char) {
    emit(EditorCommand::SetLineOverflow(unsafe { str_or_empty(mode) }));
}

#[no_mangle]
pub extern "C" fn rs_set_major_mode(name: *const c_char) {
    emit(EditorCommand::SetMajorMode(unsafe { str_or_empty(name) }));
}

/// The modes whose buffers show no gutter, space-separated in one string. The
/// whole list every time, so setting it twice replaces rather than accumulates
/// — a config reload has to be idempotent.
#[no_mangle]
pub extern "C" fn rs_set_no_gutter_modes(modes: *const c_char) {
    emit(EditorCommand::SetNoGutterModes(unsafe {
        str_or_empty(modes)
    }));
}

#[no_mangle]
pub extern "C" fn rs_set_minor_mode(name: *const c_char, on: c_int) {
    emit(EditorCommand::SetMinorMode(
        unsafe { str_or_empty(name) },
        on != 0,
    ));
}

#[no_mangle]
pub extern "C" fn rs_register_command(name: *const c_char) {
    emit(EditorCommand::RegisterCommand(unsafe { str_or_empty(name) }));
}

// --- reading and writing the buffer ---------------------------------------

/// Answer `name`, as Lisp source. The caller owns the result and must hand it
/// back to [`rs_free_string`] — it is a Rust allocation, so `free(3)` is wrong.
#[no_mangle]
pub extern "C" fn rs_query(name: *const c_char, a: c_long, b: c_long) -> *mut c_char {
    let name = unsafe { str_or_empty(name) };
    let src = ask(&name, a as i64, b as i64);
    // Interior NULs cannot come out of `query`, but a fallback beats a panic
    // across an FFI boundary if that ever stops being true.
    CString::new(src)
        .unwrap_or_else(|_| CString::new("nil").expect("literal has no NUL"))
        .into_raw()
}

/// Answer `name` as the text *itself*, for the readers whose answer is buffer
/// text — see [`zemacs_core::query::query_string`] for which those are and why
/// they are worth a second entry point. Same ownership rule as [`rs_query`]: the
/// result is a Rust allocation and goes back to [`rs_free_string`].
///
/// `NULL` for any name `query_string` does not answer, which the shim turns into
/// `NIL` — the same thing an unknown reader gets from `%query`, so a caller that
/// guessed wrong is told nothing rather than told something wrong.
///
/// [`ask_here`] is deliberately not consulted: every reader living there answers
/// a *list*, and a list is source.
#[no_mangle]
pub extern "C" fn rs_query_string(name: *const c_char, a: c_long, b: c_long) -> *mut c_char {
    let name = unsafe { str_or_empty(name) };
    let text = read_editor(|ed| zemacs_core::query::query_string(ed, &name, a as i64, b as i64))
        .flatten();
    // A NUL in the buffer lands here as `None` and so as NIL, which is what the
    // escaped channel does with one as well — see [`rs_query`].
    match text.and_then(|t| CString::new(t).ok()) {
        Some(s) => s.into_raw(),
        None => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn rs_free_string(p: *mut c_char) {
    if !p.is_null() {
        drop(unsafe { CString::from_raw(p) });
    }
}

/// Highlight a *string* as a language, as `((START END "face") ...)` in char
/// offsets. Rust-owned memory, freed by [`rs_free_string`] like [`rs_query`].
///
/// The reader `%query` could not carry, and the reason is the envelope rather
/// than the question: `%query` takes a name and two integers, and this takes two
/// strings. It is the same *shape* as `latex-fragments` — a fact `zemacs-syntax`
/// knows and `zemacs-core` cannot, answered in Lisp source — and it earns a C
/// entry point for the same reason `image-file` does, that it has an argument
/// the envelope has no room for.
///
/// **It is a pure function and takes no lock at all.** Nothing here reads the
/// editor: the caller hands over text it has already got out of the buffer, so a
/// keystroke never waits behind a parse. That is what makes it affordable to
/// highlight every source block in a document on entry to a mode.
///
/// The interesting use is the one org has: a `#+begin_src python` block inside a
/// buffer whose *own* language is org, which the buffer-wide highlighter cannot
/// colour because there is one language per buffer and no grammar for org at
/// all. Lisp finds the block, hands the body over as `python`, and turns the
/// answer into one `face` overlay per run — and a nested block is highlighted by
/// exactly the grammar that would colour the same text in a file of its own.
///
/// An unknown language answers `nil`, which is also what a parse failure and an
/// unhighlighted run answer, so the caller has one thing to check.
#[no_mangle]
pub extern "C" fn rs_highlight(lang: *const c_char, text: *const c_char) -> *mut c_char {
    let lang = unsafe { str_or_empty(lang) };
    let text = unsafe { str_or_empty(text) };
    let rows: Vec<String> = zemacs_syntax::highlight(&lang, &text)
        .iter()
        .map(|s| format!("({} {} \"{}\")", s.start, s.end, s.kind.name()))
        .collect();
    CString::new(format!("({})", rows.join(" ")))
        .unwrap_or_else(|_| CString::new("nil").expect("literal has no NUL"))
        .into_raw()
}

/// `(%remote-probe START NAMES)`: which of NAMES — newline separated — are in
/// each directory from the remote START up to `/`, as `((DIR NAME) …)` nearest
/// first, `DIR` a tramp name ending in `/`. A string instead is the host's own
/// reason it could not answer; `NIL` is a START that is not remote at all.
///
/// The reader `%query` could not carry, for `rs_highlight`'s reason — two
/// strings — and a primitive rather than a Rust climb because the *names* are
/// policy: they come from `*project-roots*` and `*project-builders*`, so a row
/// pushed onto either from an init counts over ssh exactly as it does here.
/// `zemacs_tramp::probe` is the one round trip; deciding is Lisp's.
///
/// **Blocks the Lisp thread for that round trip**, the way `run-process` does
/// for its child: tens of milliseconds on a warm control socket, and bounded by
/// ssh's connect timeout against a host that is down. The caller remembers the
/// answer, so it is paid once per file.
#[no_mangle]
pub extern "C" fn rs_remote_probe(start: *const c_char, names: *const c_char) -> *mut c_char {
    let start = unsafe { str_or_empty(start) };
    let names: Vec<String> = unsafe { str_or_empty(names) }
        .lines()
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .collect();
    let q = zemacs_core::query::lisp_string;
    let src = match zemacs_tramp::parse(&start) {
        None => "nil".to_string(),
        Some(p) => match zemacs_tramp::probe(&p, &names) {
            Ok(hits) => {
                let rows: Vec<String> = hits
                    .iter()
                    .map(|(dir, name)| {
                        let dir = dir.to_string();
                        let slash = if dir.ends_with('/') { "" } else { "/" };
                        format!("({} {})", q(&format!("{dir}{slash}")), q(name))
                    })
                    .collect();
                format!("({})", rows.join(" "))
            }
            // tramp's own words already name the host and the path.
            Err(e) => q(&e.to_string()),
        },
    };
    CString::new(src)
        .unwrap_or_else(|_| CString::new("nil").expect("literal has no NUL"))
        .into_raw()
}

#[no_mangle]
pub extern "C" fn rs_goto_char(n: c_long) {
    emit(EditorCommand::MoveTo(n.max(0) as usize));
}

/// Open an undo group: take the one checkpoint the edits inside it will share.
///
/// Taken *here* rather than lazily at the first write, so that a group whose
/// body turns out to edit nothing still costs nothing — `Editor::checkpoint`
/// already refuses to push a snapshot identical to the last one.
#[no_mangle]
pub extern "C" fn rs_undo_group_begin() {
    if !grouped() {
        emit(EditorCommand::Checkpoint);
    }
    UNDO_GROUP.fetch_add(1, Ordering::Relaxed);
}

/// Close it. Called from an `unwind-protect`, so an error inside the body
/// cannot leave the image with checkpoints switched off.
#[no_mangle]
pub extern "C" fn rs_undo_group_end() {
    // `saturating_sub`: an `end` without a `begin` — a config calling the
    // primitive by hand rather than through the macro — must not wrap the depth
    // around and switch checkpoints off for the rest of the session.
    let _ = UNDO_GROUP.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |d| {
        Some(d.saturating_sub(1))
    });
}

#[no_mangle]
pub extern "C" fn rs_delete_region(a: c_long, b: c_long) {
    let (start, end) = ordered(a, b);
    if !grouped() {
        emit(EditorCommand::Checkpoint);
    }
    emit(EditorCommand::DeleteRange(start, end));
}

/// Delete and insert as one undo step, with no window for a keystroke to land
/// in between — the atomic primitive the module docs point at. Without it,
/// "wrap the region in `*`" is two commands and a race.
#[no_mangle]
pub extern "C" fn rs_replace_region(a: c_long, b: c_long, text: *const c_char) {
    let text = unsafe { str_or_empty(text) };
    let (start, end) = ordered(a, b);
    with_editor(|ed| {
        if !grouped() {
            ed.apply(EditorCommand::Checkpoint);
        }
        ed.apply(EditorCommand::DeleteRange(start, end));
        // The cursor is set straight rather than through `MoveTo`, because
        // every `apply` ends in the Normal-mode clamp — point may not sit past
        // the last character of a line. A replacement whose range reached the
        // end of the buffer would therefore be pulled back one and insert a
        // character early: `(foo bar) baz` slurped came out `(foo ba baz)r`.
        // Inserting is not a motion, so the clamp has no business in it.
        ed.buffer.cursor = start.min(ed.buffer.len_chars());
        ed.apply(EditorCommand::InsertText(text));
    });
}

#[no_mangle]
pub extern "C" fn rs_replace_buffer_range(
    id: c_long,
    version: c_long,
    start: c_long,
    end: c_long,
    text: *const c_char,
) -> c_int {
    if id <= 0 || version < 0 || start < 0 || end < start || text.is_null() {
        return 0;
    }
    let text = unsafe { str_or_empty(text) };
    with_editor(|ed| {
        ed.replace_buffer_range(id as usize, version as u64, start as usize, end as usize, &text)
    })
    .unwrap_or(false) as c_int
}

/// What the `overlay-put` of a [`zemacs_core::CellLook`]'s property says.
fn cell_edit(verb: &str, arg: &str, n: i64) -> Option<zemacs_core::CellEdit> {
    use zemacs_core::page::{Ink, Shape, Trim};
    use zemacs_core::CellEdit as E;
    let small = n.clamp(0, 255) as u8;
    Some(match verb {
        "overlay-ui" => E::Ui(n.clamp(0, 400) as u16),
        "overlay-ink" => E::Ink(match arg {
            "quiet" => Ink::Quiet,
            "faint" => Ink::Faint,
            _ => Ink::Full,
        }),
        "overlay-shape" => E::Shape(match arg {
            "chip" => Shape::Chip,
            "button" => Shape::Button,
            "graph" => Shape::Graph,
            _ => Shape::None,
        }),
        "overlay-tint" => E::Tint(HlKind::from_name(arg)),
        "overlay-wide" => E::Wide(small),
        "overlay-place" => E::Place(match arg {
            "center" => Some(Align::Center),
            "right" => Some(Align::Right),
            _ => None,
        }),
        "overlay-right" => E::Right(small),
        "overlay-cut" => E::Cut(match arg {
            "front" => Some(Trim::Front),
            "back" => Some(Trim::Back),
            _ => None,
        }),
        "overlay-click" => E::Click((!arg.is_empty()).then(|| arg.into())),
        _ => return None,
    })
}

// --- a page ----------------------------------------------------------------
// `draw-page` hands over a list of rows, and C walks it a cell at a time into
// these. Built here first and drawn at the end, so the editor is locked once,
// for the drawing, however long the list was.

thread_local! {
    static PAGE: std::cell::RefCell<Vec<zemacs_core::PageRow>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[no_mangle]
pub extern "C" fn rs_page_begin() {
    PAGE.with_borrow_mut(Vec::clear);
}

#[no_mangle]
pub extern "C" fn rs_page_row(key: c_long) {
    PAGE.with_borrow_mut(|page| page.push(zemacs_core::PageRow { key: key as i64, ..Default::default() }));
}

/// One property of the row just begun, which makes the page a sheet: see
/// [`zemacs_core::RowLook`], whose fields these are.
#[no_mangle]
pub extern "C" fn rs_page_row_prop(name: *const c_char, text: *const c_char, n: c_long) {
    let name = unsafe { str_or_empty(name) }.to_ascii_lowercase();
    let text = unsafe { str_or_empty(text) };
    let small = u16::try_from(n).unwrap_or(0);
    PAGE.with_borrow_mut(|page| {
        let Some(look) = page.last_mut().map(|row| &mut row.look) else { return };
        match name.as_str() {
            "as" => {
                if let Some(role) = zemacs_core::page_style::RowRole::from_name(&text) {
                    *look = look.as_a(role);
                }
            }
            "tall" => look.tall = small,
            "above" => look.above = small,
            "below" => look.below = small,
            "card" => look.card = u32::try_from(n).unwrap_or(0),
            "part" => look.part = u32::try_from(n).unwrap_or(0),
            "ground" => look.ground = HlKind::from_name(&text),
            "old" => look.numbers.0 = u32::try_from(n).unwrap_or(0),
            "new" => look.numbers.1 = u32::try_from(n).unwrap_or(0),
            "old-digits" => look.digits.0 = small.min(9) as u8,
            "digits" => look.digits.1 = small.min(9) as u8,
            "inset" => look.inset = small.min(60) as u8,
            "wrap" => look.wrap = n != 0,
            "rule" => look.rule = n != 0,
            "head" => look.head = n != 0,
            "tone" => look.tone = HlKind::from_name(&text),
            "skip" => look.skip = n != 0,
            _ => {}
        }
    });
}

#[no_mangle]
pub extern "C" fn rs_page_cell(text: *const c_char) {
    let text = unsafe { str_or_empty(text) };
    PAGE.with_borrow_mut(|page| {
        if let Some(row) = page.last_mut() {
            row.cells.push(zemacs_core::PageCell { text, ..Default::default() });
        }
    });
}

/// One property of the cell just added: `text` when it was a string or a symbol,
/// `n` when it was a number. The names are `overlay-put`'s and so is what each
/// means, because they go through the same arms of [`command_for`]. One nobody
/// knows is left out, as an overlay's own would be.
#[no_mangle]
pub extern "C" fn rs_page_prop(name: *const c_char, text: *const c_char, n: c_long) {
    let name = unsafe { str_or_empty(name) }.to_ascii_lowercase();
    let text = unsafe { str_or_empty(text) };
    PAGE.with_borrow_mut(|page| {
        let Some(cell) = page.last_mut().and_then(|row| row.cells.last_mut()) else {
            return;
        };
        match name.as_str() {
            "face" => cell.face = HlKind::from_name(&text),
            "point" => cell.home = true,
            "as" => {
                if let Some(role) = zemacs_core::page_style::CellRole::from_name(&text) {
                    *cell = std::mem::take(cell).as_a(role);
                }
            }
            "letters" => *cell = std::mem::take(cell).letters(n.clamp(0, 255) as usize),
            // An empty one is nothing on the screen for text that is there, where an
            // overlay's own would be the text again: leaving it out says that here.
            "display" => cell.looks.push(OverlayEdit::Display(0, Some(text))),
            _ => {
                // An icon is drawn over the cells it is given, so one that was
                // given none gets the two that make it square.
                if name == "icon" && cell.text.is_empty() {
                    cell.text = "  ".into();
                }
                if let Some(EditorCommand::Overlay(edit)) =
                    command_for(&format!("overlay-{name}"), text, 0, n as i64)
                {
                    cell.looks.push(edit);
                }
            }
        }
    });
}

/// How many columns `text` takes on screen.
#[no_mangle]
pub extern "C" fn rs_string_width(text: *const c_char) -> c_long {
    zemacs_core::display::str_cells(&unsafe { str_or_empty(text) }) as c_long
}

/// Draw what was built in buffer `id`. `cursor` is 0 to keep it on the row it is
/// on, -1 for the first row, or a key. 0 when it could not be: see
/// [`zemacs_core::Editor::draw_page`].
#[no_mangle]
pub extern "C" fn rs_page_draw(id: c_long, cursor: c_long) -> c_int {
    let rows = PAGE.with_borrow_mut(std::mem::take);
    let cursor = match cursor {
        0 => zemacs_core::PageCursor::Keep,
        key if key > 0 => zemacs_core::PageCursor::On(key as i64),
        _ => zemacs_core::PageCursor::First,
    };
    with_editor(|ed| ed.draw_page(id.max(0) as usize, rows, cursor)).unwrap_or(false) as c_int
}

/// Lay what was built over the text buffer `id` already has: see
/// [`zemacs_core::Editor::dress_page`].
#[no_mangle]
pub extern "C" fn rs_page_dress(id: c_long) -> c_int {
    let rows = PAGE.with_borrow_mut(std::mem::take);
    with_editor(|ed| ed.dress_page(id.max(0) as usize, rows)).unwrap_or(false) as c_int
}

/// Where your init file is, and so your `icons/`.
static INIT_DIR: OnceLock<PathBuf> = OnceLock::new();

/// The face Lisp means by a number, `(face-list)`'s order.
fn face_number(i: i64) -> Option<HlKind> {
    usize::try_from(i).ok().and_then(|i| HlKind::ALL.get(i).copied())
}

/// The file an icon's name stands for: your own `icons/NAME.svg` beside your
/// init file, else the shipped one. A name with a separator in it is a path.
pub fn icon_file(name: &str) -> Option<std::sync::Arc<str>> {
    if name.is_empty() {
        return None;
    }
    if name.contains('/') {
        return Some(name.into());
    }
    // Asked for on every row of every page, and answered from the disk once.
    // Only what was *found* is kept, so an icon added while you are writing a
    // config is there the next time a page is drawn.
    thread_local! {
        static FOUND: std::cell::RefCell<std::collections::HashMap<String, std::sync::Arc<str>>> =
            std::cell::RefCell::default();
    }
    if let Some(path) = FOUND.with_borrow(|found| found.get(name).cloned()) {
        return Some(path);
    }
    let file = format!("icons/{name}.svg");
    let yours = INIT_DIR.get().cloned();
    let shipped = std::env::var_os("ZEMACS_RUNTIME").map(PathBuf::from);
    let path = yours.into_iter().chain(shipped).map(|dir| dir.join(&file)).find(|p| p.is_file())?;
    let path: std::sync::Arc<str> = path.to_string_lossy().into();
    FOUND.with_borrow_mut(|found| found.insert(name.to_string(), path.clone()));
    Some(path)
}

// --- markers ---------------------------------------------------------------
// A marker is not a document change, so these go straight at the editor rather
// than through a command — and `make-marker` has to answer with the handle it
// allocated, which a command could not do.

/// The handle, or 0 — never a live marker — if there is no editor to make one in.
#[no_mangle]
pub extern "C" fn rs_make_marker(pos: c_long, advance: c_int) -> c_long {
    let insertion = match advance {
        0 => zemacs_core::Insertion::Stay,
        _ => zemacs_core::Insertion::Advance,
    };
    with_editor(|ed| ed.make_marker(pos.max(0) as usize, insertion)).unwrap_or(0) as c_long
}

#[no_mangle]
pub extern "C" fn rs_set_marker(id: c_long, pos: c_long) {
    with_editor(|ed| ed.set_marker(id.max(0) as u64, pos.max(0) as usize));
}

#[no_mangle]
pub extern "C" fn rs_delete_marker(id: c_long) {
    with_editor(|ed| ed.delete_marker(id.max(0) as u64));
}

// --- overlays and inline images ------------------------------------------
// Only two primitives, for the only two things in this area that have to answer
// with something: a handle, and an image id. Every *change* to an overlay fits
// the `%do` envelope and is an arm of `command_for` below.

/// The handle, or 0 — never a live overlay — for an empty range, no such buffer
/// or no editor. `buffer` is an id, and 0 the live one.
#[no_mangle]
pub extern "C" fn rs_make_overlay(start: c_long, end: c_long, buffer: c_long) -> c_long {
    let (start, end) = ordered(start, end);
    with_editor(|ed| match buffer {
        0 => ed.make_overlay(start, end),
        id => ed.make_overlay_in(id.max(0) as usize, start, end),
    })
    .unwrap_or(0) as c_long
}

/// Render one LaTeX fragment and remember the pixels; the answer is the id an
/// `image` overlay property takes. 0 means it did not render, and the reason has
/// already gone to the status line.
///
/// Two short locks with the TeX run *between* them, never inside one: a cold
/// render is some 50 ms of shelling out, and holding the editor across that would
/// stop the display. Lisp waits; nothing else does. A page of equations is
/// [`latex_overlay`]'s, which nobody waits for.
///
/// The id is a hash of exactly the inputs that decide the pixels, so previewing
/// the same fragment again is a lookup: no TeX, no upload, and the renderer's
/// texture for it is still there. ponytail: 48 bits of it, see [`latex_id`]. A
/// collision would show the wrong equation and needs about 2^24 distinct
/// fragments in one session to become likely.
#[no_mangle]
pub extern "C" fn rs_latex_preview(source: *const c_char, scale: c_long) -> c_long {
    let source = unsafe { str_or_empty(source) };
    let Some(setting) = read_editor(|ed| latex_setting(ed, scale, String::new(), 0)) else {
        return 0;
    };
    let id = latex_id(&source, &setting);
    if read_editor(|ed| ed.has_image(id)) == Some(true) {
        return id as c_long;
    }

    match zemacs_latex::render(&source, &setting) {
        Ok(preview) => {
            with_editor(|ed| ed.add_image(id, bitmap(preview)));
            id as c_long
        }
        // `{:#}` flattens anyhow's context chain onto one line, which is the
        // shape a status line wants.
        Err(e) => {
            emit(EditorCommand::Message(format!("latex: {e:#}")));
            0
        }
    }
}

/// How a fragment is typeset in this editor. The em is in device pixels, which
/// the renderer parks on the editor, and the colour is the one body text is drawn
/// in: a preview that does not match both reads as a pasted screenshot rather
/// than as part of the line.
///
/// `scale` is a percentage of that em, the unit the whole overlay bridge carries a
/// fraction in — `overlay-scale` and `%image-file` both send hundredths for the
/// same reason, that this boundary is integers and strings. 0 (and anything
/// absurd) means "body size". `width` is in pixels, and 0 for the default.
///
/// Resolved here rather than in Lisp for `%image-file`'s reason as well: the em in
/// *device* pixels is something only the renderer knows, so a fragment sized from
/// `(font-size)` in the image would come out half height on a Retina display. What
/// Lisp gets to say is the ratio — this equation is a heading's, this one is a
/// display fragment — which is policy, and policy is Lisp's.
fn latex_setting(ed: &Editor, scale: i64, preamble: String, width: i32) -> zemacs_latex::Setting {
    let rgb = ed.theme.color(HlKind::Default, ed.settings.foreground);
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let scale = if (10..=400).contains(&scale) { scale } else { 100 };
    let dpi = zemacs_latex::dpi_for_em(ed.font_px * scale as f32 / 100.0);
    zemacs_latex::Setting {
        dpi,
        color: (byte(rgb[0]), byte(rgb[1]), byte(rgb[2])),
        preamble,
        // TeX's points, 72.27 to the inch.
        width: (f64::from(width.max(0)) * 72.27 / f64::from(dpi)) as u32,
    }
}

/// The image a fragment comes out as, by name: 48 bits of the hash of what decides
/// its pixels, since a handle has to survive the trip through Lisp as a fixnum.
fn latex_id(source: &str, setting: &zemacs_latex::Setting) -> ImageId {
    (zemacs_latex::key(source, setting) & 0xFFFF_FFFF_FFFF).max(1)
}

fn bitmap(p: zemacs_latex::Preview) -> Image {
    Image { width: p.width, height: p.height, depth: p.depth, rgba: p.rgba }
}

/// Each buffer's own LaTeX preamble, as `latex-preamble` last gave it.
static PREAMBLES: Mutex<Vec<(BufferId, String)>> = Mutex::new(Vec::new());

/// The thread that typesets what `latex-overlay` asks for.
static LATEX: OnceLock<zemacs_latex::Queue> = OnceLock::new();

/// Typeset `source` into overlay `ov`, without waiting for it.
///
/// What has been typeset before is there at once, off the disk if need be: a
/// file full of equations opens with them drawn, and one that was only looked at
/// goes back up in the same frame. Anything else goes to a thread that puts it
/// on the overlay when it is done, and the overlay keeps the image it had until
/// then, so an equation being typed does not blink. Only a refusal comes back to
/// Lisp, as `(latex-overlay-failed OV WHY)`.
fn latex_overlay(source: String, ov: OverlayId, scale: i64, urgent: bool) {
    let asked = read_editor(|ed| {
        let (buf, start, _) = ed.overlay_place(ov)?;
        let own = PREAMBLES.lock().unwrap_or_else(|e| e.into_inner());
        let own = own.iter().find(|(id, _)| *id == buf.id).map(|(_, p)| p.clone()).unwrap_or_default();
        let setting = latex_setting(ed, scale, own, ed.text_px(buf, start));
        let id = latex_id(&source, &setting);
        let shown = buf.overlays_on(start, start).iter().any(|o| o.id == ov && o.image == Some(id));
        Some((setting, id, shown, ed.has_image(id)))
    });
    let Some((setting, id, shown, known)) = asked.flatten() else {
        return;
    };
    if shown {
        return;
    }
    let cached = if known { None } else { zemacs_latex::cached(&source, &setting) };
    if known || cached.is_some() {
        with_editor(|ed| {
            if let Some(p) = cached {
                ed.add_image(id, bitmap(p));
            }
            hang_equation(ed, ov, id, &source);
        });
        return;
    }
    let queue = LATEX.get_or_init(|| zemacs_latex::Queue::new(latex_done));
    queue.push(zemacs_latex::Job { id: ov, source, setting }, urgent);
}

/// A run's answers, on the LaTeX thread. All of them under one lock, so a page of
/// equations arrives in one frame.
///
/// Not [`with_editor`]: that holds the frame for a Lisp form to finish, and there
/// is no form here.
fn latex_done(finished: zemacs_latex::Finished) {
    let Some(host) = HOST.get() else { return };
    let (mut refused, mut drawn) = (Vec::new(), false);
    {
        let mut ed = host.editor.lock().unwrap_or_else(|e| e.into_inner());
        ed.touch();
        for (job, answer) in finished {
            // Gone while it was being set: the cursor went into it, say.
            if ed.overlay_place(job.id).is_none() {
                continue;
            }
            match answer {
                Ok(p) => {
                    let id = latex_id(&job.source, &job.setting);
                    ed.add_image(id, bitmap(p));
                    hang_equation(&mut ed, job.id, id, &job.source);
                    drawn = true;
                }
                Err(why) => refused.push((job.id, why)),
            }
        }
    }
    zemacs_core::wake_quietly();
    if drawn {
        emit(EditorCommand::CallLisp("(when (fboundp 'latex-overlays-drawn) (latex-overlays-drawn))".into()));
    }
    for (ov, why) in refused {
        let why = zemacs_core::query::lisp_string(&why);
        emit(EditorCommand::CallLisp(format!(
            "(when (fboundp 'latex-overlay-failed) (latex-overlay-failed {ov} {why}))"
        )));
    }
}

/// Put image `id` on overlay `ov`, and see to the lines it is on.
///
/// The rows the other lines of its source were go away with the source, and an
/// equation with a line to itself is in the middle of it, or against the right
/// margin when it ends in a number. Not before there is an image: that would be a
/// `\begin{align}` with nothing under it for as long as the typesetting takes.
fn hang_equation(ed: &mut Editor, ov: OverlayId, id: ImageId, source: &str) {
    let Some((buf, start, end)) = ed.overlay_place(ov) else { return };
    let beside = buf.overlays_on(start, start).iter().any(|o| o.id == ov && o.place != ImagePlace::In);
    let (first, last) = (buf.line_of(start), buf.line_of(end.saturating_sub(1).max(start)));
    let before = buf.slice_string(buf.line_start(first), start);
    let after = buf.slice_string(end, buf.line_end(last).max(end));
    let alone = before.trim().is_empty() && after.trim().chars().all(|c| c.is_ascii_punctuation());
    let align = match zemacs_latex::is_numbered(source) {
        true => Align::Right,
        false => Align::Center,
    };
    ed.apply(EditorCommand::Overlay(OverlayEdit::Image(ov, Some(id))));
    if alone && zemacs_latex::is_display(source) {
        ed.apply(EditorCommand::Overlay(OverlayEdit::Align(ov, Some(align))));
    }
    if beside {
        return;
    }
    if last > first {
        ed.apply(EditorCommand::Overlay(OverlayEdit::Fold(ov, true)));
    }
}

/// Read an image *file* and remember its pixels; the answer is the id an
/// `image` overlay property takes, the same one [`rs_latex_preview`] answers
/// with. 0 means it did not load, and the reason has already gone to the status
/// line.
///
/// The second half of the display path org needed. LaTeX was its only producer,
/// so `[[file:fig-1.svg]]` had nowhere to get an id from; this is that, and
/// nothing more. Note what it deliberately does *not* add: no second image map,
/// no second overlay property, no second lifetime. A figure lands in
/// `Editor::add_image` beside every equation and is pruned by the same pass, so
/// the renderer's texture cache has one story about eviction rather than two.
///
/// `ems` is the widest the figure may be drawn, as **a hundredth of an em** —
/// the percentage the whole overlay bridge carries integers in, and the same
/// trick `overlay-scale` plays for the same reason. 0 means "as authored". It
/// is resolved here rather than in Lisp because the em in *device* pixels is
/// something only the renderer knows, and it parks it on the editor for exactly
/// this: a figure sized from `(font-size)` in the image would come out half
/// width on a Retina display.
///
/// The same shape of id as a LaTeX preview: a hash of exactly the inputs that
/// decide the pixels — the path, the file's length and mtime, and the width it
/// was rendered to. Editing `fig-1.svg` and previewing again therefore renders
/// it afresh, and re-previewing an unchanged buffer is a lookup with no file
/// read at all. ponytail: mtime and length rather than the bytes, so a figure
/// rewritten within the filesystem's timestamp granularity and to exactly the
/// same length keeps its old pixels. Hashing the content would mean reading the
/// file to decide whether to read the file.
///
/// One short lock to read the metrics, the decode *between* the locks, and a
/// short one to store — never the editor held across a rasterise, exactly as
/// the LaTeX primitive does it.
#[no_mangle]
pub extern "C" fn rs_image_file(path: *const c_char, ems: c_long) -> c_long {
    use std::hash::{Hash, Hasher};

    let path = PathBuf::from(unsafe { str_or_empty(path) });
    if path.as_os_str().is_empty() {
        return 0;
    }
    // The em in device pixels, and the ratio between it and the point size Lisp
    // asked for — which *is* the display's scale factor, and is the only place
    // it can be recovered. A vector figure has to be rasterised at it or it
    // comes out at half size next to text that was not.
    let Some((px, scale)) = read_editor(|ed| {
        let nominal = (ed.settings.font_size * ed.settings.look.font_scale as f32 / 100.0).max(1.0);
        (ed.font_px, (ed.font_px / nominal).clamp(0.25, 8.0))
    }) else {
        return 0;
    };
    let max_width = ((px * ems.max(0) as f32) / 100.0).round().max(0.0) as u32;

    // Metadata failures are left to `zemacs_figure::load`, which reports the
    // path; hashing zeroes here just means an unreadable file gets a stable id
    // and fails again the same way.
    let stamp = std::fs::metadata(&path)
        .map(|m| {
            let secs = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            (m.len(), secs)
        })
        .unwrap_or((0, 0));

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (&path, stamp, max_width, scale.to_bits()).hash(&mut hasher);
    let id = (hasher.finish() & 0xFFFF_FFFF_FFFF).max(1);
    if read_editor(|ed| ed.has_image(id)) == Some(true) {
        return id as c_long;
    }

    match zemacs_figure::load(&path, max_width, scale) {
        Ok(fig) => {
            with_editor(|ed| {
                ed.add_image(
                    id,
                    Image {
                        width: fig.width,
                        height: fig.height,
                        // A figure sits *on* the baseline. Only a LaTeX fragment
                        // has a depth, because only a fragment is set inline with
                        // the words around it.
                        depth: 0,
                        rgba: fig.rgba,
                    },
                )
            });
            id as c_long
        }
        Err(e) => {
            emit(EditorCommand::Message(format!("image: {e:#}")));
            0
        }
    }
}

// --- the write half of `%query` -------------------------------------------

/// Turn a verb into a command, the way [`zemacs_core::query`] turns one into an
/// answer.
///
/// ponytail: one primitive for the whole tail of the command set rather than a
/// C function, an `extern`, a `defprim` and an export apiece. What each of these
/// has in common is that Lisp needs no value back and the arguments fit in one
/// optional string and two integers — the same envelope `%query` already lives
/// in. Anything outside it (a marker handle coming back, an f32 triple going
/// out) still gets a primitive of its own, which is why `%make-marker` and
/// `set-background` are not here.
///
/// `None` for a verb this build has never heard of; the caller reports it.
fn command_for(verb: &str, arg: String, a: i64, b: i64) -> Option<EditorCommand> {
    use zemacs_core::frame::{Arrange, Split};
    use zemacs_core::{tabs::TabEdit, TransientEdit};
    let n = a.max(0) as usize;
    // Right and down, or how much wider and taller.
    let way = (a.clamp(-1000, 1000) as i32, b.clamp(-1000, 1000) as i32);
    let side = (way.0.signum(), way.1.signum());
    Some(match verb {
        "undo" => EditorCommand::Undo,
        "redo" => EditorCommand::Redo,
        // Index into `buffer-list`; 0 is the live buffer and means nothing.
        "switch-buffer" => EditorCommand::SwitchBuffer(n),
        // By id rather than by place in the list, which moves as buffers are
        // visited. A restart pins each restored buffer's mode hook to it this way.
        "switch-buffer-id" => EditorCommand::SwitchBufferId(n),

        // Named after the result rather than the divider, as core does: vim and
        // Emacs disagree about what a "horizontal split" is, and nobody
        // disagrees about "right".
        "split-window-right" => EditorCommand::SplitWindow(Split::Columns),
        "split-window-below" => EditorCommand::SplitWindow(Split::Rows),
        "delete-window" => EditorCommand::CloseWindow,
        "float-window" => EditorCommand::ToggleFloat,
        "open-float" => EditorCommand::OpenFloat,
        "window-focus" => EditorCommand::Arrange(Arrange::Focus(side)),
        "window-dock" => EditorCommand::Arrange(Arrange::Dock(side)),
        "window-move" => EditorCommand::Arrange(Arrange::Nudge(way.0, way.1)),
        "window-size" => EditorCommand::Arrange(Arrange::Size(way.0, way.1)),
        "window-full" => EditorCommand::Arrange(Arrange::Full),
        "window-swap" => EditorCommand::Arrange(Arrange::Swap),
        "window-balance" => EditorCommand::Arrange(Arrange::Balance),
        "next-float" => EditorCommand::Arrange(Arrange::NextFloat),
        "tab-go" => EditorCommand::Tabs(TabEdit::Step(a as isize)),
        "tab-move" => EditorCommand::Tabs(TabEdit::Move(a as isize)),
        "tab-close" => EditorCommand::Tabs(TabEdit::Close { buffer: n, asked: false }),
        // `MODE LABEL ICON`: tabs between, as a label has spaces.
        "tab-type" => {
            let mut f = arg.split('\t');
            let mut next = || f.next().unwrap_or("").to_string();
            let (mode, label, icon) = (next(), next(), next());
            EditorCommand::Tabs(TabEdit::Mode { mode, label, icon: icon_file(&icon), passing: a != 0 })
        }
        "other-window" => EditorCommand::FocusNextWindow,
        "select-window" => EditorCommand::FocusWindow(n),
        "new-frame" => EditorCommand::NewFrame,
        // `load-new-build`: hand the session to the binary now on disk.
        "restart" => EditorCommand::Restart,
        "delete-frame" => EditorCommand::CloseFrame,
        "select-frame" => EditorCommand::FocusFrame(n),
        "scroll" => EditorCommand::ScrollLines(a.clamp(i32::MIN as i64, i32::MAX as i64) as i32),

        // Several cursors: the offsets as decimal text, since there may be any
        // number of them, point's first.
        "set-cursors" => EditorCommand::Cursors(zemacs_core::Cursors::Set(
            arg.split_whitespace().filter_map(|p| p.parse().ok()).collect(),
        )),
        "replace-before" => EditorCommand::ReplaceBefore { len: n, text: arg },

        // The register — vim's unnamed one, which `p` pastes from.
        "yank" | "yank-lines" => {
            let (start, end) = ordered(a as c_long, b as c_long);
            EditorCommand::Yank {
                start,
                end,
                linewise: verb == "yank-lines",
            }
        }
        "set-register" => EditorCommand::SetRegister {
            text: arg,
            linewise: a != 0,
        },
        "paste" => EditorCommand::Paste { after: a != 0 },

        // Backends core has none of. These are the verbs the enum documents;
        // an unknown one is the backend's to complain about, not ours.
        "git" => EditorCommand::Git(arg),
        // What a transient is made of and what is on in it. The format of each
        // is `zemacs_core::transient`'s, written by `modes/transient.lisp`.
        "transient-define" => EditorCommand::Transient(TransientEdit::Define(arg)),
        "transient-set" => EditorCommand::Transient(TransientEdit::Set(arg)),
        "transient-label" => EditorCommand::Transient(TransientEdit::Label(arg)),
        "transient-keep" => EditorCommand::Transient(TransientEdit::Keep(arg)),
        "transient-context" => EditorCommand::Transient(TransientEdit::Context(arg)),
        "transient-close" => EditorCommand::Transient(TransientEdit::Close),
        "dired" => EditorCommand::Dired(arg),
        "term" => EditorCommand::Term(arg),
        // `path:line:text`, as ripgrep prints it. The only way to open a file
        // *and* land on a line: `find-file` reaches the app a frame later, so a
        // `goto-char` after it would move the cursor in the buffer you left.
        "open-at" => EditorCommand::OpenAt(arg),
        // Take what is on disk. Asks first when the buffer has unsaved changes,
        // which is the one case the automatic sweep refuses outright.
        "revert-buffer" => EditorCommand::RevertBuffer,

        // --- overlays -------------------------------------------------------
        //
        // `a` is always the handle. A colour is a *face name* rather than three
        // floats, which is what keeps these inside the envelope and out of C —
        // and means an overlay follows a theme change for free. An unknown or
        // empty name clears the attribute rather than erroring, so
        // `(overlay-put ov 'face nil)` is the way to take one off.
        "overlay-face" => {
            EditorCommand::Overlay(OverlayEdit::Face(a.max(0) as u64, HlKind::from_name(&arg)))
        }
        "overlay-background" => EditorCommand::Overlay(OverlayEdit::Background(
            a.max(0) as u64,
            HlKind::from_name(&arg),
        )),
        // An empty string clears it. A `display` of "" would hide the text and
        // show nothing, which is what `(overlay-put ov 'display "")` should mean
        // in Emacs too, but a config that wants that can say so with a space.
        "overlay-display" => EditorCommand::Overlay(OverlayEdit::Display(
            a.max(0) as u64,
            (!arg.is_empty()).then_some(arg),
        )),
        "overlay-image" => EditorCommand::Overlay(OverlayEdit::Image(
            a.max(0) as u64,
            (b > 0).then_some(b as u64),
        )),

        // --- typesetting -----------------------------------------------------
        //
        // Size, weight and slant, which between them are what let a heading be
        // drawn as a heading rather than as a coloured line of text. Nothing
        // here has an opinion about *what* is a heading: `1.5` and `bold` arrive
        // from Lisp, the renderer snaps the size to one of the handful of steps
        // it will open a face at, and that is the whole of the mechanism.
        //
        // A percentage in `b` rather than a float, because the envelope carries
        // integers — and the renderer was going to quantise it anyway. 0 clears,
        // which is how `(overlay-put ov 'scale nil)` arrives.
        "overlay-scale" => EditorCommand::Overlay(OverlayEdit::Scale(
            a.max(0) as u64,
            (b > 0).then(|| b.min(u16::MAX as i64) as u16),
        )),
        // Emacs' `:weight` and `:slant`, spelled the same way and with the same
        // three answers. The middle one matters: `'normal` is a claim that
        // outranks an earlier overlay's bold, and NIL is the absence of one.
        "overlay-weight" => {
            EditorCommand::Overlay(OverlayEdit::Bold(a.max(0) as u64, emphasis(&arg, "bold")))
        }
        "overlay-slant" => EditorCommand::Overlay(OverlayEdit::Italic(
            a.max(0) as u64,
            emphasis(&arg, "italic"),
        )),
        // The two line-level attributes. A band the width of the pane and a
        // string in front of the text — between them, a source block drawn as a
        // block. Same face-name vocabulary as `overlay-background`.
        "overlay-line-background" => EditorCommand::Overlay(OverlayEdit::LineBackground(
            a.max(0) as u64,
            HlKind::from_name(&arg),
        )),
        "overlay-line-prefix" => EditorCommand::Overlay(OverlayEdit::LinePrefix(
            a.max(0) as u64,
            (!arg.is_empty()).then_some(arg),
        )),
        // ...and the third: a mark in the gutter, which is the same string in the
        // same face and the *opposite* answer to "does the text move" — see
        // `Overlay::gutter`. A sparse mark cannot be a prefix without lying about
        // the indentation of the line it marks.
        "overlay-gutter" => EditorCommand::Overlay(OverlayEdit::Gutter(
            a.max(0) as u64,
            (!arg.is_empty()).then_some(arg),
        )),
        // Its own colour, for a mark whose line keeps the text's.
        "overlay-gutter-face" => EditorCommand::Overlay(OverlayEdit::GutterFace(
            a.max(0) as u64,
            HlKind::from_name(&arg),
        )),
        // ...and the one attribute that changes no pixel: what the pointer
        // resting on this overlay says. It comes down the same envelope as the
        // drawn ones because the mouse lives on this side — see
        // `Overlay::help_echo`, and see the `:help-echo` arm in `shim.c`.
        "overlay-help-echo" => EditorCommand::Overlay(OverlayEdit::HelpEcho(
            a.max(0) as u64,
            (!arg.is_empty()).then_some(arg),
        )),
        // A shape in the text's own colour, by name: see [`icon_file`].
        "overlay-icon" => EditorCommand::Overlay(OverlayEdit::Icon(a.max(0) as u64, icon_file(&arg))),
        // Code folding, and the only overlay property that is about *lines*:
        // the lines after the overlay's first stop occupying rows entirely.
        // `b` rather than `arg` because the value is a flag, so one overlay can
        // be folded and unfolded without being remade — which is what org's
        // headline cycling does.
        "overlay-line-rule" => EditorCommand::Overlay(OverlayEdit::LineRule(a.max(0) as u64, b != 0)),
        "overlay-line-bar" => EditorCommand::Overlay(OverlayEdit::LineBar(a.max(0) as u64, HlKind::from_name(&arg))),
        "overlay-fold" => EditorCommand::Overlay(OverlayEdit::Fold(a.max(0) as u64, b != 0)),
        // The lines gone altogether, the first one too: 1, and 2 for ones that
        // belong to the line above them. See `zemacs_core::Hide`.
        "overlay-hide" => EditorCommand::Overlay(OverlayEdit::Hide(
            a.max(0) as u64,
            match b {
                0 => Hide::No,
                2 => Hide::WithAbove,
                _ => Hide::Yes,
            },
        )),
        "overlay-underline" => EditorCommand::Overlay(OverlayEdit::Underline(a.max(0) as u64, b != 0)),
        "overlay-strike" => EditorCommand::Overlay(OverlayEdit::Strike(a.max(0) as u64, b != 0)),
        "overlay-wave" => EditorCommand::Overlay(OverlayEdit::Wave(a.max(0) as u64, HlKind::from_name(&arg))),
        "overlay-badge" => {
            EditorCommand::Overlay(OverlayEdit::Badge(a.max(0) as u64, HlKind::from_name(&arg)))
        }
        // How a run of a sheet's line is set: `zemacs_core::CellLook`.
        "overlay-ui" | "overlay-ink" | "overlay-shape" | "overlay-tint" | "overlay-wide" | "overlay-place"
        | "overlay-right" | "overlay-cut" | "overlay-click" => {
            EditorCommand::Overlay(OverlayEdit::Cell(a.max(0) as u64, cell_edit(verb, &arg, b)?))
        }
        "overlay-hang" => EditorCommand::Overlay(OverlayEdit::Hang(
            a.max(0) as u64,
            u16::try_from(b).ok().filter(|&n| n > 0),
        )),
        "overlay-align" => EditorCommand::Overlay(OverlayEdit::Align(
            a.max(0) as u64,
            match arg.as_str() {
                "center" => Some(Align::Center),
                "right" => Some(Align::Right),
                _ => None,
            },
        )),
        // A box behind the lines, the width of the text; `b` is whether it has a
        // stripe of its own colour down the left.
        "overlay-panel" => EditorCommand::Overlay(OverlayEdit::Panel(
            a.max(0) as u64,
            HlKind::from_name(&arg).map(|face| Panel { face, bar: b != 0 }),
        )),
        "overlay-priority" => EditorCommand::Overlay(OverlayEdit::Priority(a.max(0) as u64, b as i32)),
        "overlay-intangible" => EditorCommand::Overlay(OverlayEdit::Intangible(
            a.max(0) as u64,
            match b {
                0 => Intangible::No,
                2 => Intangible::Atom,
                _ => Intangible::Yes,
            },
        )),
        "overlay-image-place" => EditorCommand::Overlay(OverlayEdit::Place(
            a.max(0) as u64,
            match arg.as_str() {
                "above" => ImagePlace::Above,
                "under" => ImagePlace::Under,
                _ => ImagePlace::In,
            },
        )),
        "delete-overlay" => EditorCommand::Overlay(OverlayEdit::Delete(a.max(0) as u64)),
        "remove-overlays" => {
            let (start, end) = ordered(a as c_long, b as c_long);
            EditorCommand::Overlay(OverlayEdit::RemoveIn(start, end))
        }

        // --- a scene ---------------------------------------------------------
        //
        // The whole of the GUI bridge, and it fits the write envelope for a
        // reason that is worth stating: the *tree is the string*. `docs/gui.org`
        // says a scene is described in one form and swapped in whole, so what
        // crosses is one printed form — the same way every other structure
        // reaches Rust — and there is nothing left over for the two integers to
        // carry. An empty string is the clear, which is what `(scene-set)` with
        // nothing to show prints as.
        //
        // A parse error is a `Message` and *not* an installed scene, which is
        // the whole of the error handling and is why it is one arm rather than
        // two: this string was printed by somebody's config, so the mistake is
        // theirs to read, and it reaches the status line by the route `latex:`
        // and `no such command:` already take. Silence would leave a page that
        // did not change with no way to find out why.
        "scene-set" if arg.is_empty() => EditorCommand::SetScene(None),
        "scene-set" => match scene::parse(&arg) {
            Ok(scene) => EditorCommand::SetScene(Some(scene)),
            Err(e) => EditorCommand::Message(format!("scene-set: {e}")),
        },
        // The same page for the buffer whose id is `a`, whichever is live. A verb
        // of its own and not an argument of the one above: a build too old to
        // know it says so, where an ignored argument would have put the page over
        // the code being edited.
        "scene-set-in" => match (!arg.is_empty()).then(|| scene::parse(&arg)).transpose() {
            Ok(scene) => EditorCommand::SetSceneIn { buffer: n, scene, top: b != 0 },
            Err(e) => EditorCommand::Message(format!("scene-set-in: {e}")),
        },
        // `load-theme`: what the theme says about itself. See
        // `zemacs_core::dashboard::parse_character` for the envelope.
        "theme-character" => {
            let (tagline, art) = zemacs_core::dashboard::parse_character(&arg, a, b != 0);
            EditorCommand::SetThemeCharacter { tagline, art }
        }
        // ...and its frames, some at a time: `%draw-theme-art`.
        "theme-frames" => EditorCommand::AddThemeFrames { text: arg, first: n, count: b.max(0) as usize },
        // The game a picture can be: started, a frame of it, over. `%play-theme-art`.
        "theme-play" => EditorCommand::PlayTheme { on: a != 0, frame: arg },
        "backdrop-paint" if arg.is_empty() => EditorCommand::BackdropPaint(None),
        "backdrop-paint" => match graphics::paint(&arg) {
            Ok(paint) => EditorCommand::BackdropPaint(Some(paint.into())),
            Err(e) => EditorCommand::Message(format!("backdrop: {e}")),
        },
        "scene-scroll" => EditorCommand::SceneScroll(a.clamp(0, i32::MAX as i64) as i32),
        // What the reader does to a page, for a command of a mode's to do for them:
        // choose item `a`, or the one `a` further; type in its field, or go into it.
        "scene-select" => EditorCommand::SceneEdit(SceneEdit::Select(a)),
        "scene-move" => EditorCommand::SceneEdit(SceneEdit::Move(a)),
        "scene-type" => EditorCommand::SceneEdit(SceneEdit::Type(arg)),
        "scene-goto" => EditorCommand::SceneEdit(SceneEdit::Go(arg, a.max(0) as i32)),
        "scene-focus" => EditorCommand::SceneEdit(SceneEdit::Focus(a != 0)),
        // Rows for pages' lists: a line to a row, a tab between cells.
        "scene-table" => EditorCommand::SceneTable(a, std::sync::Arc::new(zemacs_gui::Rows::new(arg))),
        // A film: what to do in `arg`, how much in `a`. Times in milliseconds, a
        // speed in percent. `b` is the overlay it is on, and 0 the live buffer's
        // own. "open" and "reopen" are only ever the latter's.
        "video" => EditorCommand::Video((b > 0).then_some(b as u64), match arg.as_str() {
            "open" => VideoEdit::Open { playing: a != 0, again: false },
            "reopen" => VideoEdit::Open { playing: a != 0, again: true },
            // -1 is whichever it is not doing.
            "play" => VideoEdit::Play((a >= 0).then_some(a != 0)),
            "seek" => VideoEdit::Seek(a.max(0) as u64),
            "seek-by" => VideoEdit::SeekBy(a),
            "speed" => VideoEdit::Speed(a.clamp(0, u32::MAX as i64) as u32),
            "show" => VideoEdit::Show,
            "source" => VideoEdit::Source(a != 0),
            _ => return None,
        }),
        // Hang the film at a path on overlay `a`: `b` wide, in pixels of a page,
        // percent of the pane when negative, or as wide as it is for 0.
        "video-inline" => EditorCommand::Video(
            Some(a.max(0) as u64),
            VideoEdit::Inline { path: arg.into(), width: b.clamp(-100, 1 << 16) as i32 },
        ),

        // --- lisp-api: the verbs that closed `boundary.org`'s table ----------
        //
        // Every one of these fits the envelope, which is the point: the table
        // said "a new `EditorCommand` variant", and a new variant is *all* it
        // needed. Nothing below is a C primitive.

        // A buffer with no file behind it. Idempotent by name, so calling it
        // twice shows one buffer rather than stacking a second.
        "create-buffer" => EditorCommand::CreateBuffer(arg),
        "rename-buffer" => EditorCommand::RenameBuffer(arg),
        // Index into `buffer-list`; 0 is the live buffer, which is the useful
        // default and the opposite of `switch-buffer`'s.
        "kill-buffer" => EditorCommand::KillBuffer(n),
        // An empty name means plain text — `(set-language nil)`.
        "set-language" => EditorCommand::SetLanguage((!arg.is_empty()).then_some(arg)),
        // A flag in `a` rather than a word in `arg`, the shape `overlay-fold`
        // already has and for the same reason: it is a claim that is turned on
        // and off, and a mode's exit hook has to be able to say the other one.
        "set-read-only" => EditorCommand::SetReadOnly(a != 0),
        // A buffer whose file a Lisp function reads and writes (a notebook):
        // `arg` is the function, printed with its package; empty hands the file
        // back to the plain text path. See `Buffer::codec`.
        "set-codec" => EditorCommand::SetCodec((!arg.is_empty()).then_some(arg)),
        "mode-line-process" => EditorCommand::SetModeProcess {
            buffer: (a > 0).then_some(a as BufferId),
            text: arg,
        },
        // A codec's two answers, each naming its buffer in `a` because both
        // arrive a turn after the question, when the live buffer may be another.
        "load-text" => EditorCommand::LoadText { buffer: n, text: arg },
        // `arg` is the path, a newline, then the file's text: two strings in an
        // envelope that carries one, split at the first newline because a path
        // holding one is not a path anybody saves to. `b` is the buffer's
        // version the text was made from.
        "save-text" => {
            let (path, text) = arg.split_once('\n').unwrap_or((arg.as_str(), ""));
            EditorCommand::SaveText { buffer: n, path: path.into(), text: text.into(), at: b.max(0) as u64 }
        }
        // Every setting in `zemacs_core::settings::SETTINGS`: `arg` is "NAME
        // VALUE", the value as text so one verb carries an integer, a float, a
        // flag or a word alike. The writers the shim generates from the table
        // spell it; the table parses and clamps it.
        "set" => {
            let (name, value) = arg.split_once(' ').unwrap_or((arg.as_str(), ""));
            EditorCommand::Set { name: name.into(), value: value.into() }
        }

        // `read-string` and `completing-read`. `a` is the continuation id the
        // image parked its closure under, and the candidates themselves follow
        // one at a time: the write envelope carries a single string, and a list
        // is many.
        //
        // `b` counts up rather than being a bool, because the two questions it
        // answers are nested: 0 is a plain read, 1 draws a candidate box, and 2
        // does that *and* reports the highlight back as it moves. Previewing
        // without completing is not a state — there would be no highlight —
        // which is exactly why one number says both and no second field is
        // needed in the envelope.
        "read-from-minibuffer" => EditorCommand::ReadFromMinibuffer {
            id: a.max(0) as u64,
            label: arg,
            completing: b >= 1,
            previewing: b >= 2,
        },
        "prompt-item" => EditorCommand::PromptItem(arg),
        // The same list in one crossing instead of N. `completing-read` uses
        // this one; `prompt-item` stays because a command that discovers its
        // candidates one at a time should not have to join them first.
        "prompt-items" => EditorCommand::PromptItems(arg),

        // --- seeding a prompt Lisp did not fill ------------------------------
        //
        // The three verbs that let a Lisp command drive a picker whose
        // *candidates* are core's or the app's — `docs/boundary.org` recorded
        // the absence of exactly these as the reason half of `project.rs` could
        // not move. Between them they are why `project-find-file`,
        // `project-find-dir`, `project-switch` and `project-open` are now
        // `defun`s in `runtime/plugins/project.lisp`.
        "prompt-text" => EditorCommand::SetPromptText(arg),
        "prompt-label" => EditorCommand::SetPromptLabel(arg),
        // `"SOURCE ARGUMENT"`. The app splits it, because the app is what owns
        // the lists — see [`EditorCommand::PromptSource`].
        "prompt-source" => EditorCommand::PromptSource(arg),

        // A font, by path: the text's, or with 1 a typeset page's and with 2 the
        // editor's own words'. A string fits the `%do` envelope, so this
        // needs no C primitive of its own.
        //
        // Empty means "back to the built-in search", which is the only spelling
        // available: the envelope carries a string and has no NIL.
        "font-path" => {
            use zemacs_core::look::FontRole;
            let role = match a {
                1 => FontRole::Prose,
                2 => FontRole::Ui,
                _ => FontRole::Body,
            };
            EditorCommand::SetFontPath(role, (!arg.is_empty()).then_some(arg))
        }
        "list-fonts" => EditorCommand::ListFonts,
        // The clipboard's picture, written down. See `EditorCommand::ClipboardImage`
        // — the answer comes back as a call to `%clipboard-image`, not as a value.
        "clipboard-image" => EditorCommand::ClipboardImage,

        // --- the modeline ----------------------------------------------------
        //
        // One segment of the strip's format. `a` and `b` are cramped on purpose
        // — the envelope carries a string and two integers, and the alternative
        // was a C primitive taking five arguments, which `docs/boundary.org`
        // prices at five places that can drift. `modeline-segment` in
        // `runtime/library.lisp` is the door, and nobody outside it sees this.
        //
        //   a: bit 0 the side (0 left, 1 right), bit 1 bold, bit 2 filled
        //   b: the face — `-1` the strip's own, `-2` the *mode's*, else an index
        //      into `face-list`, which is the same vocabulary an overlay takes.
        // What, at the end of a line, means the next one is inside something.
        // A table and not a parser, because this is read on the Enter key — see
        // [`Settings::indent_openers`].
        "indent-openers" => EditorCommand::SetIndentOpeners(arg),

        // A mode's standing note, drawn by `%N'. Empty takes it down, which is
        // how a watcher says "nothing to report" without the caller having to
        // know whether a segment exists.
        "modeline-note" => EditorCommand::SetModelineNote(arg),
        "modeline-clear" => EditorCommand::Modeline(None),
        // `TEMPLATE HELP`, a tab between.
        "modeline-segment" => {
            let (template, help) = arg.split_once('\t').unwrap_or((&arg, ""));
            let face = match b {
                -2 => zemacs_core::modeline::Face::Mode,
                _ => face_number(b).map_or_else(Default::default, zemacs_core::modeline::Face::Named),
            };
            let spec = zemacs_core::modeline::Spec {
                template: template.into(),
                face,
                bold: a & 2 != 0,
                filled: a & 4 != 0,
                help: help.into(),
            };
            EditorCommand::Modeline(Some((a & 1 != 0, spec)))
        }
        // `KEY TEXT ICON HELP COMMAND`, in face `b`, about buffer `a`. With no text and
        // no icon there is nothing to show, which is how one is taken down.
        "modeline-fact" => {
            use zemacs_core::modeline::Fact;
            let mut f = arg.splitn(5, '\t');
            let mut next = || f.next().unwrap_or("").to_string();
            let (key, text, icon, help, command) = (next(), next(), icon_file(&next()), next(), next());
            let some = !text.is_empty() || icon.is_some();
            let fact = Fact { text, icon, face: face_number(b), help, command, ..Fact::default() };
            EditorCommand::Fact { buffer: n, key, fact: some.then_some(fact) }
        }

        // One row of the which-key panel, empty string to clear it — the same
        // one-string-at-a-time shape `prompt-item` has, and for the same reason.
        // A row is `"KEY LABEL"`; the renderer splits at the first space, which
        // is unambiguous because a normalised key token never contains one.
        "which-key" => EditorCommand::WhichKey((!arg.is_empty()).then_some(arg)),

        // corfu, and the same one-string-at-a-time shape one level down: `a` is
        // the buffer offset the popup hangs from and `b` the row to highlight,
        // which is the whole of what a *position* costs over `which-key`. A
        // negative anchor takes the popup down, so `(completion-show)` with no
        // argument reads as "no completion here" rather than as offset zero.
        "completion-show" => EditorCommand::Completion(CompletionEdit::Show(
            (a >= 0).then(|| (a as usize, b.max(0) as usize)),
        )),
        "completion-row" => {
            EditorCommand::Completion(CompletionEdit::Row((!arg.is_empty()).then_some(arg)))
        }
        // ...and the documentation for whichever row is lit, which is a fact
        // about the *selection* rather than about the list — so unlike
        // `completion-row` it is resent whenever the selection moves.
        "completion-doc" => {
            EditorCommand::Completion(CompletionEdit::Doc((!arg.is_empty()).then_some(arg)))
        }

        // avy: the next keystroke goes to this Lisp function rather than to the
        // editor. Empty means "stop waiting", which is `which-key`'s idiom for
        // its clear and reads the same way here — `(grab-key)` with no argument.
        "grab-key" => EditorCommand::GrabKey((!arg.is_empty()).then_some(arg)),

        // The notice: title and text in the one string the envelope has, the
        // title being its first `a` *characters* — Lisp's `length`, which is
        // why this cuts at a char index and not a byte one. One verb rather than
        // a title verb and a text verb, so a streamed redraw can never land a
        // frame showing the new title over the old text. Empty takes it down.
        "notice" => EditorCommand::Notice((!arg.is_empty()).then(|| {
            let cut = arg.char_indices().nth(a.max(0) as usize).map_or(arg.len(), |(i, _)| i);
            zemacs_core::Notice { title: arg[..cut].to_string(), text: arg[cut..].to_string(), code: b != 0 }
        })),
        // `ICON\nFACE\nNAME\nNAME…`, a row of dired's table of types. An icon that
        // is not there leaves the row out, and those files are drawn as any other.
        "file-kind" => {
            let mut words = arg.split('\n');
            let icon = words.next().and_then(icon_file)?;
            let face = words.next().and_then(HlKind::from_name).unwrap_or(HlKind::Default);
            let names = words.map(str::to_string).collect();
            EditorCommand::FileKind { names, kind: zemacs_core::FileKind { icon, face } }
        }
        // `message` without the log. See `EditorCommand::Status`.
        "status-message" => EditorCommand::Status(arg),

        // A keystroke for the shell. `Key::from_token` is the inverse of the
        // spelling `key-bindings` already reports, so the string a config reads
        // out of one is the string it can send — no second vocabulary.
        "term-key" => match zemacs_core::Key::from_token(&arg) {
            Some(key) => EditorCommand::TermKey(key),
            None => EditorCommand::Message(format!("no such key: {arg}")),
        },
        // --- end of the lisp-api block ---------------------------------------

        // The control server (`crates/app/src/control.rs`). An empty name is
        // the default one, so `(server-start)` and `(server-start nil)` agree.
        "server-start" => EditorCommand::Server(Some(if arg.is_empty() { "server".into() } else { arg })),
        "server-stop" => EditorCommand::Server(None),
        // An `eval_value` answer on its way back to the connection that asked:
        // `a` is the app's token for that request and `b` is 1 for an error.
        "control-reply" => EditorCommand::ControlReply { token: a.max(0) as u64, text: arg, error: b != 0 },
        _ => return None,
    })
}

/// A `weight` or `slant` value, as the three answers Emacs' face attributes
/// have: `on` for the emphatic spelling, `false` for a plain one, `None` for
/// anything else.
///
/// `None` for the empty string is what makes `(overlay-put ov 'weight nil)`
/// clear the attribute, matching `face`; `None` for an unrecognised word is the
/// same forgiveness `HlKind::from_name` shows, and for the same reason — the
/// value came out of a config and must not be able to raise an error here.
fn emphasis(arg: &str, on: &str) -> Option<bool> {
    match arg.trim().to_ascii_lowercase().as_str() {
        s if s == on => Some(true),
        // Every spelling of "deliberately not". `regular` and `roman` are what
        // a font family calls the plain cut; `upright` is what CSS calls it.
        "normal" | "regular" | "roman" | "upright" => Some(false),
        _ => None,
    }
}

#[no_mangle]
pub extern "C" fn rs_do(verb: *const c_char, arg: *const c_char, a: c_long, b: c_long) {
    let verb = unsafe { str_or_empty(verb) };
    let arg = unsafe { str_or_empty(arg) };
    // lisp-api: one verb answers a *batch* rather than a command, so it is
    // resolved here rather than in `command_for` — the same place `paste` gets
    // its checkpoint, and for the same reason: what has to happen is more than
    // one `EditorCommand`.
    //
    // This is "call a built-in verb by name", the row `boundary.org` had for
    // `run_action` being private. `M-x` and every key binding already resolve a
    // name this way; Lisp could name one and not run it. The lock is taken for
    // the resolution and *released* before anything is emitted, because `emit`
    // takes it again — and each command then goes wherever it belongs, so a
    // built-in verb that needs the app (`magit-status`, `find-file`) reaches it
    // down the channel exactly as `(magit "status")` does.
    if verb == "call" {
        let cmds = with_editor(|ed| ed.run_action(&arg)).unwrap_or_default();
        for cmd in cmds {
            emit(cmd);
        }
        return;
    }
    // Two verbs about typesetting, which is this crate's and not the editor's.
    // `b` is the size as a percentage, and below zero for one somebody is looking
    // at, which goes ahead of whatever is waiting.
    if verb == "latex-overlay" {
        return latex_overlay(arg, a.max(0) as OverlayId, (b as i64).abs(), b < 0);
    }
    if verb == "latex-preamble" {
        let id = if a > 0 { a as BufferId } else { read_editor(|ed| ed.buffer.id).unwrap_or(0) };
        let mut all = PREAMBLES.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|(buffer, _)| *buffer != id);
        if !arg.is_empty() {
            all.push((id, arg));
        }
        return;
    }
    match command_for(&verb, arg, a as i64, b as i64) {
        // Same reason `insert` checkpoints: a paste a Lisp command makes is one
        // user-level edit, and one `u` has to take all of it back out.
        Some(cmd @ EditorCommand::Paste { .. }) => {
            if !grouped() {
                emit(EditorCommand::Checkpoint);
            }
            emit(cmd);
        }
        Some(cmd) => emit(cmd),
        // Silence would hide a typo and an error would stop a config loading.
        // A message is neither, and matches what `%query` does by answering NIL.
        None => emit(EditorCommand::Message(format!("no such command: {verb}"))),
    }
}

/// Open one of the editor's prompts.
///
/// Straight at the editor rather than through a command, for the same reason
/// `make-marker` is: a prompt is ephemeral UI state rather than a document
/// change, and there is no [`EditorCommand`] for it.
///
/// What the answer *does* is fixed by the kind — a file is opened, a command is
/// run, a line is jumped to. So this is "put one of the *editor's* pickers up".
/// The prompt whose answer comes back to Lisp is a different thing and a
/// different route: `read-string` and `completing-read`, built on the
/// `"read-from-minibuffer"` verb, which carries the continuation id.
#[no_mangle]
pub extern "C" fn rs_open_prompt(kind: *const c_char) {
    use zemacs_core::PromptKind;
    let name = unsafe { str_or_empty(kind) };
    let kind = match name.to_ascii_lowercase().as_str() {
        "ex" | ":" => PromptKind::Ex,
        "search" | "/" => PromptKind::Search,
        "command" | "m-x" => PromptKind::Command,
        "file" => PromptKind::File,
        "buffer" => PromptKind::Buffer,
        "line" => PromptKind::Line,
        "project-file" | "project" => PromptKind::ProjectFile,
        "grep" => PromptKind::Grep,
        _ => {
            emit(EditorCommand::Message(format!("no such prompt: {name}")));
            return;
        }
    };
    with_editor(|ed| ed.open_prompt(kind));
}

#[no_mangle]
pub extern "C" fn rs_set_evil_state(name: *const c_char) {
    let name = unsafe { str_or_empty(name) };
    match zemacs_core::Mode::from_name(&name) {
        Some(mode) => emit(EditorCommand::SetMode(mode)),
        None => emit(EditorCommand::Message(format!("no such state: {name}"))),
    }
}

// --- JSON-RPC subprocesses -------------------------------------------------
//
// Everything below is the whole Rust half of the language-server client, and of
// anything else that wants to talk to a long-lived child: five primitives, none
// of which knows what LSP is. The protocol — the handshake, which server serves
// which mode, what to do with a reply — is Lisp, in `runtime/rpc.lisp` and
// `runtime/lsp.lisp`, because that is the part every config wants to bend.
//
// Each of these earns a C primitive under the rule in `docs/boundary.org`:
// three of them must hand a value *back* (a connection handle, a request id, an
// escaped string), which neither `%do` nor `%query` can carry, and the other
// two carry more strings than `%do`'s single one.
//
// **How an answer reaches Lisp**, which is the only interesting question here:
// it does not come back through these calls at all. The reader thread pushes
// onto a channel; the *main* thread drains it once a frame and queues
// `(%rpc-event CONN KIND FORM)` for the Lisp thread — the same route a mode
// hook takes, and the only route that never runs Lisp on a foreign thread. The
// continuation waiting for that reply is a closure in a Lisp hash table, which
// is why nothing here matches a response to its request.

/// Answer the handle, or 0 — never a live connection — when the child could not
/// be started. The reason lands in the status line, as `%do` does for a verb it
/// has never heard of: a config naming a server that is not installed should
/// say so, not fail to load.
#[no_mangle]
pub extern "C" fn rs_rpc_start(program: *const c_char, args: *const c_char, cwd: *const c_char) -> c_long {
    let program = unsafe { str_or_empty(program) };
    let args = unsafe { str_or_empty(args) };
    let cwd = unsafe { opt_str(cwd) }.map(PathBuf::from);
    let args = match zemacs_rpc::parse_args(&args) {
        Ok(args) => args,
        Err(e) => {
            emit(EditorCommand::Message(format!("rpc-start {program}: {e}")));
            return 0;
        }
    };
    match zemacs_rpc::start(&program, &args, cwd.as_deref()) {
        Ok(conn) => conn as c_long,
        Err(e) => {
            emit(EditorCommand::Message(format!("rpc-start {program}: {e}")));
            0
        }
    }
}

/// The id a request was given, or 0 for a notification and for a failure. The
/// caller parks its continuation under that id.
#[no_mangle]
pub extern "C" fn rs_rpc_send(
    conn: c_long,
    method: *const c_char,
    params: *const c_char,
    want_reply: c_int,
) -> c_long {
    let method = unsafe { str_or_empty(method) };
    let params = unsafe { opt_str(params) };
    match zemacs_rpc::send(conn.max(0) as u32, &method, params.as_deref(), want_reply != 0) {
        Ok(id) => id.unwrap_or(0) as c_long,
        Err(e) => {
            emit(EditorCommand::Message(format!("rpc-send {method}: {e}")));
            0
        }
    }
}

/// Answer a request the *child* made. `id` is raw JSON rather than an integer
/// because JSON-RPC allows a string there, and the only honest way to echo one
/// back is not to interpret it.
#[no_mangle]
pub extern "C" fn rs_rpc_respond(
    conn: c_long,
    id: *const c_char,
    result: *const c_char,
    error: *const c_char,
) {
    let id = unsafe { str_or_empty(id) };
    let result = unsafe { opt_str(result) };
    let error = unsafe { opt_str(error) };
    if let Err(e) = zemacs_rpc::respond(conn.max(0) as u32, &id, result.as_deref(), error.as_deref()) {
        emit(EditorCommand::Message(format!("rpc-respond: {e}")));
    }
}

#[no_mangle]
pub extern "C" fn rs_rpc_stop(conn: c_long) {
    zemacs_rpc::stop(conn.max(0) as u32);
}

/// `text` as a JSON string literal, quotes included. Rust-owned; free it with
/// [`rs_free_string`].
///
/// The one piece of *encoding* that is not in Lisp, because the string it is
/// asked to escape most often is a whole buffer on its way into a
/// `textDocument/didChange`, and doing that a character at a time in the image
/// on every keystroke is exactly the "hot enough to be felt" case the boundary
/// rule is about.
#[no_mangle]
pub extern "C" fn rs_json_quote(text: *const c_char) -> *mut c_char {
    let text = unsafe { str_or_empty(text) };
    CString::new(zemacs_rpc::json_string(&text))
        .unwrap_or_else(|_| CString::new("\"\"").expect("literal has no NUL"))
        .into_raw()
}

// --- end of the JSON-RPC block ---------------------------------------------

/// Negative offsets clamp to 0, and the pair is put in order, so a range built
/// out of arithmetic in Lisp cannot panic the editor.
fn ordered(a: c_long, b: c_long) -> (usize, usize) {
    let (a, b) = (a.max(0) as usize, b.max(0) as usize);
    (a.min(b), a.max(b))
}

// --- Public API -----------------------------------------------------------

/// The running binary's modification time when this process started; see the
/// `new-build-p` reader.
static BOOT_EXE_STAMP: std::sync::OnceLock<Option<std::time::SystemTime>> = std::sync::OnceLock::new();

/// The init file has loaded.
static BOOTED: AtomicBool = AtomicBool::new(false);

/// Forms handed to the image and not yet finished. Counted by the sender, before
/// it sends: a flag the Lisp thread raised once it had taken a form off the queue
/// left a moment when the queue was empty, the flag was down, and a whole-buffer
/// pass was about to run — and [`Lisp::settled`] said yes.
static UNFINISHED: AtomicUsize = AtomicUsize::new(0);

/// A handle on the running Common Lisp image.
///
/// Dropping it closes the request channel, which ends the Lisp thread's loop.
pub struct Lisp {
    tx: Sender<String>,
    _thread: JoinHandle<()>,
}

impl Lisp {
    /// Queue Common Lisp source for evaluation on the Lisp thread.
    ///
    /// Non-blocking, and infallible from the caller's point of view: read and
    /// evaluation errors are reported as [`EditorCommand::Message`] on the
    /// command channel, never returned or panicked.
    pub fn eval(&self, form: String) {
        UNFINISHED.fetch_add(1, Ordering::AcqRel);
        if self.tx.send(form).is_err() {
            UNFINISHED.fetch_sub(1, Ordering::AcqRel);
        }
    }

    /// The init file has loaded and the image has nothing queued or running.
    /// What a restart waits for before showing its windows: by then the theme
    /// is the config's and each restored buffer's mode has drawn itself.
    pub fn settled(&self) -> bool {
        BOOTED.load(Ordering::Acquire) && UNFINISHED.load(Ordering::Acquire) == 0
    }
}

/// Boot ECL on a dedicated thread, register the host primitives, and load
/// `init_path`.
///
/// `editor` is shared with the caller: primitives lock it per call, so the main
/// thread must not hold it across anything slow (a vsync wait, say) or config
/// will stutter behind it.
///
/// A broken init file reports through `tx` as a `Message` and startup
/// continues — a typo in your config must not cost you your editor.
pub fn spawn(tx: Sender<EditorCommand>, editor: Shared, init_path: PathBuf) -> Lisp {
    let (req_tx, req_rx) = crossbeam_channel::unbounded::<String>();
    if let Some(dir) = init_path.parent() {
        let _ = INIT_DIR.set(dir.to_path_buf());
    }
    let _ = BOOT_EXE_STAMP
        .set(std::env::current_exe().ok().and_then(|p| p.metadata().ok()?.modified().ok()));
    let thread = thread::Builder::new()
        .name("zemacs-lisp".into())
        .spawn(move || unsafe {
            // A second `spawn` in one process would find the cell already
            // taken and is ignored: `cl_boot` initialises a *process-wide*
            // image, so there is one of these per process by construction.
            let _ = HOST.set(Host { editor, tx });
            zemacs_boot();

            if let Ok(path) = CString::new(init_path.into_os_string().into_encoded_bytes()) {
                zemacs_load_init(path.as_ptr());
            }
            zemacs_core::lisp_idle();
            BOOTED.store(true, Ordering::Release);

            // Interior NULs are the only way this can fail; such a form could
            // never have been read anyway, so dropping it is the whole recovery.
            for src in req_rx.iter() {
                if let Ok(src) = CString::new(src) {
                    zemacs_eval(src.as_ptr());
                }
                if read_editor(Editor::is_unsettled) == Some(true) {
                    with_editor(Editor::settle_point);
                }
                UNFINISHED.fetch_sub(1, Ordering::AcqRel);
                // Idle only once the queue is empty: a keystroke queues its
                // hooks as separate forms (`after-change-hook', then
                // `point-moved-hook'), and a frame between them would show the
                // first one's redraw without the second's.
                if req_rx.is_empty() {
                    zemacs_core::lisp_idle();
                }
            }
        })
        .expect("failed to spawn lisp thread");

    Lisp {
        tx: req_tx,
        _thread: thread,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What an equation does to the lines it is on, once there is a picture of it.
    #[test]
    fn an_equation_is_put_in_the_middle_of_a_line_of_its_own() {
        // (fold, align) of an overlay over the part of `text` between bars.
        let hung = |text: &str, place: Option<ImagePlace>| {
            let mut parts = text.split('|');
            let (before, source, after) = (parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap());
            let mut ed = Editor::new();
            ed.load(&format!("{before}{source}{after}"), None, None);
            let from = before.chars().count();
            let ov = ed.make_overlay(from, from + source.chars().count());
            if let Some(place) = place {
                ed.apply(EditorCommand::Overlay(OverlayEdit::Place(ov, place)));
            }
            hang_equation(&mut ed, ov, 1, source);
            let o = ed.buffer.overlays()[0].clone();
            (o.fold, o.align)
        };
        let block = "\\begin{equation*}\nx\n\\end{equation*}";
        let numbered = "\\begin{equation}\nx\n\\end{equation}";
        assert_eq!(hung(&format!("a\n|{block}|\nb"), None), (true, Some(Align::Center)));
        // Its number is the end of the picture, and goes to the margin.
        assert_eq!(hung(&format!("a\n|{numbered}|\nb"), None), (true, Some(Align::Right)));
        // The full stop of the sentence it ends is no text beside it.
        assert_eq!(hung("a\n|\\[x\\]|.\nb", None), (false, Some(Align::Center)));
        assert_eq!(hung("a |\\[x\\]| b", None), (false, None));
        assert_eq!(hung("|$x$|", None), (false, None));
        // While it is being written its source is what is on those lines.
        assert_eq!(hung(&format!("|{block}|"), Some(ImagePlace::Under)), (false, Some(Align::Center)));
    }
}

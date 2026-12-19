//! Auto-save: the copies in `~/.zemacs.d/auto-save/`, the thread that writes
//! them, and the recovery copy a file is offered back from.

use super::*;

// --- auto-save -----------------------------------------------------------
//
// Emacs writes `#foo.rs#` beside the file; this writes into
// `~/.zemacs.d/auto-save/` instead, so a project tree never grows litter
// that its `.gitignore` has to know about. The name is the absolute path with
// `/` turned into `!` — Emacs' own mangling, and the reason it is recoverable
// by eye when you need to go looking.

pub(crate) const AUTOSAVE_EVERY: Duration = Duration::from_secs(30);

fn autosave_dir() -> Option<PathBuf> {
    Some(config_dir()?.join("auto-save"))
}

pub(crate) fn autosave_file(path: &Path) -> Option<PathBuf> {
    let mangled = path.to_string_lossy().replace('/', "!");
    Some(autosave_dir()?.join(format!("#{mangled}#")))
}

/// `None` for a buffer with no file behind it: there is nothing to recover
/// *to*, and a name mangled from an empty path collides with every other one.
fn autosave_path(buffer: &zemacs_core::Buffer) -> Option<PathBuf> {
    autosave_file(buffer.path.as_ref()?)
}

/// Every modified buffer, not just the focused one — the whole point is the
/// buffer you were *not* looking at when the editor died.
pub(crate) fn autosave_all(editor: &Editor) {
    // `sync_focused_window` has not run yet this iteration, but auto-save only
    // reads text and path, and neither is window state — which is why this
    // takes the editor by reference at all.
    for buffer in editor.buffers() {
        autosave_one(buffer);
    }
}

fn autosave_one(buffer: &zemacs_core::Buffer) {
    // A dired listing or a magit status is a rendered view, not a document:
    // recovering one would restore a screenshot over a real file.
    // A codec buffer (a notebook) is the same case one step removed: its text
    // is a rendering of the file, and "recovering" it would put cells where the
    // file's JSON belongs.
    if !buffer.modified || buffer.kind.is_generated() || buffer.codec.is_some() {
        return;
    }
    let Some(target) = autosave_path(buffer) else {
        return;
    };
    // The copy is made here and the write is not, and that split is the whole
    // of `autosave_queue`: this line runs on the main thread under the editor
    // lock because it has to — the rope belongs to the editor — and it is a
    // memcpy, tens of microseconds for a file nobody would call small. The
    // `write` behind it is milliseconds on an SSD and unbounded on a network
    // mount, and it needs nothing the lock is holding.
    let text = buffer.text.to_string();
    autosave_queue(move || {
        if let Some(dir) = target.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // Silent on failure, like `remember_recent`: a full disk must not put a
        // message in front of someone who is mid-sentence — and out here there
        // is no longer anyone to put it in front of.
        let _ = std::fs::write(target, text);
    });
}

/// A unit of work for the auto-save thread: one `write`, or one `remove_file`.
///
/// A closure rather than an enum of the two because there is nothing to decide
/// between them — the queue's only job is to run them *in order*, and the order
/// is the entire reason it exists.
type SaveJob = Box<dyn FnOnce() + Send>;

/// The one thread every auto-save write happens on.
///
/// One thread and one queue, not a thread per sweep, and ordering is why. A
/// sweep, the next sweep and a `:w` all name the same recovery copy: the write
/// queued last has to be the one that lands, and a `remove_file` racing a write
/// of the same file can leave a copy the save already superseded sitting there
/// looking newer than the file — which is exactly what [`recovery_against`]
/// reads as "there is something to recover". Threads spawned per sweep race;
/// one thread draining a FIFO cannot.
///
/// Started on first use, so a session that never modifies anything never spawns
/// it, and never joined — see the `_exit` at the end of `main`, which runs no
/// destructors. [`autosave_flush`] is how the exit path waits for the backlog
/// instead.
///
/// ponytail: unbounded queue. The ceiling is a disk that cannot keep up with a
/// sweep every thirty seconds, which would grow the backlog by a buffer's text
/// at a time; the upgrade is a `bounded(1)` channel and `try_send`, dropping a
/// sweep the previous one has not finished — safe precisely because the next
/// sweep carries the same text thirty seconds later.
static AUTOSAVE: std::sync::OnceLock<Sender<SaveJob>> = std::sync::OnceLock::new();

pub(crate) fn autosave_queue(job: impl FnOnce() + Send + 'static) {
    let tx = AUTOSAVE.get_or_init(|| {
        let (tx, rx) = crossbeam_channel::unbounded::<SaveJob>();
        std::thread::spawn(move || {
            for job in rx {
                job();
            }
        });
        tx
    });
    // Silent if the thread is gone, for the same reason the write itself is:
    // there is nothing a person mid-sentence can do about it.
    let _ = tx.send(Box::new(job));
}

/// Wait for the queue to be empty. One line at the end of `main`, and it buys
/// back the only thing moving the writes off-thread cost: before this change a
/// sweep was finished by the time the loop went round again, so quitting could
/// not drop one. A job that sends back when it runs is the whole mechanism —
/// the queue is FIFO, so hearing from *this* one means every write ahead of it
/// has already happened.
///
/// A no-op when nothing was ever queued: `get` rather than `get_or_init`, so
/// quitting a session that modified nothing does not start a thread in order to
/// wait for it.
pub(crate) fn autosave_flush() {
    let Some(tx) = AUTOSAVE.get() else { return };
    let (done, wait) = crossbeam_channel::unbounded();
    let ack: SaveJob = Box::new(move || {
        let _ = done.send(());
    });
    if tx.send(ack).is_ok() {
        let _ = wait.recv();
    }
}

/// The auto-save copy of `path`, if there is one *and* it is newer than the
/// file. An older copy is one the last real save already superseded, and
/// offering it would be offering to go backwards.
pub(crate) fn recovery_for(path: &Path) -> Option<PathBuf> {
    recovery_against(path, std::fs::metadata(path).ok()?.modified().ok()?)
}

/// The half of [`recovery_for`] that does not do the `stat`.
///
/// Split out for a remote file, whose mtime arrived over ssh with the rest of
/// its metadata — asking this machine about it answers `None`, which is how a
/// remote buffer came to auto-save faithfully and never offer the copy back.
pub(crate) fn recovery_against(path: &Path, on_disk: std::time::SystemTime) -> Option<PathBuf> {
    let copy = autosave_file(path)?;
    let saved = std::fs::metadata(&copy).ok()?.modified().ok()?;
    (saved > on_disk).then_some(copy)
}

/// Drop the recovery copy once the real file holds the same text. Emacs does
/// this too — a stale `#file#` left behind is a recovery prompt for an edit
/// that was already saved.
pub(crate) fn autosave_forget(buffer: &zemacs_core::Buffer) {
    if let Some(path) = autosave_path(buffer) {
        autosave_drop(path);
    }
}

/// Delete a recovery copy, behind whatever is already queued for it.
///
/// Both callers go through here rather than calling `remove_file` themselves,
/// and that is not tidiness: a sweep a moment ago may still be holding this
/// file's text, and a delete that overtook it would put the copy *back* — newer
/// than the file the save just wrote, which is the one state that makes zemacs
/// offer to recover text it has already saved.
pub(crate) fn autosave_drop(path: PathBuf) {
    autosave_queue(move || {
        let _ = std::fs::remove_file(path);
    });
}

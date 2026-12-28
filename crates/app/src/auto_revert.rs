//! Auto-revert: the sweep that makes a buffer follow its file when it changes
//! on disk, its period, and `revert-buffer`.

use super::*;

// --- auto-revert ---------------------------------------------------------
//
// `global-auto-revert-mode` is on in the config: a file that moved underneath
// the editor — `git checkout`, a formatter, the other end of a rebase, and now
// a coding agent halfway through a refactor — should be what is on screen, not
// what used to be.
//
// # Polled, and why not watched
//
// This used to be one `stat` on the live buffer every five seconds, which was
// the right size for "a formatter ran". It is the wrong size for an agent: it
// writes six files in a burst, five of which you are not looking at, and
// finding out one buffer switch at a time is not "quickly". So the sweep is now
// *every* buffer with a file behind it, four times a second.
//
// `notify` was the obvious alternative and is not used, for three reasons that
// are about this problem rather than about dependencies in general:
//
//  1. On macOS `notify` is FSEvents, which reports *directories* and coalesces
//     on its own latency window. Learning that a directory changed still leaves
//     you stat-ing the file to find out whether *this* buffer's file did — so
//     the watcher does not remove the syscall, it removes the loop around it.
//  2. The loop it removes is small. N is the number of open buffers — tens, not
//     thousands — so this is a few dozen `stat`s per tick against a page cache
//     that already has every one of those inodes hot. The measurable cost of
//     the old five-second version was zero; this is twenty times as much of
//     zero.
//  3. What it would add is a background thread, a per-platform backend, and a
//     second source of truth about when a file changed — next to the two
//     safety properties below, which are the whole reason this code is
//     careful. Those properties are tested; re-deriving them on the far side of
//     a channel is how you lose one.
//
// The condition for changing the answer is a real one and worth writing down:
// if a project ever opens hundreds of buffers, or if any of them lives on a
// filesystem where `stat` is a network round trip (`crates/tramp`), the sweep
// stops being free and a watcher — or simply a longer interval for remote
// paths — earns itself.
//
// Two safety properties survive from the five-second version, and both are the
// point rather than details:
//
//  - a *modified* buffer is never silently clobbered; it gets one message and
//    keeps its text;
//  - the comparison is on *content*, not only on the mtime, so the buffer that
//    just saved a file does not revert itself.

/// Four times a second. Fast enough that an agent's edit is on screen before
/// you have finished reading the line it changed, and slow enough that it is
/// still a rounding error next to a frame.
pub(crate) const REVERT_EVERY: Duration = Duration::from_millis(250);

/// How long without input before a focused window stops counting as somebody
/// looking, for the revert sweep. Long enough that reading a diff is not idle.
pub(crate) const IDLE_AFTER: Duration = Duration::from_secs(10);

/// The revert period for a window that is or is not `focused` and has had no
/// input for `idle`. See [`App::revert_every`].
pub(crate) fn revert_period(focused: bool, idle: Duration) -> Duration {
    match focused && idle < IDLE_AFTER {
        true => REVERT_EVERY,
        false => REVERT_EVERY * 4,
    }
}

impl Revert {
    /// One `stat` per open file, and a read only where the stamp moved.
    pub(crate) fn poll(&mut self, editor: &mut Editor) {
        // A dired listing's `path` is a directory and a magit status is a
        // rendered view. Neither has a file behind it that could be newer, and
        // both already refresh on their own verbs. Collected first because the
        // revert below needs `editor` mutably.
        let watched: Vec<(zemacs_core::BufferId, PathBuf)> = editor.buffers()
            .filter(|b| !b.kind.is_generated())
            // A film has no text to compare, and one being recorded or rendered
            // is written to all the time: four readings a second of the whole of
            // it. `g r` plays it as it is now.
            .filter(|b| b.video.is_none())
            .filter_map(|b| b.path.clone().map(|p| (b.id, p)))
            // The condition this header named, arrived. A remote buffer's
            // `stat` is an ssh round trip, and this sweep is four a second per
            // open file — so a remote file is not swept at all, and one that
            // moves under you is noticed when you next open it. ponytail: the
            // upgrade is a second, much slower timer going through the tramp
            // worker, where the answer arrives as a reply rather than as a
            // syscall — which is a different `check` and not a longer interval
            // on this one.
            .filter(|(_, p)| tramp::parse(&p.to_string_lossy()).is_none())
            .collect();
        let also = self.also.iter().map(PathBuf::as_path);
        self.watch.sync(&watched.iter().map(|(_, p)| p.as_path()).chain(also).collect::<Vec<_>>());

        for (id, path) in watched {
            self.check(editor, id, &path);
        }

        // Forget files nothing has open any more, so a long session's map does
        // not grow by every file ever visited. Cheap: it is the same length as
        // the sweep that just ran.
        self.seen.retain(|path, _| {
            editor.buffers().any(|b| b.path.as_deref() == Some(path.as_path()))
        });
    }

    fn check(&mut self, editor: &mut Editor, id: zemacs_core::BufferId, path: &Path) {
        let Ok(stamp) = std::fs::metadata(path).and_then(|m| m.modified()) else {
            // Gone, or unreadable. Emacs keeps the buffer and stays quiet until
            // you try to save it; so do we, because the text on screen has just
            // become the only copy and throwing it away would be the one
            // unrecoverable move available here.
            return;
        };
        // `get_mut` before `insert`, so the case this sweep is almost always in
        // — a file nobody has touched — costs a hash lookup and no allocation.
        // Inserting first would clone the path four times a second per open
        // file for as long as the session lives, to overwrite a stamp with
        // itself.
        match self.seen.get_mut(path) {
            Some(seen) if *seen == stamp => return, // untouched since last look
            Some(seen) => *seen = stamp,           // moved — worth a read
            // First sight is worth a read too, and this used to return here.
            // The buffer was filled by `open_file`, and *this* stat can already
            // be newer than that: a file rewritten inside the sweep's own
            // interval — which is where an agent editing the file you just
            // opened lands — was recorded as the baseline and compared against
            // nothing, so the buffer sat permanently out of step with a file
            // this loop would never look at again. It costs one read of a file
            // that is almost always identical, and the content comparison below
            // is what makes that read free of consequence.
            None => {
                self.seen.insert(path.to_path_buf(), stamp);
            }
        }

        let Some(buffer) = editor.buffer_by_id(id) else {
            return;
        };
        // The one thing a revert must never do. `insert` above already recorded
        // the new stamp, so this is said once per external change rather than
        // four times a second until you deal with it.
        //
        // Saving over the newer file afterwards is what `save_file`'s own guard
        // asks about — this message and that question are the two halves of the
        // same event, and the stamp deliberately left stale here is what the
        // question is asked from.
        // The file is the very version this buffer was read from or last
        // saved as, so nothing changed underneath it. First sight lands here:
        // without this, an edit made before the sweep's first look at a file
        // just opened — `C-c C-c` on an org heading inside 250 ms — was told
        // the untouched file had "changed on disk". It is also what lets a
        // codec buffer, whose text never equals its file, recognise its own
        // save.
        if buffer.visited == Some(stamp) {
            return;
        }
        if buffer.modified {
            editor.apply(EditorCommand::Message(format!(
                "{} changed on disk — not reverted, this buffer has unsaved changes",
                display_path(path)
            )));
            return;
        }
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        // A save moves the mtime too, and this is what stops `:w` reverting the
        // buffer that just wrote the file: the text is identical, so there is
        // nothing to do. It costs one read of a file that genuinely changed, and
        // it makes a bare `touch` a no-op — which is the honest answer, since
        // nothing about the document moved.
        if text == buffer.text.to_string() {
            // Nothing moved, so the buffer is still in sync and the save prompt
            // has nothing to warn about. Said here as well as in `revert`
            // because `touch` reaches this arm and not that one, and a stamp
            // left stale would ask "changed on disk — save anyway?" about a
            // change that did not alter a byte.
            let stamp = disk_stamp(path);
            if let Some(buffer) = editor.buffer_by_id_mut(id) {
                buffer.visited = stamp;
            }
            return;
        }
        revert(editor, id, path, &text);
    }
}

/// `M-x revert-buffer` — take what is on disk, on purpose.
///
/// The manual half of the sweep below. That half refuses exactly one case, and
/// refusing it is the right default: a buffer with unsaved changes is never
/// silently clobbered, so a file rewritten underneath one is announced and left
/// alone. The announcement is easy to miss and there was no way to say "take it
/// anyway" — which is the state you are in when an agent edits the file you are
/// sitting in, and the edit does not appear.
///
/// So the guard is a question rather than a refusal. `Save::Guarded` asks it,
/// `Save::Forced` is the answer coming back — the same two-step, and the same
/// `Confirmed` wrapper, that `save_file` uses for "changed on disk — save
/// anyway?", because this is that question from the other side.
///
/// An unmodified buffer skips it: there is nothing to lose, and the whole point
/// is to be quicker than waiting out the sweep.
pub(crate) fn revert_visited(editor: &mut Editor, guard: Save) {
    let Some(path) = editor.buffer.path.clone() else {
        editor.apply(EditorCommand::Message(
            "no file behind this buffer to revert from".into(),
        ));
        return;
    };
    if guard == Save::Guarded && editor.buffer.modified {
        let question = format!(
            "{} has unsaved changes — reread from disk anyway?",
            display_path(&path)
        );
        editor.confirm(&question, EditorCommand::Confirmed(Box::new(EditorCommand::RevertBuffer)));
        return;
    }
    let Ok(text) = std::fs::read_to_string(&path) else {
        editor.apply(EditorCommand::Message(format!(
            "cannot read {}",
            display_path(&path)
        )));
        return;
    };
    if text == editor.buffer.text.to_string() {
        // Said rather than done, because "nothing happened" and "it worked" look
        // identical on screen and only one of them means the file you were
        // waiting for has landed.
        editor.apply(EditorCommand::Message(format!(
            "{} is already what is on disk",
            display_path(&path)
        )));
        return;
    }
    let id = editor.buffer.id;
    revert(editor, id, &path, &text);
}

/// Replace buffer `id`'s text with what is on disk, keeping point where it was.
///
/// Through `Editor::revert_buffer` rather than by assigning `buffer.text`:
/// `splice` is the only thing that moves markers and overlays, and reaching
/// around it is exactly how a marker comes to name an offset in a document that
/// no longer exists. It also works on a buffer that is *not* live, which is what
/// lets an agent's whole burst of edits land at once instead of one buffer
/// switch at a time.
fn revert(editor: &mut Editor, id: zemacs_core::BufferId, path: &Path, text: &str) {
    if !editor.revert_buffer(id, text) {
        return;
    }
    // The buffer now holds the file's text; a codec turns it back into what
    // the buffer shows.
    if let Some(codec) = editor.buffer_by_id(id).and_then(|b| b.codec.clone()) {
        editor.pending_lisp.push(format!(
            "({codec} :load {id} {})",
            zemacs_core::query::lisp_string(&path.to_string_lossy())
        ));
    }
    // Permissions travel with the content — a `chmod +x` between saves shows up
    // in the modeline instead of going stale there.
    let mode = file_mode(path);
    // And so does the stamp: this buffer has just taken the file's own text, so
    // it is back in sync and a later `:w` has nothing to ask about. Without
    // this, every auto-revert would arm the save prompt for the next save.
    let stamp = disk_stamp(path);
    if let Some(buffer) = editor.buffer_by_id_mut(id) {
        buffer.file_mode = mode;
        buffer.visited = stamp;
    }
    // Loud, because the text changed without anyone typing — and louder still
    // for a buffer you are not looking at, which is the only notice you get.
    // ponytail: no checkpoint, so `u` restores the last thing *you* did rather
    // than the pre-revert text. Emacs discards the undo list here outright; this
    // keeps it, which is the more forgiving of the two and costs nothing.
    editor.apply(EditorCommand::Message(format!(
        "reverted {} — it changed on disk",
        display_path(path)
    )));
}

impl App {
    /// How often to ask the filesystem whether an open file changed underneath.
    ///
    /// [`REVERT_EVERY`] while somebody is looking; a quarter of that otherwise.
    /// Not "off": an agent editing your files while you read the diff in
    /// another window is exactly what this sweep is for, and a second of delay
    /// keeps that working while a laptop nobody is typing at stops asking the
    /// disk four times a second forever. Coming back to the window sweeps
    /// immediately — see the `FocusGained` arm.
    ///
    /// "Looking" is a focused window *and* input within [`IDLE_AFTER`]: a
    /// focused editor left on screen overnight is nobody looking too, and was
    /// the one idle state still ticking four times a second. The first key back
    /// sweeps at once, because `last_revert` is by then already older than the
    /// fast period.
    ///
    /// With the kqueue watcher running, a change sweeps the moment it happens
    /// and this timer is only the backstop: it re-arms files opened or replaced
    /// since, and catches what a watch cannot see (a network volume). A second
    /// is how long a file just opened can go unwatched.
    pub(crate) fn revert_every(&self) -> Duration {
        match self.revert_watch.watch.active() {
            true => REVERT_EVERY * 4,
            false => revert_period(self.focused, self.last_input.elapsed()),
        }
    }
}

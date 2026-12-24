//! Files on this machine: opening one (and a grep hit), saving with its
//! guards, the atomic write and numbered backups, and the recent-files list.

use super::*;

// --- file effects --------------------------------------------------------

/// `@init` is the sentinel the dashboard's "Edit configuration" item uses —
/// the core has no idea where the config lives, this layer does.
pub(crate) fn open_file(editor: &mut Editor, path: &Path, init_path: &Path, remote: &mut Remote) {
    let path = if path == Path::new("@init") {
        init_path.to_path_buf()
    } else {
        path.to_path_buf()
    };
    // `/ssh:user@host:/etc/nginx.conf`. `None` is every other name there has
    // ever been, and getting it is one `memcmp` against `/ssh:` — see
    // [`Remote`] for why the remote half cannot happen on this line.
    if let Some(there) = tramp::parse(&path.to_string_lossy()) {
        remote.open(editor, there, None);
        return;
    }
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let lang = zemacs_syntax::language_for_path(&path);
            let shown = display_path(&path);
            editor.load(&text, Some(path.clone()), lang);
            editor.buffer.file_mode = file_mode(&path);
            // The buffer and the file agree as of now, which is what a later
            // `:w` compares against to find out whether anyone else has been in.
            editor.buffer.visited = disk_stamp(&path);
            editor.apply(EditorCommand::Message(match recovery_for(&path) {
                // Deliberately does not load it: the disk file is what was
                // asked for, and silently showing different text is worse than
                // one loud line. The copy is a plain file at a printable path,
                // so recovering is `:e` on the name in this message —
                // ponytail: a `recover-file` verb when that gets old.
                Some(copy) => format!("opened {shown} — newer auto-save at {}", copy.display()),
                None => format!("opened {shown}"),
            }));
            remember_recent(&path);
            project_remember(&path);
        }
        // Not text. A picture, most likely — and drawing one is Lisp's: the
        // buffer holds the file's name, read-only, and `image-mode` (picked by
        // extension in `modes/library.lisp`) hangs the decoded image over it.
        // A binary that is not a picture opens the same way and shows its name,
        // which beats the "stream did not contain valid UTF-8" it used to say.
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
            let shown = display_path(&path);
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| shown.clone());
            editor.load(&name, Some(path.clone()), None);
            editor.apply(EditorCommand::SetReadOnly(true));
            editor.buffer.visited = disk_stamp(&path);
            editor.apply(EditorCommand::Message(format!("opened {shown}")));
            remember_recent(&path);
        }
        // A name with nothing behind it yet, in a directory that is there: a
        // new file, as `vim notes.txt` and Emacs' `find-file` both read it. The
        // buffer is empty and nothing touches the disk until the first save.
        // A missing *directory* stays an error — that is a typo far more often
        // than a plan, and the save would fail on it anyway.
        Err(e)
            if e.kind() == std::io::ErrorKind::NotFound
                && path.parent().is_some_and(Path::is_dir) =>
        {
            let lang = zemacs_syntax::language_for_path(&path);
            let shown = display_path(&path);
            editor.load("", Some(path.clone()), lang);
            editor.apply(EditorCommand::Message(format!("{shown} (new file)")));
        }
        Err(e) => editor.apply(EditorCommand::Message(format!(
            "{}: {e}",
            display_path(&path)
        ))),
    }
}

/// Open the file a ripgrep hit names and put the cursor on its line — on the
/// match itself when `pattern` is the search that found it.
///
/// The hit is `path:line:text`, so it is split from the *left* twice and no
/// further — a match whose text contains a colon is the common case, not an
/// edge one.
///
/// The column is found again in the opened line rather than carried in the
/// row: the row is the line trimmed, and `path:line:text` is a format `xref`
/// and `find-file-at` share that a fourth field would break for both.
/// ponytail: a remote hit lands on the line only — its text arrives frames
/// from now, and the pattern would have to ride the request as the line does.
pub(crate) fn open_at(
    editor: &mut Editor,
    root: &Path,
    hit: &str,
    pattern: Option<&str>,
    init_path: &Path,
    remote: &mut Remote,
) {
    let mut parts = hit.splitn(3, ':');
    let (Some(path), Some(line)) = (parts.next(), parts.next()) else {
        editor.apply(EditorCommand::Message(format!("not a match: {hit}")));
        return;
    };
    // Relative, because ripgrep ran with the project root as its directory.
    let file = root.join(path);
    // A remote project's hit is a remote file, which arrives frames from now:
    // the line travels with the request and is applied when the text lands,
    // rather than to whatever buffer is live at this instant.
    if let Some(there) = tramp::parse(&file.to_string_lossy()) {
        remote.open(editor, there, line.parse().ok());
        return;
    }
    open_file(editor, &file, init_path, remote);
    if let Ok(line) = line.parse::<usize>() {
        goto_hit_line(editor, line);
        // `PATH:LINE:COL` and no text after it, as a compiler says it and a server's
        // answer is put.
        if let Some(col) = parts.next().and_then(|t| t.parse::<usize>().ok()) {
            let b = &mut editor.buffer;
            let (row, _) = b.cursor_line_col();
            b.cursor = (b.line_start(row) + col.saturating_sub(1)).min(b.line_end(row));
            return;
        }
        let b = &mut editor.buffer;
        let (row, _) = b.cursor_line_col();
        let (start, end) = (b.line_start(row), b.line_end(row));
        let found = pattern.and_then(|p| {
            zemacs_core::grep_spans(p, &b.slice_string(start, end)).first().copied()
        });
        if let Some((col, _)) = found {
            b.cursor = start + col;
        }
    }
}

/// ripgrep counts from 1. A hit for a file that changed under us lands on
/// the last line rather than refusing to open it at all.
pub(crate) fn goto_hit_line(editor: &mut Editor, line: usize) {
    let target = line.saturating_sub(1).min(editor.buffer.len_lines());
    editor.buffer.move_to_line_col(target, 0);
    editor.buffer.cursor = editor.buffer.first_non_blank(target);
}

/// Whether `save_file` still has to ask about a file that moved underneath it.
///
/// `Forced` is only ever produced by answering the question, so the check
/// cannot be skipped by accident — see [`EditorCommand::Confirmed`].
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Save {
    Guarded,
    Forced,
}

pub(crate) fn save_file(editor: &mut Editor, path: Option<PathBuf>, guard: Save, remote: &mut Remote) {
    write_buffer(editor, path, guard, remote, None)
}

/// A codec's answer to the `:save` [`save_file`] asked it: the file's text, for
/// the buffer that asked. Refused rather than written into another buffer's
/// name if the live buffer changed in the turn between question and answer.
pub(crate) fn save_text(
    editor: &mut Editor,
    buffer: zemacs_core::BufferId,
    path: PathBuf,
    text: String,
    at: u64,
    remote: &mut Remote,
) {
    editor.codec_saves = editor.codec_saves.saturating_sub(1);
    // The codec's way of saying it could not make the file, having said why.
    if path.as_os_str().is_empty() {
        return;
    }
    if editor.buffer.id != buffer {
        editor.apply(EditorCommand::Message(format!(
            "{}: not saved — another buffer came forward first; save again",
            display_path(&path)
        )));
        return;
    }
    // Forced: the changed-on-disk question was put before the codec was asked.
    write_buffer(editor, Some(path), Save::Forced, remote, Some(text));
    // Typed between the question and this answer: in the buffer, not the file.
    if editor.buffer.change_count() != at {
        editor.buffer.modified = true;
    }
}

/// [`save_file`], with `text` standing in for the buffer's own when a codec
/// has already turned the buffer into its file. `None` on a codec buffer is the
/// moment to ask for that text instead of writing.
fn write_buffer(editor: &mut Editor, path: Option<PathBuf>, guard: Save, remote: &mut Remote, text: Option<String>) {
    // A dired buffer's `path` is the *directory* it lists, and a magit buffer's
    // text is a rendered status. Writing either would overwrite something real
    // with a screenshot of a view.
    // A read-only claim is the same refusal: `image-mode` holds a picture's
    // *name* in the buffer, and `:w` would replace the picture with it.
    if editor.buffer.read_only() != zemacs_core::ReadOnly::No {
        let name = editor.buffer.name();
        editor.apply(EditorCommand::Message(format!("{name} is not a file")));
        return;
    }
    let Some(target) = path.or_else(|| editor.buffer.path.clone()) else {
        editor.apply(EditorCommand::Message("no file name — use :w <path>".into()));
        return;
    };
    // Is this the file the buffer is already visiting, or a save-as? Almost
    // everything below turns on the difference.
    let visiting = editor.buffer.path.as_ref() == Some(&target);

    // Emacs' `save-buffer`: nothing to write means nothing is written. A save
    // that always writes moves the mtime of every file you look at, which is
    // what `make`, a file watcher and a git status all read as a change — and
    // it costs you the backup of the last version that *was* different, since
    // `backup` copies whatever is there now.
    //
    // Only when it is this buffer's own file. `:w <elsewhere>` is a save-as and
    // the whole point of one is to produce a file that is not there yet, so
    // "unmodified" says nothing about whether the target needs writing.
    if visiting && !editor.buffer.modified {
        editor.apply(EditorCommand::Message(format!(
            "{}: no changes need to be saved",
            display_path(&target)
        )));
        return;
    }

    // `*scratch*` is a *named, permanent* buffer you come back to, so naming it
    // after a file is the one save-as that must not consume the buffer it
    // saves. It duplicates instead: the file gets an ordinary buffer of its own
    // and the scratchpad stays a scratchpad, with its text, its undo and its
    // name. Every other pathless buffer — `*untitled*` — is named in place,
    // which is what Emacs' `write-file` does and is right for a buffer whose
    // name was only ever a placeholder.
    let duplicating = editor.buffer.kind == BufferKind::Scratch && !visiting;
    // The duplicate needs somewhere to land, and a buffer already visiting this
    // file is not it: `Editor::load` would switch to *that* buffer rather than
    // adopt the text, and stamping it saved would leave a buffer claiming to
    // hold a file it does not. Refused whole rather than half-done — writing
    // the file and then failing to duplicate would leave the open buffer
    // silently stale against a disk that had moved under it.
    if duplicating
        && editor
            .buffers()
            .any(|b| b.id != editor.buffer.id && b.path.as_ref() == Some(&target))
    {
        editor.apply(EditorCommand::Message(format!(
            "{} is already open — switch to it and paste, or pick another name",
            display_path(&target)
        )));
        return;
    }

    // Emacs' "has changed since visited; save anyway?". Only for the file this
    // buffer is actually visiting: `:w somewhere-else` is a save-as, and the
    // stamp on record describes the *original*, so comparing the two would be
    // asking about the wrong file.
    if guard == Save::Guarded && visiting {
        if let (Some(seen), Some(now)) = (editor.buffer.visited, disk_stamp(&target)) {
            if seen != now {
                let shown = display_path(&target);
                let question = format!("{shown} changed on disk — save anyway?");
                editor.confirm(
                    &question,
                    EditorCommand::Confirmed(Box::new(EditorCommand::SaveFile(Some(target)))),
                );
                return;
            }
        }
    }
    // The scratchpad forks into two buffers here, above the local/remote fork
    // so that both kinds of file get it, and above the write so that a write
    // which fails leaves a buffer holding the text and the name — which is
    // exactly the state visiting a file that does not exist yet puts you in,
    // and the state a second `:w` can finish from.
    //
    // `Editor::load` is the whole of it: it stacks the outgoing buffer into the
    // buffer list rather than discarding it, adopts the text into a fresh one,
    // and sets the kind to `Text` — so the scratchpad keeps its own undo
    // history and its own name while the file gets a buffer with none of a
    // scratchpad's properties. Marked modified until the write says otherwise;
    // `load` reasonably assumes what it adopted is on disk, and here it is not
    // yet.
    if duplicating {
        let language = zemacs_syntax::language_for_path(&target);
        let text = editor.buffer.text.to_string();
        editor.load(&text, Some(target.clone()), language);
        editor.buffer.modified = true;
    }
    // The fork, and it is *here* rather than in `dispatch` so that everything
    // above is asked once for both kinds of file: the refusal to write a
    // rendered view, `:w <path>` as a save-as, and the changed-on-disk
    // question. That last one self-disables for a remote name, because
    // `disk_stamp` is a local `stat` and answers `None` — which is the honest
    // answer and the affordable one; asking it properly is a round trip per
    // save. Below is the local half and nothing in it means anything off this
    // machine — see [`Remote`] for what a remote save does instead.
    // Below every question, so a notebook gets all of them, and above the
    // write, which is what a rendering must never reach.
    if let (Some(codec), None) = (&editor.buffer.codec, &text) {
        let form = format!(
            "({codec} :save {} {})",
            editor.buffer.id,
            zemacs_core::query::lisp_string(&target.to_string_lossy())
        );
        editor.pending_lisp.push(form);
        editor.codec_saves += 1;
        return;
    }
    let text = text.unwrap_or_else(|| editor.buffer.text.to_string());
    if let Some(there) = tramp::parse(&target.to_string_lossy()) {
        remote.save(editor, there, text);
        return;
    }
    // Before the old contents stop existing. Taken here rather than inside
    // `write_file` so the two promises stay separable: one is about the write
    // not tearing, the other about the previous version surviving, and a test
    // for either should not have to arrange the other.
    backup(&target);
    match write_file(&target, &text) {
        Ok(()) => {
            editor.buffer.modified = false;
            editor.buffer.file_mode = file_mode(&target);
            editor.buffer.visited = disk_stamp(&target);
            if editor.buffer.path.is_none() {
                editor.buffer.language = zemacs_syntax::language_for_path(&target);
                editor.buffer.path = Some(target.clone());
                // The text did not change, but the *language* did, and the
                // highlight request is gated on the revision — without this,
                // `:w foo.rs` on a scratch buffer stays uncolored until the
                // next edit.
                editor.revision += 1;
            }
            remember_recent(&target);
            autosave_forget(&editor.buffer);
            // The same signal however the save was asked for: `:w`, `SPC f s`
            // and a menu never pass through Lisp's `save-file`.
            editor.pending_hooks.push("after-save-hook".into());
            editor.apply(EditorCommand::Message(format!(
                "wrote {} ({} bytes)",
                display_path(&target),
                text.len()
            )));
        }
        Err(e) => editor.apply(EditorCommand::Message(format!(
            "{}: {e}",
            display_path(&target)
        ))),
    }
}

// --- writing a file ------------------------------------------------------
//
// Two separate promises, and they fail in different ways, which is why they are
// two mechanisms rather than one.
//
// **The write must not tear.** `fs::write` truncates the target and then fills
// it, so a crash, a full disk or a killed process in between leaves a file that
// is neither the old text nor the new one. Auto-save does not cover this: it
// copies the *buffer* aside, and the thing that just became rubble is the file.
// So the text goes to a sibling temp file, is flushed to the platter, and is
// then `rename`d over the target — atomic within a filesystem, which reduces
// the outcomes to "the old file" or "the new file" and deletes "half of either"
// from the list.
//
// **The previous saved version must survive.** That is a different question —
// nothing tore, you simply want back what was there before — and no amount of
// care during the write answers it. Hence numbered backups, taken before the
// rename.

/// The file's modification time, or `None` if it cannot be stat'd. What
/// [`zemacs_core::Buffer::visited`] is compared against.
pub(crate) fn disk_stamp(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

/// Write `text` to `target` so that a crash can never leave it half-written.
///
/// ponytail: the directory entry is not itself fsync'd after the rename, so a
/// power cut in the instant after a save can still lose the *whole* save — but
/// never half of one, which is the property being bought here. `File::sync_all`
/// on the parent directory is the upgrade, and it costs a second syscall per
/// save. ponytail: `rename` also breaks a hard link, where Emacs would copy —
/// rare enough to name rather than solve, and the fix is
/// `backup-by-copying-when-linked`'s: write in place when `st_nlink > 1`.
pub(crate) fn write_file(target: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;

    // Follow a symlink rather than replacing it. `rename` swaps a *name*, so
    // without this a save over `~/.zshrc -> dotfiles/zshrc` would leave a real
    // file where the link had been and the repository untouched — the exact
    // opposite of the reason that link exists. `canonicalize` needs the file to
    // be there, so a file being created keeps the name it was given.
    let target = std::fs::canonicalize(target).unwrap_or_else(|_| target.to_path_buf());
    // Beside the target, never in a temp directory: `rename` is only atomic
    // within one filesystem, and `/tmp` is routinely a different one — which
    // would silently turn this back into a copy that can tear.
    let dir = target.parent().unwrap_or_else(|| Path::new("."));
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    // The pid keeps two zemacs processes saving the same file out of each
    // other's way. Two *frames* of one process cannot collide: saving happens
    // on the main thread, one command at a time.
    let tmp = dir.join(format!(".#{name}.zemacs{}#", std::process::id()));

    let write = || -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(text.as_bytes())?;
        // The whole point. Without it the rename can reach the disk before the
        // bytes do, and a power cut leaves an empty file under the right name —
        // which is worse than a torn one, because it looks fine.
        file.sync_all()?;
        // A fresh file is created at the umask's mercy, so a script's
        // executable bit — and anything else the file's own mode said — has to
        // be put back by hand. Nothing to restore for a file being created.
        if let Ok(meta) = std::fs::metadata(&target) {
            std::fs::set_permissions(&tmp, meta.permissions())?;
        }
        std::fs::rename(&tmp, &target)
    };
    let outcome = write();
    if outcome.is_err() {
        // The target has not been touched at this point — the rename is last —
        // so all that is left is not to litter the directory.
        let _ = std::fs::remove_file(&tmp);
    }
    outcome
}

/// How many past versions of a file to keep. The config keeps 20; so does this.
///
/// ponytail: a copy per *save*, not per session as Emacs does — so the twenty
/// are your last twenty saves rather than twenty points from whenever each
/// buffer was first written. Strictly the more useful of the two, and it costs
/// twenty times the file on disk. The condition for changing it is a real one:
/// if this is ever pointed at files big enough for that to matter, the fix is
/// Emacs' `buffer-backed-up` flag, not a smaller number.
pub(crate) const BACKUP_KEEP: usize = 20;

/// In `~/.zemacs.d/backup/` and not beside the file, for the reason
/// auto-save is not beside it either: a project tree must not grow litter that
/// its `.gitignore` has to know about. Same `!`-mangled naming, so the two
/// directories read the same way when you go looking by eye.
fn backup_dir() -> Option<PathBuf> {
    Some(config_dir()?.join("backup"))
}

/// Copy the current contents of `target` aside as the next numbered version.
///
/// Silent on every failure, like auto-save and `remember_recent`: the save
/// itself is about to report whether *it* worked, and a second line about the
/// backup directory in front of someone mid-sentence is noise. A file being
/// created has nothing to preserve and takes the same quiet path.
fn backup(target: &Path) {
    if let Some(dir) = backup_dir() {
        backup_into(&dir, target);
    }
}

/// The half of [`backup`] that does not need to know where backups live, which
/// is what lets a test point it at a directory of its own instead of at `$HOME`.
pub(crate) fn backup_into(dir: &Path, target: &Path) {
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let stem = format!("#{}#", target.to_string_lossy().replace('/', "!"));
    // Versions of *this* file, by number. Read fresh each save rather than
    // counted in memory, so the numbering survives a restart and a directory
    // somebody has pruned by hand.
    let mut versions: Vec<u32> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.strip_prefix(&stem)?
                .strip_prefix(".~")?
                .strip_suffix('~')?
                .parse()
                .ok()
        })
        .collect();
    versions.sort_unstable();

    let next = versions.last().copied().unwrap_or(0) + 1;
    if std::fs::copy(target, dir.join(format!("{stem}.~{next}~"))).is_err() {
        return;
    }
    // Oldest first, so a file saved for years keeps its last twenty saves
    // rather than the first twenty it ever had.
    let excess = (versions.len() + 1).saturating_sub(BACKUP_KEEP);
    for old in versions.into_iter().take(excess) {
        let _ = std::fs::remove_file(dir.join(format!("{stem}.~{old}~")));
    }
}

// --- recent files --------------------------------------------------------

fn recent_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(".local/share/zemacs/recent"))
}

pub(crate) fn read_recent() -> Vec<PathBuf> {
    let Some(file) = recent_path() else {
        return Vec::new();
    };
    std::fs::read_to_string(file)
        .unwrap_or_default()
        .lines()
        .map(PathBuf::from)
        // A remote name cannot be checked without an ssh round trip, and the
        // dashboard is drawn before the first frame — so it is trusted, and the
        // open reports if the host or the file has gone. Local entries keep
        // being pruned, which is what stops the list filling with deleted files.
        .filter(|p| p.exists() || tramp::parse(&p.to_string_lossy()).is_some())
        .collect()
}

/// Most-recent-first, deduplicated, capped. Failures are silent: a missing
/// recents file must never get between the user and their editor.
pub(crate) fn remember_recent(path: &Path) {
    let Some(file) = recent_path() else { return };
    // A tramp name is already absolute and already exact — `Display` is the
    // inverse of `parse` — and `canonicalize` would ask *this* machine about a
    // file on another one, fail, and drop it. Which is why remote files reached
    // this list exactly never before the check was here.
    let canonical = match tramp::parse(&path.to_string_lossy()) {
        Some(_) => path.to_path_buf(),
        None => match path.canonicalize() {
            Ok(p) => p,
            Err(_) => return,
        },
    };
    let mut list = vec![canonical.clone()];
    list.extend(read_recent().into_iter().filter(|p| *p != canonical));
    list.truncate(RECENT_LIMIT);

    let body: String = list
        .iter()
        .map(|p| format!("{}\n", p.display()))
        .collect();
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(file, body);
}

/// Unix mode bits of `path`, for the modeline. `None` for anything that cannot
/// be stat'd, which is one fewer thing on the strip rather than an error.
/// Record the project a freshly opened file belongs to, so the switcher's
/// history is a by-product of use rather than something to curate.
pub(crate) fn project_remember(path: &Path) {
    if let Some(found) = zemacs_project::find(path) {
        zemacs_project::remember(&found.root);
    }
}

pub(crate) fn file_mode(path: &Path) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).ok().map(|m| m.permissions().mode())
}

/// `~`-shortened, for anything the user reads.
pub(crate) fn display_path(path: &Path) -> String {
    let full = path.display().to_string();
    match std::env::var_os("HOME") {
        Some(home) => {
            let home = home.to_string_lossy();
            match full.strip_prefix(home.as_ref()) {
                Some(rest) => format!("~{rest}"),
                None => full,
            }
        }
        None => full,
    }
}

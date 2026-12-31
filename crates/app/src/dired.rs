//! The dired half that needs the filesystem, mirroring [`crate::magit`].
//!
//! `zemacs-core` knows the verbs and the buffer kind; `zemacs-dired` knows
//! `std::fs`. This is the seam: which files there are, which are marked, what a
//! verb does to them, and whether the user has to be asked first.
//!
//! **What a listing looks like is not here.** `runtime/modes/dired.lisp` draws
//! it: this parks the files on [`Editor::listing`], asks for a drawing, and
//! reads back only the *key* of the row the cursor is on, which is a file's
//! number. Until that Lisp has loaded, and in an image that never loads it, a
//! plain page of names is drawn from here ([`Dired::plain`]), so `zemacs .` has
//! something in it at once and dired works without a config.
//!
//! Marks live here rather than on the page, because they outlive it: they are
//! by path, so they survive a re-list, a sort and a page drawn another way. But
//! a verb acts only on marks that are *on the page* ([`Dired::shown`]). A file a
//! filter has hidden must not be deleted by a `D` that cannot be seen to mean it.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::SystemTime;

use anyhow::Context;
use zemacs_dired as dired;
use zemacs_core::{
    BufferId, BufferKind, Editor, EditorCommand, FileRow, HlKind, Listing, PageCell, PageCursor, PageRow, PromptKind,
};
use zemacs_git as git;
use zemacs_tramp as tramp;

#[derive(Default)]
pub struct Dired {
    dir: Option<PathBuf>,
    /// Set exactly when `dir` names a machine that is not this one. The two are
    /// kept in step by [`Dired::go`] and nowhere else, so every read of `dir`
    /// below is still "the directory on screen" and only the *listing* forks.
    remote: Option<tramp::RemotePath>,
    /// What came back over ssh, by the directory it is of: the one on screen, and
    /// any that was opened in place under it.
    ///
    /// Kept because marking a file, inverting the marks and toggling dotfiles
    /// all draw the page again, and over a network each of those must not be a
    /// round trip. A *fetch* is a separate, explicit step — `open`, `enter`, `up`
    /// and the `refresh` verb — and everything else is drawn from here.
    remote_entries: HashMap<String, Vec<tramp::RemoteEntry>>,
    /// The buffer the listing is in; 0, the dashboard's, before there is one.
    buffer: BufferId,
    /// Every file there is to draw: the directory's, and after each directory
    /// opened in place, that one's.
    files: Vec<File>,
    /// How many dotfiles were left out.
    concealed: usize,
    /// The number each path goes by on a page.
    ///
    /// ponytail: never emptied, so a session keeps a path per file it has ever
    /// listed. That is what makes a number safe to act on: it is never given to
    /// another file. A hundred thousand files are about ten megabytes; numbers
    /// per listing, and a page that says which listing it is of, is the upgrade.
    ids: HashMap<PathBuf, i64>,
    /// Directories whose files are listed below them.
    open: HashSet<PathBuf>,
    /// Marks by path, so they survive a re-list.
    marks: HashMap<PathBuf, char>,
    show_hidden: bool,
    version: u64,
    /// Lisp has said that it draws listings.
    lisp: bool,
    /// Set when there is something new to draw; the app drains it and calls
    /// Lisp, which is what owns the image.
    pub want_draw: bool,
    /// The page in the buffer is of another directory, or there is none.
    moved: bool,
    /// Where the next page puts the cursor.
    cursor: PageCursor,
    /// ...and the file it is to be on, when that is known by name only: the
    /// directory `up` came out of, a file just made.
    focus: Option<PathBuf>,
    /// Extensions a config opens in a way of its own, `.mp4`.
    openers: HashSet<String>,
    /// Set when `RET` lands on one of those.
    pub open_with: Option<PathBuf>,
    /// Each directory read from this disk, and when it said it last changed.
    stamps: Vec<(PathBuf, Option<SystemTime>)>,
    /// How wide the page was drawn, in characters.
    width: usize,
    /// The listing had the keyboard last frame.
    attended: bool,
    git: Git,
    /// A rename/copy/mkdir waiting on the prompt the user is typing into.
    pending: Option<Asked>,
    /// The verb a delete was asked about, and the files the question named: what
    /// a `yes` deletes, and all it deletes. Worked out again at the `yes`, they
    /// would be whatever is marked or under the cursor by then, and the page
    /// keeps up with the disk, with Lisp and with the mouse while a question is
    /// open.
    doomed: Option<(String, Vec<PathBuf>)>,
    /// Set when `RET` lands on a file; the app drains it and opens the file,
    /// since opening a buffer is its job rather than dired's.
    pub open_file: Option<PathBuf>,
    /// Set when a remote directory needs fetching. Same shape as `open_file`
    /// and for the same reason: dired owns no ssh worker, so it asks.
    pub want_list: Vec<tramp::RemotePath>,
    /// Remote *writes* waiting to be sent, oldest first — the same ask as
    /// [`Dired::want_list`], for everything that is not a listing.
    ///
    /// A `Vec` rather than an `Option` because `x` over four flagged files is
    /// four `rm`s: a [`tramp::Op`] names one path. The worker is one thread and
    /// answers in the order it was asked, so a `want_list` drained behind these
    /// is the directory *after* the writes rather than a race against them.
    pub want_op: Vec<tramp::Op>,
    /// The delete in flight: which answers are still owed, and how it has gone
    /// so far.
    ///
    /// [`Self::remove_all`] used to count inside its own loop, because the loop
    /// and the round trips were the same thing. Over the worker the answers
    /// land a frame apart, so the count has to outlive it — and "deleted 3,
    /// failed 1" stays one sentence rather than becoming four.
    deleting: Option<Deleting>,
}

/// One file: what the disk says, the number it goes by, and the number of the
/// directory it was opened in place under, 0 at the top.
///
/// `..` and `.` are here as well, since they are rows, and are not files: their
/// numbers are negative, and [`Dired::file_at_cursor`] never answers one.
struct File {
    id: i64,
    parent: i64,
    entry: dired::Entry,
}

/// What git says about the listing's files, asked on a thread of its own: a
/// status is some milliseconds in a small repository and a second in a big one.
#[derive(Default)]
struct Git {
    /// The directory the rest is about.
    dir: PathBuf,
    said: git::Under,
    answer: Option<Receiver<Option<git::Under>>>,
    /// Asked for again while one was running, so the answer to that is stale.
    again: bool,
}

impl Git {
    fn ask(&mut self, dir: &Path) {
        if self.dir != dir {
            (self.dir, self.said) = (dir.to_path_buf(), git::Under::default());
        }
        if self.answer.is_some() {
            self.again = true;
            return;
        }
        let (tell, answer) = std::sync::mpsc::channel();
        let dir = dir.to_path_buf();
        let spawned = std::thread::Builder::new().name("zemacs-dired-git".into()).spawn(move || {
            let _ = tell.send(git::under(&dir));
            zemacs_core::wake_quietly();
        });
        self.again = false;
        self.answer = spawned.is_ok().then_some(answer);
    }

    /// True when an answer came that says something new about `dir`.
    fn poll(&mut self) -> bool {
        let Some(said) = self.answer.as_ref().and_then(|a| a.try_recv().ok()) else {
            return false;
        };
        self.answer = None;
        if self.again {
            let dir = self.dir.clone();
            self.ask(&dir);
            return false;
        }
        let said = said.unwrap_or_default();
        let new = said != self.said;
        self.said = said;
        new
    }
}

/// How a delete is going. One per [`Dired::remove_all`], local or remote.
#[derive(Default)]
struct Deleting {
    /// The files still out, by remote name. Empty means the sentence can be
    /// written — and always empty for a local delete, which is finished by the
    /// time its loop is.
    ///
    /// A set rather than a count, because it is also how an answer is
    /// recognised as *this batch's*: every one of dired's verbs comes back
    /// through [`Dired::did`], so a rename that happened to be queued beside
    /// the deletes must not be counted as one of them.
    owed: HashSet<String>,
    gone: usize,
    failed: Vec<String>,
}

impl Deleting {
    /// The one line the user reads. It names every failure rather than counting
    /// them, because "failed 1" without saying which file is a message you then
    /// have to go and check by hand.
    fn report(&self) -> String {
        match self.failed.as_slice() {
            [] => format!("deleted {}", self.gone),
            errs => format!(
                "deleted {}, failed {}: {}",
                self.gone,
                errs.len(),
                errs.join("; ")
            ),
        }
    }
}

/// An operation and the prompt its name is being typed in.
struct Asked {
    what: Pending,
    /// The directory a name typed there is in: the listing's as it was when the
    /// question was asked, since the keyboard can be in another by the answer.
    /// `None` from a file's own buffer, which has no listing.
    dir: Option<PathBuf>,
    /// The prompt's, which is how it is told from any other.
    label: String,
}

/// An operation that needs a name before it can run.
enum Pending {
    /// Every file `R` is about to move: the marks, the line, or — from a file
    /// buffer — the file on screen.
    Rename(Vec<PathBuf>),
    Copy(PathBuf),
    Mkdir,
    CreateFile,
}

impl Dired {
    /// True while a prompt belongs to dired, so the app routes its answer here.
    pub fn awaiting_input(&self) -> bool {
        self.pending.is_some()
    }

    /// Run a `dired-*` verb — or list a directory — asking first if it
    /// destroys files.
    ///
    /// The guard is here rather than in the arms of [`Self::try_run`] because
    /// this is the funnel: a keybinding, `M-x` and `(dired "…")` from Lisp all
    /// arrive as one `EditorCommand::Dired`, so one check in front of them
    /// covers all three and cannot be forgotten by whoever adds the fourth.
    /// `crates/app/src/magit/mod.rs` guards the same way for the same reason.
    pub fn run(&mut self, editor: &mut Editor, verb: &str) {
        self.follow(editor);
        // Parked even when there is nothing, and so nothing to ask: what an earlier
        // question named, and was told no about, must not be there to be found.
        if let Some(named) = self.named(editor, verb) {
            self.doomed = Some((verb.to_string(), named));
        }
        if let Some(question) = self.confirm_question(editor, verb) {
            editor.confirm(
                &question,
                EditorCommand::Confirmed(Box::new(EditorCommand::Dired(verb.to_string()))),
            );
            return;
        }
        self.run_confirmed(editor, verb)
    }

    /// The far side of a `yes`, and the entry point for every verb that never
    /// had to ask.
    pub fn run_confirmed(&mut self, editor: &mut Editor, verb: &str) {
        self.follow(editor);
        if let Err(e) = self.try_run(editor, verb) {
            editor.apply(EditorCommand::Message(format!("dired: {e:#}")));
        }
    }

    /// Point the state at the dired buffer that is live, if it is not already.
    ///
    /// There is one `Dired` and, since a listing is a buffer per directory,
    /// possibly several dired buffers — one per frame is the usual way to get
    /// two. The state follows whichever one has the keyboard.
    fn follow(&mut self, editor: &mut Editor) {
        if editor.buffer.kind != BufferKind::Dired {
            return;
        }
        let Some(dir) = editor.buffer.path.clone() else {
            return;
        };
        if self.dir.as_deref() == Some(dir.as_path()) && self.buffer == editor.buffer.id {
            return;
        }
        self.remote = machine(&dir);
        self.want_list.extend(self.remote.clone());
        // A page restored with a session has text and no rows, so nothing on it
        // could be acted on until it has been drawn again.
        self.moved = editor.buffer.row_keys().all(|key| key == 0);
        // The other listing's files are let go of before this one's are read. If
        // they cannot be, there is nothing here to act on, and what is marked
        // over there is not it.
        self.buffer = editor.buffer.id;
        self.files.clear();
        self.stamps = Vec::from_iter(self.remote.is_none().then(|| (dir.clone(), None)));
        self.dir = Some(dir);
        if let Err(e) = self.refresh(editor) {
            editor.apply(EditorCommand::Message(format!("dired: {e:#}")));
        }
    }

    /// Once a frame: keep up with git, with which listing the keyboard is in,
    /// and, when it is time to `sweep`, with the disk. Not every frame, since
    /// the disk may be across a network and take as long as it likes.
    pub fn attend(&mut self, editor: &mut Editor, sweep: bool) {
        // A prompt left with Escape, or that another took the place of, is one
        // nobody will answer: the next file opened is not a new name for this.
        let open = editor.prompt.as_ref().map(|p| p.label.as_str());
        self.pending.take_if(|asked| open != Some(asked.label.as_str()));
        let live = editor.buffer.kind == BufferKind::Dired;
        let came = live && !std::mem::replace(&mut self.attended, live);
        // Over ssh, coming back to a listing is not worth a round trip: `g r`.
        if live && editor.buffer.id != self.buffer && editor.buffer.path.as_deref().is_some_and(|p| machine(p).is_none()) {
            self.follow(editor);
            return;
        }
        if self.dir.is_none() || editor.buffer_by_id(self.buffer).is_none_or(|b| b.kind != BufferKind::Dired) {
            return;
        }
        let mut stale = came && self.remote.is_none();
        for (dir, stamp) in self.stamps.iter_mut().filter(|_| sweep) {
            let now = std::fs::metadata(&*dir).and_then(|m| m.modified()).ok();
            stale |= now != *stamp;
            // Noted before it is read, so a directory that has gone is said once.
            *stamp = now;
        }
        if stale {
            match self.read() {
                Ok(()) => {
                    self.ask_git();
                    self.draw(editor);
                }
                Err(e) => editor.apply(EditorCommand::Message(format!("dired: {e:#}"))),
            }
        }
        // Lisp lays its page out to the window, so a window resized is a page to
        // lay out again.
        let resized = live && self.lisp && editor.viewport_cols != self.width;
        if self.git.poll() || resized {
            self.draw(editor);
        }
    }

    /// The directories to be told about when they change.
    pub fn watched(&self) -> impl Iterator<Item = PathBuf> + '_ {
        self.stamps.iter().map(|(dir, _)| dir.clone())
    }

    fn ask_git(&mut self) {
        // Nothing but Lisp's page has anywhere to show it.
        if let (true, None, Some(dir)) = (self.lisp, &self.remote, &self.dir) {
            self.git.ask(dir);
        }
    }

    /// A file dropped on the live listing from another application: into the
    /// directory whose row it was let go on, or the one listed.
    pub(crate) fn drop_file(&mut self, editor: &mut Editor, from: &Path, into: Option<PathBuf>, copy: bool) {
        match into.or_else(|| editor.buffer.path.clone()) {
            Some(dir) => self.take_in(editor, &[from.to_path_buf()], &dir, copy),
            None => editor.apply(EditorCommand::Message("dired: no directory to drop into".into())),
        }
    }

    /// What the pointer picks up with the file on row `key`, by path and row: every
    /// marked file if it is one of them, and only itself if not. In the order of
    /// the page, with the place in it of the one that was pressed. Or why nothing.
    pub(crate) fn carried(&mut self, editor: &mut Editor, key: i64) -> Result<(Vec<(PathBuf, i64)>, usize), String> {
        self.follow(editor);
        let Some(file) = self.files.iter().find(|f| f.id == key && !f.entry.is_dot()) else {
            return Err("that file is not in the list any more".into());
        };
        let (path, name) = (file.entry.path.clone(), file.entry.name.to_string_lossy());
        if let Some(remote) = machine(&path) {
            return Err(format!("{name} is on {}: only files on this computer can be dragged", remote.host));
        }
        let mut all = match self.marks.get(&path) {
            Some(&dired::MARK_SELECT) => self.marked(editor, dired::MARK_SELECT),
            _ => vec![path.clone()],
        };
        // A listing can be a moment behind the disk.
        all.retain(|p| p.symlink_metadata().is_ok());
        let on: HashMap<i64, usize> = editor.buffer.row_keys().enumerate().map(|(line, key)| (key, line)).collect();
        let mut all: Vec<(PathBuf, i64)> = all.into_iter().map(|p| (p.clone(), self.ids[&p])).collect();
        all.sort_by_key(|(_, id)| on.get(id).copied());
        // A marked file in a marked directory goes with the directory.
        let leader = all.iter().position(|(p, _)| path.starts_with(p));
        leader.map(|at| (all, at)).ok_or(format!("{name} has gone"))
    }

    /// Which of the rows `keys` of the listing in `buffer` are directories, `..`
    /// among them, by key. None over ssh, where nothing can be dropped.
    ///
    /// Of any listing on screen, and not only of the one with the keyboard, whose
    /// files are the only ones in hand: so the disk is asked.
    pub(crate) fn directories(&self, buffer: &zemacs_core::Buffer, keys: impl Iterator<Item = i64>) -> HashMap<i64, PathBuf> {
        let Some(dir) = buffer.path.as_deref().filter(|dir| here(dir)) else {
            return HashMap::new();
        };
        let keys: HashSet<i64> = keys.filter(|&key| key != 0).collect();
        self.ids
            .iter()
            .flat_map(|(path, &id)| [(path, id), (path, -id)])
            .filter(|(_, key)| keys.contains(key))
            .filter_map(|(path, key)| match key < 0 {
                false => path.is_dir().then(|| (key, path.clone())),
                // By what is above the listing, as `-` goes: see `enter`.
                true if path.ends_with("..") => Some((key, dir.parent()?.to_path_buf())),
                true => Some((key, dir.to_path_buf())),
            })
            .collect()
    }

    /// Move `files` into `dir`, or copy them there: what dropping them on it does.
    ///
    /// Nothing is written over, and nothing is done to a file that is there
    /// already. Each goes or stays by itself, and the one line at the end says how
    /// many went and why the rest did not.
    pub(crate) fn take_in(&mut self, editor: &mut Editor, files: &[PathBuf], dir: &Path, copy: bool) {
        let (mut done, mut there, mut failed) = (Vec::new(), Vec::new(), Vec::new());
        let mut copied = copy;
        for from in files {
            // To another disk is a copy, as it is in Finder. A move there would be
            // a copy and a delete, and the delete is not ours to decide on.
            let copy = copy || !same_disk(from, dir);
            match self.take_one(editor, from, dir, copy) {
                Ok(Some(to)) => {
                    copied = copy;
                    done.push(to);
                }
                Ok(None) => there.push(from),
                Err(e) => failed.push(format!("{e:#}")),
            }
        }
        // The page as the files left it, whatever became of them.
        self.follow(editor);
        if let (BufferKind::Dired, Err(e)) = (editor.buffer.kind, self.refresh(editor)) {
            failed.push(format!("{e:#}"));
        }
        let verb = if copied { "copied" } else { "moved" };
        let said = match (done.as_slice(), there.as_slice()) {
            ([], []) => None,
            ([], [one]) => Some(format!("{} is there already", one.file_name().unwrap_or_default().to_string_lossy())),
            ([], _) => Some("they are there already".into()),
            ([one], _) => Some(format!("{verb} {}", one.display())),
            (many, _) => Some(format!("{verb} {} files to {}", many.len(), dir.display())),
        };
        let said = match (said, failed.len()) {
            (Some(said), 0) => said,
            (None, _) => format!("dired: {}", failed.join("; ")),
            (Some(said), n) => format!("{said}; {n} not: {}", failed.join("; ")),
        };
        editor.apply(EditorCommand::Message(said));
    }

    /// One of [`Self::take_in`]'s files: where it is now, or `None` when it was
    /// there to begin with.
    fn take_one(&mut self, editor: &mut Editor, from: &Path, dir: &Path, copy: bool) -> anyhow::Result<Option<PathBuf>> {
        if !here(dir) {
            anyhow::bail!("cannot move a dropped file to a remote directory");
        }
        let name = from.file_name().context("the dropped path has no file name")?;
        if !copy && from.parent().is_some_and(|over| same_directory(over, dir)) {
            return Ok(None);
        }
        // By what the disk calls them, or a copy of `/tmp/x` into `/private/tmp/x`
        // goes on for ever. The file's own name as it is: a link goes, not what it
        // points to.
        let real = from.parent().and_then(|over| over.canonicalize().ok()).map(|over| over.join(name));
        if dir.canonicalize().is_ok_and(|dir| real.is_some_and(|from| dir.starts_with(from))) {
            anyhow::bail!("{} cannot go into itself", name.to_string_lossy());
        }
        let to = dir.join(name);
        if copy {
            dired::copy(from, &to)?;
        } else {
            dired::rename(from, &to)?;
            follow_file(editor, from, &to);
            self.marks.remove(from);
        }
        Ok(Some(to))
    }

    /// The question to ask before `verb`, or `None` if it cannot lose work.
    ///
    /// Both arms name *what* is about to go rather than asking "are you sure":
    /// a prompt you can answer without reading is worth nothing, and the whole
    /// value of this one is that `D` on the wrong line is survivable.
    ///
    /// `None` when there is nothing to destroy, so the verb runs and reports
    /// "no file on this line" itself — a confirmation for a no-op teaches the
    /// habit of dismissing confirmations.
    fn confirm_question(&self, editor: &Editor, verb: &str) -> Option<String> {
        match self.named(editor, verb)?.as_slice() {
            [] => None,
            [one] => Some(format!(
                "Delete {}?",
                one.file_name().unwrap_or(one.as_os_str()).to_string_lossy()
            )),
            many => Some(format!("Delete {} files?", many.len())),
        }
    }

    /// What `verb` would delete as things are now; `None` for one that deletes
    /// nothing, ever.
    fn named(&self, editor: &Editor, verb: &str) -> Option<Vec<PathBuf>> {
        match verb {
            "delete" => Some(self.selected(editor)),
            "execute" => Some(self.flagged(editor)),
            _ => None,
        }
    }

    /// The files `verb` was given leave to delete, once.
    fn agreed(&mut self, verb: &str) -> Vec<PathBuf> {
        self.doomed.take_if(|(asked, _)| asked == verb).map(|(_, files)| files).unwrap_or_default()
    }

    /// Answer to the prompt a `rename`/`copy`/`mkdir` opened.
    pub fn supply(&mut self, editor: &mut Editor, answer: &str) {
        let Some(asked) = self.pending.take() else {
            return;
        };
        if let Err(e) = self.apply_pending(editor, asked, answer) {
            editor.apply(EditorCommand::Message(format!("dired: {e:#}")));
        }
    }

    fn apply_pending(
        &mut self,
        editor: &mut Editor,
        asked: Asked,
        answer: &str,
    ) -> anyhow::Result<()> {
        let answer = answer.trim();
        if answer.is_empty() {
            anyhow::bail!("cancelled");
        }
        // `R` from a file buffer never had a listing: it moves the file and
        // re-points the buffer, and there is nothing to re-read or redraw.
        if let Asked { what: Pending::Rename(sources), dir: None, .. } = &asked {
            let base = sources[0].parent().unwrap_or(Path::new("/")).to_path_buf();
            let to = resolve(&base, &crate::expand_tilde(answer));
            return self.move_files(editor, sources, &to, answer.ends_with('/'));
        }
        let dir = asked.dir.context("no directory — run dired first")?;
        let mut made = None;
        // The two-name verbs fork on the *names*, the two creating ones on the
        // listing — the same question, asked from the only end each of them
        // has. A rename can be given a destination anywhere, and [`pair`] is
        // what refuses one that is on another machine; `+` and `C-c n` create
        // in the directory on screen and nowhere else, which is [`one_name`].
        match asked.what {
            // A bare name stays in this directory; a path with a separator is
            // taken as given, so you can move a file elsewhere.
            Pending::Rename(sources) => {
                let to = self.destination(&dir, &crate::expand_tilde(answer));
                self.move_files(editor, &sources, &to, answer.ends_with('/'))?;
            }
            Pending::Copy(from) => {
                let to = self.destination(&dir, answer);
                match pair("copy", &from, &to)? {
                    Some((from, to)) => self.want_op.push(tramp::Op::Copy { from, to }),
                    None => dired::copy(&from, &to)?,
                }
            }
            Pending::Mkdir => match machine(&dir) {
                Some(remote) => self
                    .want_op
                    .push(tramp::Op::Mkdir(remote.join(one_name(answer)?))),
                None => made = Some(dired::create_dir(&dir, answer)?),
            },
            Pending::CreateFile => match machine(&dir) {
                Some(remote) => self
                    .want_op
                    .push(tramp::Op::CreateFile(remote.join(one_name(answer)?))),
                None => made = Some(dired::create_file(&dir, answer)?),
            },
        }
        // The keyboard has moved to another listing since; the one this was about
        // is read again when it comes back.
        if self.dir.as_ref() != Some(&dir) {
            return Ok(());
        }
        self.focus = made;
        self.reread();
        self.refresh(editor)
    }

    /// Rename `sources` to `to` — or *into* it, when it is a directory.
    ///
    /// That second reading is what makes `R` a move: an answer that names an
    /// existing directory, or ends in `/`, keeps each file's own name and puts
    /// it there, so several marked files go somewhere in one answer and one
    /// file moves without its name being typed again. Directories on the way
    /// are made. A buffer visiting a moved file follows it, so the next save
    /// does not quietly recreate the old path.
    fn move_files(
        &mut self,
        editor: &mut Editor,
        sources: &[PathBuf],
        to: &Path,
        slash: bool,
    ) -> anyhow::Result<()> {
        // A remote directory cannot be asked without a round trip, so over ssh
        // only the trailing slash says "into".
        let into = slash || (machine(to).is_none() && to.is_dir());
        if sources.len() > 1 && !into {
            anyhow::bail!("{} is not a directory, and {} files cannot share one name", to.display(), sources.len());
        }
        for from in sources {
            let to = match (into, from.file_name()) {
                (true, Some(name)) => to.join(name),
                _ => to.to_path_buf(),
            };
            match pair("rename", from, &to)? {
                Some((from, to)) => self.want_op.push(tramp::Op::Rename { from, to }),
                None => {
                    if let Some(parent) = to.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    dired::rename(from, &to)?;
                    follow_file(editor, from, &to);
                }
            }
            self.marks.remove(from);
        }
        let what = match sources {
            [one] => one.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            many => format!("{} files", many.len()),
        };
        editor.apply(EditorCommand::Message(format!("moved {what} to {}", to.display())));
        Ok(())
    }

    /// Ask for the directory again after a verb changed it.
    ///
    /// Nothing at all locally, where [`Self::refresh`] re-reads by itself. Over
    /// ssh the entries in hand have just become a lie, and `refresh`'s every
    /// other caller is a mark or a sort that must not pay for a round trip —
    /// see [`Dired::remote_entries`] — so the verbs that change the directory
    /// ask here, and only they.
    ///
    /// The same `want_list` a move to another directory sets, and it is queued
    /// *behind* the writes in [`Dired::want_op`] rather than racing them: one
    /// worker thread, answers in order, so what comes back is the directory as
    /// the writes left it. The listing on screen is the pre-verb one until then
    /// — a few frames of a stale row, against a minute of a frozen editor.
    fn reread(&mut self) {
        self.want_list.extend(self.remote.clone());
        self.want_list.extend(self.open.iter().filter_map(|dir| machine(dir)));
    }

    /// Where a `rename`/`copy` answer points.
    ///
    /// [`resolve`] for a local listing. A bare name in a remote one has to go
    /// through [`tramp::RemotePath::join`] instead, because `Path::join` on
    /// `/ssh:host:` — which is the login's *home* — produces `/ssh:host:/x`,
    /// the remote root, and that is a different directory entirely.
    fn destination(&self, dir: &Path, answer: &str) -> PathBuf {
        match machine(dir) {
            Some(remote) if bare(answer) => PathBuf::from(remote.join(answer).to_string()),
            _ => resolve(dir, answer),
        }
    }

    fn ask(&mut self, what: Pending, dir: Option<PathBuf>, label: &str) {
        self.pending = Some(Asked { what, dir, label: label.into() });
    }

    fn try_run(&mut self, editor: &mut Editor, verb: &str) -> anyhow::Result<()> {
        match verb {
            "open" => {
                let dir = self.locate(editor);
                self.go(editor, dir)
            }
            // The one verb that re-reads. Everything else that calls `refresh`
            // internally is a mark or a sort, and those re-render from the
            // entries already in hand — see `remote_entries`.
            "refresh" => {
                self.reread();
                self.refresh(editor)
            }
            "toggle-hidden" => {
                self.show_hidden = !self.show_hidden;
                self.refresh(editor)
            }
            "up" => self.up(editor),
            "enter" => {
                let Some(entry) = self.row_at_cursor(editor).map(|f| &f.entry) else {
                    return Ok(());
                };
                if entry.name == ".." {
                    // What `-` does, and not a directory opened like the rest: with
                    // links resolved, the one above a link is not where the link is,
                    // and the cursor would not find what it came out of.
                    return self.up(editor);
                }
                if entry.is_dir {
                    // A remote name is already exact — it was built by
                    // `RemotePath::join`/`parent` — and `canonicalize` would
                    // only ask this machine about a file on another one.
                    let target = match self.remote {
                        Some(_) => entry.path.clone(),
                        None => entry.path.canonicalize().unwrap_or(entry.path.clone()),
                    };
                    self.go(editor, target)
                } else {
                    // Unless a config opens this kind some other way, which only
                    // a file on this machine can be: see `add-dired-opener`.
                    if self.remote.is_none() && self.openers.contains(&dotted(&entry.path)) {
                        self.open_with = Some(entry.path.clone());
                        return Ok(());
                    }
                    // A file leaves dired entirely — the app opens it.
                    editor.apply(EditorCommand::Message(format!(
                        "opening {}",
                        entry.path.display()
                    )));
                    self.open_file = Some(entry.path.clone());
                    Ok(())
                }
            }
            "mark" | "flag-delete" => {
                let mark = if verb == "mark" {
                    dired::MARK_SELECT
                } else {
                    dired::MARK_DELETE
                };
                let path = self.entry_at_cursor(editor).map(|e| e.path.clone());
                let found = path.is_some();
                self.marks.extend(path.map(|path| (path, mark)));
                self.draw(editor);
                next_row(editor);
                anyhow::ensure!(found, "no file on this line");
                Ok(())
            }
            "unmark" => {
                let path = self.entry_at_cursor(editor).map(|e| e.path.clone());
                if let Some(path) = path {
                    self.marks.remove(&path);
                }
                self.draw(editor);
                next_row(editor);
                Ok(())
            }
            "toggle-marks" => {
                for path in self.shown(editor) {
                    if self.marks.remove(&path).is_none() {
                        self.marks.insert(path, dired::MARK_SELECT);
                    }
                }
                self.draw(editor);
                Ok(())
            }
            "execute" => self.execute(editor),
            // Emacs' `D`: delete now, rather than flagging and expunging. The
            // guard is in `run`, so nothing reaches here unasked.
            "delete" => {
                let doomed = self.agreed(verb);
                if doomed.is_empty() {
                    anyhow::bail!("no file on this line");
                }
                self.remove_all(editor, &doomed)
            }
            // `u` clears one mark and `t` inverts them all; neither is the
            // "I have lost track of what is marked" gesture, which is this.
            "unmark-all" => {
                self.marks.clear();
                self.draw(editor);
                Ok(())
            }
            // Emacs' `w`. The *name*, not the path, because that is what Emacs
            // copies and what you want when the next thing you type is a shell
            // command in this directory.
            "copy-filename" | "copy-path" => {
                let name = self.entry_at_cursor(editor).map(|e| match verb {
                    "copy-path" => e.path.to_string_lossy().into_owned(),
                    _ => e.name.to_string_lossy().into_owned(),
                });
                let Some(name) = name else {
                    anyhow::bail!("no file on this line");
                };
                editor.apply(EditorCommand::SetRegister {
                    text: name.clone(),
                    linewise: false,
                });
                editor.apply(EditorCommand::Message(name));
                Ok(())
            }
            // `R` moves everything marked, or the line; from a file buffer it
            // moves the file on screen. See [`Self::move_files`] for what the
            // answer may be.
            "rename" => {
                let listing = editor.buffer.kind == BufferKind::Dired;
                let sources = match listing {
                    true => self.selected(editor),
                    false => editor.buffer.path.clone().into_iter().collect(),
                };
                let text = match (sources.as_slice(), listing) {
                    ([], true) => anyhow::bail!("no file on this line"),
                    ([], false) => anyhow::bail!("this buffer has no file to rename"),
                    // A bare name in a listing, where the directory is on
                    // screen; the whole path from a file, where editing the
                    // directory part is how it moves.
                    ([one], true) => self.from_here(one),
                    ([one], false) => one.to_string_lossy().into_owned(),
                    // Several can only go *into* somewhere: start in this one.
                    (_, _) => format!("{}/", self.dir()?.display()),
                };
                let label = match sources.len() {
                    1 => "rename or move to: ".to_string(),
                    n => format!("move {n} files into: "),
                };
                let remote = sources.iter().any(|p| machine(p).is_some());
                self.ask(Pending::Rename(sources), self.dir.clone().filter(|_| listing), &label);
                editor.open_prompt(PromptKind::File);
                if let Some(p) = editor.prompt.as_mut() {
                    p.label = label;
                    p.text = text;
                    // See `copy` below: completion that cannot see the remote
                    // directory is worse than none.
                    p.bare = remote;
                    p.refilter();
                }
                Ok(())
            }
            "copy" => {
                let Some(entry) = self.entry_at_cursor(editor) else {
                    anyhow::bail!("no file on this line");
                };
                let name = self.from_here(&entry.path);
                let label = format!("{verb} to: ");
                self.ask(Pending::Copy(entry.path.clone()), self.dir.clone(), &label);
                editor.open_prompt(PromptKind::File);
                if let Some(p) = editor.prompt.as_mut() {
                    p.label = label;
                    p.text = name;
                    // Over ssh the candidates are this machine's files, and
                    // `Prompt::value` prefers the highlighted one — so a remote
                    // rename would submit a local path and be refused for
                    // crossing machines. `bare` for the same reason `+` is:
                    // completion that cannot see the directory is worse than
                    // none. `docs/boundary.org` records the missing half.
                    p.bare = self.remote.is_some();
                    p.refilter();
                }
                Ok(())
            }
            // `create-file` is Emacs' `dired-create-empty-file`: it makes the
            // file and leaves you in the listing, rather than opening it. `RET`
            // is one key, and a new file you did not want open is the more
            // annoying half of the two.
            //
            // A *name*, not a path — these two always create in the directory
            // on screen, and [`dired::create_dir`]/[`dired::create_file`] refuse
            // a separator outright. So the prompt is marked `bare`: no listing
            // behind it, and Enter answers with what was typed. Filesystem
            // completion here was the bug both keys had, since `Prompt::value`
            // prefers the highlighted candidate over the text — `+` typed
            // `notes` and submitted a path `create_dir` then rejected. `rename`
            // and `copy` above still complete, because a path is the point
            // there: it is how you move a file somewhere else.
            "mkdir" | "create-file" => {
                let (pending, label) = match verb {
                    "mkdir" => (Pending::Mkdir, "New directory: "),
                    _ => (Pending::CreateFile, "New file: "),
                };
                self.ask(pending, self.dir.clone(), label);
                editor.open_prompt(PromptKind::File);
                if let Some(p) = editor.prompt.as_mut() {
                    p.label = label.into();
                    p.bare = true;
                }
                Ok(())
            }
            // A directory's files, listed below it, and away again. On a file
            // inside one it is the one it is in that closes, which is the key
            // pressed twice from anywhere in it.
            "toggle-open" => {
                let Some(file) = self.file_at_cursor(editor) else {
                    return Ok(());
                };
                let (id, dir) = match file.entry.is_dir {
                    true => (file.id, file.entry.path.clone()),
                    false => match self.files.iter().find(|f| f.id == file.parent) {
                        Some(over) => (over.id, over.entry.path.clone()),
                        None => return Ok(()),
                    },
                };
                if !self.open.remove(&dir) {
                    self.want_list.extend(machine(&dir));
                    self.open.insert(dir);
                }
                if let Some(line) = editor.buffer.row_of(id) {
                    editor.apply(EditorCommand::MoveTo(editor.buffer.row_start(line)));
                }
                self.refresh(editor)
            }
            // --- what `runtime/modes/dired.lisp` says rather than a key ---
            //
            // It is loaded and draws listings from here on.
            "lisp-draws" => {
                self.lisp = true;
                self.ask_git();
                self.redraw(editor);
                Ok(())
            }
            // Something the page depends on is different: a column, the order.
            "redraw" => {
                self.redraw(editor);
                Ok(())
            }
            other if other.starts_with("opener .") => {
                self.openers.insert(other["opener ".len()..].to_lowercase());
                Ok(())
            }
            // `mark-ids * 3 4 5`, with `-` to take a mark off.
            other if other.starts_with("mark-ids ") => {
                let mut words = other.split_whitespace().skip(1);
                let mark = match words.next() {
                    Some("*") => Some(dired::MARK_SELECT),
                    Some("D") => Some(dired::MARK_DELETE),
                    Some("-") => None,
                    _ => anyhow::bail!("a mark is `*', `D' or `-'"),
                };
                let ids: HashSet<i64> = words.filter_map(|w| w.parse().ok()).collect();
                for file in self.files.iter().filter(|f| ids.contains(&f.id) && !f.entry.is_dot()) {
                    match mark {
                        Some(mark) => self.marks.insert(file.entry.path.clone(), mark),
                        None => self.marks.remove(&file.entry.path),
                    };
                }
                self.draw(editor);
                Ok(())
            }
            // Not a verb: a directory to list, which is the whole of `(dired
            // "/tmp")` from Lisp — the command carries one string, and there was
            // no other spelling that could name a directory. Told apart by
            // falling through rather than by shape, because the verbs above are
            // a closed set matched first: a directory called `open` cannot
            // shadow the verb, and a new verb cannot start meaning a path.
            other => {
                let dir = PathBuf::from(crate::expand_tilde(other));
                // A remote name cannot be checked without asking the host, and
                // asking is the very thing that must not happen on this thread.
                // So it is taken on trust and the listing reports if it was
                // wrong — which is also what happens to a local directory that
                // is deleted between this line and the next.
                if tramp::parse(other).is_some() {
                    return self.go(editor, dir);
                }
                if !dir.is_dir() {
                    anyhow::bail!("no such verb or directory: {other}");
                }
                // Canonical for the reason `enter` is: a relative path or a `..`
                // here would make `up` walk somewhere that is not the parent.
                self.go(editor, dir.canonicalize().unwrap_or(dir))
            }
        }
    }

    /// The files on the page, which are the only ones a verb may act on: a
    /// listing drawn through a filter is a listing of what the filter let by.
    /// The page with the keyboard, that is; there are none in any other buffer.
    fn shown(&self, editor: &Editor) -> Vec<PathBuf> {
        if editor.buffer.id != self.buffer {
            return Vec::new();
        }
        let keys: HashSet<i64> = editor.buffer.row_keys().collect();
        self.files
            .iter()
            .filter(|f| keys.contains(&f.id) && !f.entry.is_dot())
            .map(|f| f.entry.path.clone())
            .collect()
    }

    fn marked(&self, editor: &Editor, mark: char) -> Vec<PathBuf> {
        let mut shown = self.shown(editor);
        shown.retain(|path| self.marks.get(path) == Some(&mark));
        // Not a directory and something in it as well: the one takes the other.
        let all: HashSet<PathBuf> = shown.iter().cloned().collect();
        shown.retain(|path| !path.ancestors().skip(1).any(|over| all.contains(over)));
        shown
    }

    /// What `x` acts on: everything flagged `D`.
    fn flagged(&self, editor: &Editor) -> Vec<PathBuf> {
        self.marked(editor, dired::MARK_DELETE)
    }

    /// What `D` acts on: everything marked `*`, or the entry under the cursor
    /// when nothing is marked.
    ///
    /// Emacs' rule, and the reason `D` is worth having next to `d`+`x`: the
    /// common case is deleting the one file you are looking at, and making that
    /// a two-key ceremony is how people stop using the marks for the case that
    /// needs them. `.` and `..` are never it: see [`Self::file_at_cursor`].
    fn selected(&self, editor: &Editor) -> Vec<PathBuf> {
        let marked = self.marked(editor, dired::MARK_SELECT);
        if !marked.is_empty() {
            return marked;
        }
        self.entry_at_cursor(editor).map(|e| vec![e.path.clone()]).unwrap_or_default()
    }

    /// `path` as a prompt about it should start: from this directory, so a file
    /// two directories down is offered where it is and not where the listing is.
    /// In full when it cannot be said from here: a login's home, `/ssh:host:`, is
    /// not a prefix of the names in it, and a bare name would move the file up.
    fn from_here(&self, path: &Path) -> String {
        let here = self.dir.as_deref().and_then(|dir| path.strip_prefix(dir).ok());
        let nested = self.files.iter().any(|f| f.parent != 0 && f.entry.path == path);
        match (here, nested) {
            (Some(here), _) => here.to_string_lossy().into_owned(),
            (None, true) => path.to_string_lossy().into_owned(),
            (None, false) => path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        }
    }

    /// Delete `doomed`, and say how it went.
    ///
    /// Both `D` and `x` come through here, so this is the only place data is
    /// destroyed — one routine to audit, one count to trust, and no way for a
    /// second delete path to grow its own quieter reporting.
    ///
    /// A local delete finishes its count here, because the loop and the work
    /// are the same thing. A remote one only *queues*, and [`Self::did`] closes
    /// the same [`Deleting`] an answer at a time. Both write one sentence out of
    /// one tally, which is what keeps "deleted 3, failed 1" a property of the
    /// verb rather than of which machine the files happened to be on.
    fn remove_all(&mut self, editor: &mut Editor, doomed: &[PathBuf]) -> anyhow::Result<()> {
        // Merged into whatever is still in flight rather than replacing it: `D`
        // twice before the first answer lands is two batches and one sentence,
        // and a tally that had been overwritten would count the first batch's
        // answers against the second.
        let mut tally = self.deleting.take().unwrap_or_default();
        for path in doomed {
            // The fork, and it belongs *here* rather than in the two verbs:
            // `D` and `x` both arrive through this loop, so one `match` serves
            // both and a third door cannot grow its own quieter answer. It asks
            // the *path* rather than `self.remote` because the path is what the
            // deletion acts on — see [`machine`]. Recursive either way, which is
            // what `zemacs_dired::delete` is for a directory.
            match machine(path) {
                Some(path) => {
                    tally.owed.insert(path.to_string());
                    self.want_op.push(tramp::Op::Delete {
                        path,
                        recursive: true,
                    });
                }
                None => match dired::delete(path) {
                    Ok(()) => {
                        tally.gone += 1;
                        self.marks.remove(path);
                    }
                    Err(e) => tally.failed.push(format!("{}: {e}", path.display())),
                },
            }
        }
        self.reread();
        self.refresh(editor)?;
        match tally.owed.len() {
            // Nothing went over the network, so the sentence is finished here
            // exactly as it always was.
            0 => editor.apply(EditorCommand::Message(tally.report())),
            // ...and when it did, say so rather than saying nothing for a round
            // trip. `go` sets the same expectation when it moves directory.
            owed => {
                editor.apply(EditorCommand::Message(format!("deleting {owed}…")));
                self.deleting = Some(tally);
            }
        }
        Ok(())
    }

    /// One remote operation came back.
    ///
    /// Only a delete is *counted*, because it is the one verb that acts on more
    /// than one file and its answers land a frame apart — so the tally
    /// [`Self::remove_all`] started is closed here rather than there.
    /// Everything else is a single operation whose failure is its own sentence,
    /// in the same words `files.rs` gives a failed read.
    ///
    /// Which of the two an answer is turns on the *path* rather than on the
    /// order they land in: every verb dired queues comes back through here, and
    /// a rename that happened to be in flight beside a batch of deletes is not
    /// one of the files that batch is counting.
    pub fn did(
        &mut self,
        editor: &mut Editor,
        path: &tramp::RemotePath,
        reply: tramp::Result<tramp::Reply>,
    ) {
        let mine = self
            .deleting
            .as_mut()
            .is_some_and(|tally| tally.owed.remove(&path.to_string()));
        let Some(tally) = self.deleting.as_mut().filter(|_| mine) else {
            if let Err(e) = reply {
                editor.apply(EditorCommand::Message(format!("{path}: {e}")));
            }
            return;
        };
        match reply {
            Ok(_) => {
                tally.gone += 1;
                // A file that is still there keeps its mark, so `D` again
                // retries the ones that stuck and only those.
                self.marks.remove(Path::new(&path.to_string()));
            }
            Err(e) => tally.failed.push(format!("{path}: {e}")),
        }
        // The last answer of the batch writes the sentence — however many round
        // trips it took, and whichever of them failed.
        if let Some(tally) = self.deleting.take_if(|tally| tally.owed.is_empty()) {
            editor.apply(EditorCommand::Message(tally.report()));
        }
    }

    /// Delete everything flagged `D`. Guarded by [`Self::confirm_question`], so
    /// by the time this runs the count has been shown and agreed to.
    fn execute(&mut self, editor: &mut Editor) -> anyhow::Result<()> {
        let doomed = self.agreed("execute");
        if doomed.is_empty() {
            editor.apply(EditorCommand::Message("nothing flagged for deletion".into()));
            return Ok(());
        }
        self.remove_all(editor, &doomed)
    }

    /// The directory above the one listed. `None` where there is none to name, at
    /// `/` and in a login's home over ssh, and there no row offers it.
    ///
    /// Two spellings because they disagree: `Path::parent` of `/ssh:host:/etc` is
    /// `/ssh:host:`, which `tramp` reads as the remote *home* and not the root.
    fn above(&self) -> Option<PathBuf> {
        match &self.remote {
            Some(remote) => remote.parent().map(|p| PathBuf::from(p.to_string())),
            None => self.dir.as_deref()?.parent().map(Path::to_path_buf),
        }
    }

    /// What `-` does, and opening the row called `..`.
    fn up(&mut self, editor: &mut Editor) -> anyhow::Result<()> {
        self.dir()?;
        match self.above() {
            Some(parent) => self.go(editor, parent),
            None => Ok(()), // already at the top
        }
    }

    /// Show `dir`, wherever it is.
    ///
    /// A remote directory renders only `..` for now: the entries arrive when
    /// the reply lands, and the alternative is an ssh round trip on the main
    /// thread. `want_list` is the ask; [`Dired::listed`] is the answer. It
    /// still renders *something*, so the buffer on screen names the directory
    /// the state is on — [`Dired::follow`] reads the buffer, and a buffer left
    /// on the old directory would send it straight back there.
    fn go(&mut self, editor: &mut Editor, dir: PathBuf) -> anyhow::Result<()> {
        // Read before anything moves, so a directory that cannot be leaves you
        // in the one you were in, rather than in a listing named after it.
        let from = (self.dir.replace(dir.clone()), std::mem::replace(&mut self.remote, machine(&dir)));
        let open = std::mem::take(&mut self.open);
        // Not kept across the move: the entries describe the directory we are
        // leaving.
        let entries = std::mem::take(&mut self.remote_entries);
        if let Err(e) = self.read() {
            ((self.dir, self.remote), self.open, self.remote_entries) = (from, open, entries);
            return Err(e);
        }
        // Moving from a listing moves the listing, rather than stacking another
        // beside it: Emacs' `dired-kill-when-opening-new-dired-buffer`. A buffer
        // per directory walked through was a switcher full of listings after
        // browsing one tree, and the one you left is a `^` away. Renamed so that
        // `show` finds it live. Not when another buffer already lists `dir` —
        // that one is shown, since two buffers must not answer to one name.
        let name = dir.to_string_lossy().into_owned();
        let named = |b: &zemacs_core::Buffer| b.kind == BufferKind::Dired && b.given_name.as_deref() == Some(&name);
        if editor.buffer.kind == BufferKind::Dired && !named(&editor.buffer) && !editor.others.iter().any(named) {
            editor.buffer.given_name = Some(name);
        }
        self.marks.clear();
        self.moved = true;
        self.cursor = PageCursor::First;
        // Out of a directory is onto it, which is where you were.
        self.focus = from.0.filter(|was| was.parent() == Some(dir.as_path()));
        if let Some(remote) = self.remote.clone() {
            editor.apply(EditorCommand::Message(format!("listing {remote}…")));
            self.want_list.push(remote);
        }
        self.show(editor);
        self.ask_git();
        self.draw(editor);
        Ok(())
    }

    /// A remote listing came back. Renders it, unless the user has walked
    /// somewhere else in the meantime — replies are not cancelled, so a slow
    /// one for a directory nobody is looking at any more is dropped here.
    pub fn listed(
        &mut self,
        editor: &mut Editor,
        dir: &tramp::RemotePath,
        entries: Vec<tramp::RemoteEntry>,
    ) {
        let name = dir.to_string();
        let here = self.remote.as_ref() == Some(dir);
        if !here && !self.open.contains(Path::new(&name)) {
            return;
        }
        // The first answer about a directory: there was no file to be on.
        if self.remote_entries.insert(name, entries).is_none() && here {
            self.cursor = PageCursor::First;
        }
        if let Err(e) = self.read() {
            editor.apply(EditorCommand::Message(format!("dired: {e:#}")));
            return;
        }
        if editor.buffer_by_id(self.buffer).is_none_or(|b| b.kind != BufferKind::Dired) {
            self.show(editor);
        }
        self.draw(editor);
    }

    /// Point dired at a remote directory somebody else decided on — `find-file`
    /// on a name that turned out to be a directory. The fetch is the caller's,
    /// since it is already holding the worker that would do it.
    pub fn adopt_remote(&mut self, dir: &tramp::RemotePath) {
        self.remote = Some(dir.clone());
        self.dir = Some(PathBuf::from(dir.to_string()));
        self.remote_entries.clear();
        self.open.clear();
        self.marks.clear();
        // No buffer yet: `listed` makes it, when there is something to put in it.
        self.buffer = 0;
    }

    /// Read the directory again and draw it, in a buffer that is on screen.
    fn refresh(&mut self, editor: &mut Editor) -> anyhow::Result<()> {
        self.read()?;
        self.show(editor);
        self.ask_git();
        self.draw(editor);
        Ok(())
    }

    /// Draw the listing again from what is already known, if there is one.
    fn redraw(&mut self, editor: &mut Editor) {
        if editor.buffer_by_id(self.buffer).is_some_and(|b| b.kind == BufferKind::Dired) {
            self.draw(editor);
        }
    }

    /// The files there are, from this disk or from what ssh last brought.
    fn read(&mut self) -> anyhow::Result<()> {
        let dir = self.dir()?.to_path_buf();
        let (stamps, concealed) = (std::mem::take(&mut self.stamps), std::mem::take(&mut self.concealed));
        let mut files = Vec::new();
        match self.read_into(&dir, 0, &mut files) {
            Ok(()) => {
                self.files = files;
                Ok(())
            }
            Err(e) => {
                (self.stamps, self.concealed) = (stamps, concealed);
                Err(e)
            }
        }
    }

    fn read_into(&mut self, dir: &Path, parent: i64, out: &mut Vec<File>) -> anyhow::Result<()> {
        // The only fork in this file. Everything after it works on
        // `dired::Entry` and does not care which machine it is a file of.
        let entries = match machine(dir) {
            Some(remote) => self.remote_files(&remote),
            None => {
                let stamp = std::fs::metadata(dir).and_then(|m| m.modified()).ok();
                let listing = dired::list(dir, true)?;
                self.stamps.push((dir.to_path_buf(), stamp));
                listing.entries
            }
        };
        for entry in entries {
            // The way up is a row of the page, not of a directory opened on it.
            let dot = entry.is_dot();
            let wanted = match dot {
                true if parent != 0 => false,
                true if entry.name == ".." => self.above().is_some(),
                true => self.show_hidden,
                false => self.show_hidden || !entry.is_hidden(),
            };
            if !wanted {
                self.concealed += usize::from(entry.is_hidden() && parent == 0);
                continue;
            }
            let path = entry.path.clone();
            let next = self.ids.len() as i64 + 1;
            let id = *self.ids.entry(path.clone()).or_insert(next);
            // `/a/b/.` is `/a/b` to a `PathBuf`, and over ssh `..` goes by its real
            // name, so each shares a path with a file of some other listing. It
            // must not share the number a verb would find that file by.
            let id = if dot { -id } else { id };
            out.push(File { id, parent, entry });
            // One that can no longer be read is closed, rather than taking the
            // rest of the page with it.
            if !dot && self.open.contains(&path) && self.read_into(&path, id, out).is_err() {
                self.open.remove(&path);
            }
        }
        Ok(())
    }

    /// Have the listing's own buffer on screen, making it if there is none.
    ///
    /// One buffer *per directory*, named after it: `show_special` would find any
    /// dired buffer and overwrite it, which is how listing a second directory in
    /// a second frame replaced the first frame's listing.
    fn show(&mut self, editor: &mut Editor) {
        let Some(dir) = self.dir.clone() else { return };
        let name = dir.to_string_lossy().into_owned();
        let found = editor
            .buffers()
            .find(|b| b.kind == BufferKind::Dired && b.given_name.as_deref() == Some(&name))
            .map(|b| (b.id, b.row_keys().any(|key| key != 0)));
        match found {
            Some((id, _)) if id == editor.buffer.id => {}
            Some((id, drawn)) => {
                editor.switch_buffer_id(id);
                // It is where it was left, so its cursor is too.
                self.moved = !drawn;
                if drawn {
                    self.cursor = PageCursor::Keep;
                }
            }
            None => {
                editor.show_named(BufferKind::Dired, Some(&name), "");
                (self.moved, self.cursor) = (true, PageCursor::First);
            }
        }
        self.buffer = editor.buffer.id;
        self.attended = true;
        editor.buffer.path = Some(dir);
        // A row is a file: no numbers beside it, and never two rows for one.
        editor.buffer.line_numbers = Some(false);
        editor.buffer.line_overflow = Some(zemacs_core::LineOverflow::Truncate);
        if editor.buffer.major_mode != MAJOR_MODE {
            editor.buffer.major_mode = MAJOR_MODE.into();
            editor.pending_hooks.push(format!("{MAJOR_MODE}-hook"));
        }
    }

    /// Park the files where Lisp reads them. See [`zemacs_core::listing`].
    fn publish(&mut self, editor: &mut Editor) {
        self.version += 1;
        self.width = editor.viewport_cols;
        // Where the last page was asked to put the cursor, if it was never drawn.
        let owed = match editor.listing.buffer == self.buffer {
            true => editor.listing.cursor,
            false => PageCursor::Keep,
        };
        let mut cursor = std::mem::take(&mut self.cursor);
        if cursor == PageCursor::Keep {
            cursor = owed;
        }
        if let Some(at) = self.focus.take_if(|path| self.files.iter().any(|f| f.entry.path == *path)) {
            cursor = PageCursor::On(self.ids[&at]);
        }
        let mut files: Vec<FileRow> = self.files.iter().map(|f| self.row(f)).collect();
        // By name and nothing else: directories first is a taste, and Lisp's.
        files.sort_by_cached_key(|f| dired::by_name(&f.name));
        editor.listing = Listing {
            buffer: self.buffer,
            version: self.version,
            dir: self.dir.as_deref().unwrap_or(Path::new("")).to_string_lossy().into_owned(),
            remote: self.remote.is_some(),
            hidden: self.show_hidden,
            concealed: self.concealed,
            cursor,
            drawn: false,
            branch: self.git.said.branch.clone().filter(|_| self.dir.as_ref() == Some(&self.git.dir)),
            files,
        };
    }

    fn row(&self, f: &File) -> FileRow {
        let e = &f.entry;
        // By path, and a dot has another file's: see `read_into`.
        let file = !e.is_dot();
        let since = |t: SystemTime| match t.duration_since(SystemTime::UNIX_EPOCH) {
            Ok(d) => d.as_secs() as i64,
            Err(before) => -(before.duration().as_secs() as i64),
        };
        FileRow {
            id: f.id,
            parent: f.parent,
            name: e.name.to_string_lossy().into_owned(),
            path: e.path.to_string_lossy().into_owned(),
            is_dir: e.is_dir,
            is_symlink: e.is_symlink,
            target: e.link_target.as_ref().map(|t| t.to_string_lossy().into_owned()),
            len: e.len,
            modified: e.modified.map(since),
            mode: e.mode,
            mark: self.marks.get(&e.path).copied().filter(|_| file),
            git: file.then(|| self.git.said.letter(&e.path)).flatten(),
            open: file && self.open.contains(&e.path),
        }
    }

    /// Put the listing on its page: ask Lisp to, or draw it plainly.
    fn draw(&mut self, editor: &mut Editor) {
        self.publish(editor);
        self.want_draw = self.lisp;
        if self.lisp && !std::mem::take(&mut self.moved) {
            return;
        }
        let cursor = editor.listing.cursor;
        editor.draw_page(self.buffer, self.plain(), cursor);
        if self.lisp {
            // The page of another directory cannot stay up until Lisp has drawn
            // this one: a key typed at it would mean a file that is not here. So
            // the names go up at once, where Lisp's page has them too, and the
            // frame waits the moment it takes for the rest.
            editor.listing.cursor = cursor;
            zemacs_core::lisp_wrote();
        }
    }

    /// The page dired draws by itself: the directory, how much is in it, and
    /// the names, in the columns the shipped look has them.
    fn plain(&self) -> Vec<PageRow> {
        let cell = |text: String, face| PageCell { text, face: Some(face), ..Default::default() };
        let line = |text: String, face| PageRow { cells: vec![cell(format!("  {text}"), face)], ..Default::default() };
        let count = self.files.iter().filter(|f| f.parent == 0 && !f.entry.is_dot()).count();
        let mut rows = vec![
            line(self.dir.as_deref().unwrap_or(Path::new("")).display().to_string(), HlKind::Heading1),
            line(format!("{count} {}", if count == 1 { "entry" } else { "entries" }), HlKind::Comment),
            PageRow::default(),
        ];
        rows.extend(self.files.iter().map(|f| {
            let mark = self.marks.get(&f.entry.path).filter(|_| !f.entry.is_dot());
            let depth = std::iter::successors(Some(f), |f| self.files.iter().find(|over| over.id == f.parent)).count();
            let (slash, face) = match f.entry.is_dir {
                true => ("/", HlKind::Type),
                false => ("", HlKind::Default),
            };
            PageRow {
                key: f.id,
                cells: vec![
                    cell(mark.unwrap_or(&' ').to_string(), HlKind::Constant),
                    cell(" ".repeat(4 + 2 * (depth - 1)), HlKind::Default),
                    PageCell {
                        home: true,
                        ..cell(format!("{}{slash}", f.entry.name.to_string_lossy()), face)
                    },
                ],
                ..Default::default()
            }
        }));
        rows
    }

    /// The remote entries in hand, as the ones `dired::list` would have read.
    ///
    /// Deliberately the same shape: `..` and `.` always, everything in it, and
    /// the same [`dired::sort_entries`], so a directory does not read
    /// differently depending on which machine it is on. What to leave out is
    /// decided by [`Self::read_into`], here as there.
    fn remote_files(&self, remote: &tramp::RemotePath) -> Vec<dired::Entry> {
        let mut entries = vec![dot_entry(remote, ".."), dot_entry(remote, ".")];
        let known = self.remote_entries.get(&remote.to_string());
        entries.extend(known.into_iter().flatten().map(|e| remote_entry(remote, e)));
        dired::sort_entries(&mut entries);
        entries
    }

    fn dir(&self) -> anyhow::Result<&Path> {
        self.dir
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("no directory — run dired first"))
    }

    /// What the row under the cursor is, `..` included: what `RET` opens, and
    /// nothing else may ask.
    fn row_at_cursor(&self, editor: &Editor) -> Option<&File> {
        if editor.buffer.id != self.buffer {
            return None;
        }
        let key = editor.buffer.row_key(editor.buffer.cursor_line_col().0);
        self.files.iter().find(|f| f.id == key)
    }

    /// The file under the cursor. Every verb that does something *to* a file asks
    /// this, so on `..` there is none, and no key there can mean the directory above.
    fn file_at_cursor(&self, editor: &Editor) -> Option<&File> {
        self.row_at_cursor(editor).filter(|f| !f.entry.is_dot())
    }

    fn entry_at_cursor(&self, editor: &Editor) -> Option<&dired::Entry> {
        self.file_at_cursor(editor).map(|f| &f.entry)
    }

    /// The directory to show: the one holding the current file, else the
    /// working directory.
    fn locate(&self, editor: &Editor) -> PathBuf {
        editor
            .buffer
            .path
            .as_deref()
            .and_then(|p| if p.is_dir() { Some(p.to_path_buf()) } else { p.parent().map(Path::to_path_buf) })
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."))
    }

}

/// The mode a listing is in, which `runtime/modes/dired.lisp` defines.
const MAJOR_MODE: &str = "dired-mode";

/// Down to the next row that is a file, as marking one does.
fn next_row(editor: &mut Editor) {
    let line = editor.buffer.cursor_line_col().0;
    if let Some(next) = (line + 1..editor.buffer.len_lines()).find(|&l| editor.buffer.row_key(l) != 0) {
        editor.apply(EditorCommand::MoveTo(editor.buffer.row_start(next)));
    }
}

/// `.mp4`, in small letters, or nothing: how a config names a kind of file.
fn dotted(path: &Path) -> String {
    path.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase())).unwrap_or_default()
}

/// One remote entry as a dired line.
///
/// The path is the *tramp name* — `/ssh:host:/etc/nginx.conf` — because that is
/// what every consumer of it wants: `RET` hands it to `find-file`, which parses
/// it straight back into the [`tramp::RemotePath`] it came from, and the
/// modeline shows the machine it is on. A `PathBuf` here is a string with a
/// separator in it and nothing more; nothing ever hands it to `std::fs`.
fn remote_entry(dir: &tramp::RemotePath, e: &tramp::RemoteEntry) -> dired::Entry {
    dired::Entry {
        name: OsString::from(&e.name),
        path: PathBuf::from(dir.join(&e.name).to_string()),
        is_dir: e.is_dir,
        is_symlink: e.is_symlink,
        // ponytail: the remote `ls` prints one record per entry with no room
        // for a link target, so the `-> target` column is blank over ssh. The
        // upgrade is a `readlink` in `list_script`, which costs a field.
        link_target: None,
        len: e.len,
        modified: e.modified,
        // The owner's write bit, which is what the local side's `readonly`
        // means too — `Permissions::readonly` is `mode & 0o222 == 0`, and the
        // login we are connected as is nearly always the owner.
        readonly: e.mode & 0o200 == 0,
        mode: e.mode,
    }
}

/// `..` (and `.`), which the remote listing never sends: [`tramp::list`] drops
/// them, exactly as `read_dir` does, and dired synthesises both.
fn dot_entry(dir: &tramp::RemotePath, name: &str) -> dired::Entry {
    let at = match name {
        ".." => dir.parent().unwrap_or_else(|| dir.clone()),
        _ => dir.clone(),
    };
    dired::Entry {
        name: OsString::from(name),
        path: PathBuf::from(at.to_string()),
        is_dir: true,
        is_symlink: false,
        link_target: None,
        len: 0,
        // Nothing was stat'd, and a round trip for two rows that render as
        // navigation is not worth it, so there is no date to show.
        modified: None,
        readonly: false,
        mode: 0,
    }
}

/// An absolute path is taken as written; anything else is relative to `dir`.
/// It used to be relative to the *process's* directory once it had a separator
/// in it, so `sub/name` typed in a listing went wherever the editor was started.
fn resolve(dir: &Path, answer: &str) -> PathBuf {
    dir.join(answer) // `join` replaces `dir` outright when `answer` is absolute
}

/// One component and no separator: a *name*, which stays in the directory on
/// screen, as opposed to a path, which says where to go.
fn bare(answer: &str) -> bool {
    !answer.starts_with('/') && Path::new(answer).components().count() <= 1
}

/// The machine a dired path names, or `None` for a file on this one.
///
/// Every verb asks this rather than `self.remote`, because a path is what an
/// operation acts on and the listing is only where the path came from: a rename
/// out of a remote directory can be given a local destination, and it has to be
/// told so rather than being run against the wrong filesystem.
fn machine(path: &Path) -> Option<tramp::RemotePath> {
    tramp::parse(&path.to_string_lossy())
}

/// Whether `dir` is on this machine.
pub(crate) fn here(dir: &Path) -> bool {
    machine(dir).is_none()
}

/// Two names of one directory: `/tmp` is `/private/tmp`, and a drop says either.
fn same_directory(a: &Path, b: &Path) -> bool {
    a == b || a.canonicalize().is_ok_and(|a| b.canonicalize().is_ok_and(|b| a == b))
}

/// Whether moving `from` into `dir` is only giving it another name. What cannot be
/// asked is taken for one, and the move then says what is wrong with it.
fn same_disk(from: &Path, dir: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(from), Ok(dir)) = (from.symlink_metadata(), dir.metadata()) {
            return from.dev() == dir.dev();
        }
    }
    true
}

/// The buffers visiting `from` visit `to` now, and those of what is in it when it
/// is a directory, so that the next save does not quietly make the old path again.
fn follow_file(editor: &mut Editor, from: &Path, to: &Path) {
    for buffer in std::iter::once(&mut editor.buffer).chain(&mut editor.others) {
        let below = buffer.path.as_deref().filter(|_| buffer.kind != BufferKind::Dired).and_then(|p| p.strip_prefix(from).ok());
        if let Some(below) = below {
            // Joining nothing would leave a slash at the end.
            buffer.path = Some(if below.as_os_str().is_empty() { to.to_path_buf() } else { to.join(below) });
        }
    }
}

/// Both ends of `rename`/`copy` as remote names, or `None` when both are here.
///
/// A mixed pair is refused rather than guessed at: moving a file between two
/// machines is a read plus a write plus a delete, which is a different feature
/// with its own half-finished state to report. Named by verb, so the message
/// says which key the user pressed.
fn pair(
    verb: &str,
    from: &Path,
    to: &Path,
) -> anyhow::Result<Option<(tramp::RemotePath, tramp::RemotePath)>> {
    match (machine(from), machine(to)) {
        (None, None) => Ok(None),
        (Some(from), Some(to)) => Ok(Some((from, to))),
        _ => anyhow::bail!(
            "cannot {verb} {} to {}: different machines",
            from.display(),
            to.display()
        ),
    }
}

/// A *name*, not a path: one component, so that a prompt answered
/// `../../.ssh/authorized_keys` cannot create anything outside the directory on
/// screen. `zemacs_dired`'s `child` says this for the local half and is private
/// to that crate, and the remote half hands `tramp` a whole path — so it has to
/// be said again here rather than inherited.
fn one_name(answer: &str) -> anyhow::Result<&str> {
    if answer == "."
        || answer == ".."
        || answer.contains('/')
        || answer.contains('\\')
        || answer.contains('\0')
    {
        anyhow::bail!("{answer:?} is not a file name");
    }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_name_stays_in_the_directory() {
        let dir = Path::new("/tmp/things");
        assert_eq!(resolve(dir, "new.txt"), Path::new("/tmp/things/new.txt"));
    }

    #[test]
    fn a_relative_path_is_relative_to_the_listing_and_an_absolute_one_is_as_written() {
        let dir = Path::new("/tmp/things");
        assert_eq!(resolve(dir, "/etc/hosts"), Path::new("/etc/hosts"));
        // Not to wherever the editor was started, which is what "as written"
        // used to mean for these two.
        assert_eq!(resolve(dir, "sub/new.txt"), Path::new("/tmp/things/sub/new.txt"));
        // ...including going up, which is how you move a file out
        assert_eq!(resolve(dir, "../new.txt"), Path::new("/tmp/things/../new.txt"));
    }

    #[test]
    fn names_with_spaces_are_not_split() {
        let dir = Path::new("/tmp");
        assert_eq!(resolve(dir, "two words.md"), Path::new("/tmp/two words.md"));
    }

    /// A listing of three files, with the cursor parked on a real entry.
    fn listing_of_three(name: &str) -> (Dired, Editor, PathBuf) {
        let dir = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["a.txt", "b.txt", "c.txt"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        let mut editor = Editor::default();
        let mut dired = Dired {
            dir: Some(dir.clone()),
            ..Default::default()
        };
        dired.refresh(&mut editor).unwrap();
        onto_a_file(&dired, &mut editor);
        (dired, editor, dir)
    }

    /// Park the cursor on the first real entry, wherever the fixture left it.
    fn onto_a_file(dired: &Dired, editor: &mut Editor) {
        let shown = dired.shown(editor);
        onto(dired, editor, &shown.first().expect("the listing has a real entry").clone());
    }

    fn onto(dired: &Dired, editor: &mut Editor, path: &Path) {
        let line = editor.buffer.row_of(dired.ids[path]).unwrap_or_else(|| panic!("{path:?} is not on the page"));
        editor.apply(EditorCommand::MoveTo(editor.buffer.row_start(line)));
    }

    #[test]
    fn a_file_drop_moves_into_the_visible_listing_and_keeps_existing_files() {
        let (mut dired, mut editor, dir) = listing_of_three("zemacs_dired_file_drop");
        let source = dir.join("incoming");
        std::fs::create_dir(&source).unwrap();
        let pdf = source.join("a paper.pdf");
        let duplicate = source.join("a.txt");
        std::fs::write(&pdf, b"%PDF-1.7").unwrap();
        std::fs::write(&duplicate, "incoming").unwrap();

        editor.load("open copy", Some(pdf.clone()), None);
        let open = editor.buffer.id;
        editor.switch_buffer(1);
        dired.dir = Some(source);
        dired.drop_file(&mut editor, &pdf, None, false);
        let moved = dir.join("a paper.pdf");
        assert!(!pdf.exists());
        assert_eq!(std::fs::read(&moved).unwrap(), b"%PDF-1.7");
        assert_eq!(editor.buffer_by_id(open).unwrap().path.as_ref(), Some(&moved));
        assert!(editor.buffer.slice_string(0, editor.buffer.len_chars()).contains("a paper.pdf"));

        dired.drop_file(&mut editor, &duplicate, None, false);
        assert_eq!(std::fs::read_to_string(&duplicate).unwrap(), "incoming");
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "x");
        assert!(editor.status.contains("already exists"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_pointer_picks_up_the_marked_files_or_only_the_one_under_it() {
        let (mut dired, mut editor, dir) = listing_of_three("zemacs_dired_carried");
        std::fs::create_dir(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/inner"), "x").unwrap();
        dired.open.insert(dir.join("sub"));
        dired.refresh(&mut editor).unwrap();
        let carried = |dired: &mut Dired, editor: &mut Editor, name: &str| {
            let key = dired.ids[&dir.join(name)];
            let (files, leader) = dired.carried(editor, key)?;
            assert!(files.iter().all(|(path, id)| dired.ids[path] == *id));
            let names = files.iter().map(|(p, _)| p.strip_prefix(&dir).unwrap().to_string_lossy().into_owned());
            Ok::<_, String>((names.collect::<Vec<_>>(), leader))
        };
        let one = |name: &str| Ok((vec![name.to_string()], 0));
        assert_eq!(carried(&mut dired, &mut editor, "b.txt"), one("b.txt"));
        assert_eq!(carried(&mut dired, &mut editor, "sub"), one("sub"));

        for name in ["c.txt", "a.txt"] {
            dired.marks.insert(dir.join(name), dired::MARK_SELECT);
        }
        dired.marks.insert(dir.join("sub/inner"), dired::MARK_DELETE);
        dired.refresh(&mut editor).unwrap();
        // As they are on the page, and which of them was pressed.
        assert_eq!(carried(&mut dired, &mut editor, "c.txt"), Ok((vec!["a.txt".into(), "c.txt".into()], 1)));
        // Not marked, and flagged for deletion, which is another thing.
        assert_eq!(carried(&mut dired, &mut editor, "b.txt"), one("b.txt"));
        assert_eq!(carried(&mut dired, &mut editor, "sub/inner"), one("sub/inner"));
        // Marked in a marked directory: it is in there, and goes once.
        dired.marks.insert(dir.join("sub/inner"), dired::MARK_SELECT);
        dired.marks.insert(dir.join("sub"), dired::MARK_SELECT);
        dired.refresh(&mut editor).unwrap();
        let (names, leader) = carried(&mut dired, &mut editor, "sub/inner").unwrap();
        assert_eq!((names.len(), names[leader].as_str()), (3, "sub"));

        // Gone since the page was drawn; `..`; and no row at all.
        std::fs::remove_file(dir.join("b.txt")).unwrap();
        assert_eq!(carried(&mut dired, &mut editor, "b.txt"), Err("b.txt has gone".into()));
        assert!(dired.carried(&mut editor, -1).is_err());
        assert!(dired.carried(&mut editor, 0).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_over_ssh_is_not_picked_up_and_says_why() {
        let (mut dired, mut editor) = remote_dired("/ssh:host:/etc", &[("a.conf", false), ("ssl", true)]);
        dired.buffer = editor.buffer.id;
        let key = dired.ids[Path::new("/ssh:host:/etc/a.conf")];
        let why = dired.carried(&mut editor, key).unwrap_err();
        assert_eq!(why, "a.conf is on host: only files on this computer can be dragged");
        // Nor is anything over there somewhere to drop one.
        let keys: Vec<i64> = dired.ids.values().flat_map(|&id| [id, -id]).collect();
        assert!(dired.directories(&editor.buffer, keys.into_iter()).is_empty());
    }

    #[test]
    fn the_directories_of_a_page_are_its_rows_that_are_and_the_one_above() {
        let (mut dired, mut editor, dir) = listing_of_three("zemacs_dired_directories");
        std::fs::create_dir(dir.join("sub")).unwrap();
        std::os::unix::fs::symlink(dir.join("sub"), dir.join("link")).unwrap();
        dired.refresh(&mut editor).unwrap();
        let keys: Vec<i64> = editor.buffer.row_keys().collect();
        let mut found: Vec<PathBuf> = dired.directories(&editor.buffer, keys.into_iter()).into_values().collect();
        found.sort();
        // `..` by the name of what it is, so that a drop says where it went.
        assert_eq!(found, [dir.parent().unwrap().to_path_buf(), dir.join("link"), dir.join("sub")]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_is_dropped_on_a_directory_goes_in_and_writes_over_nothing() {
        let (mut dired, mut editor, dir) = listing_of_three("zemacs_dired_take_in");
        let sub = dir.join("sub");
        std::fs::create_dir_all(dir.join("tree/deep")).unwrap();
        std::fs::write(dir.join("tree/deep/leaf"), "leaf").unwrap();
        std::fs::create_dir(&sub).unwrap();
        std::fs::write(sub.join("b.txt"), "the other b").unwrap();
        editor.load("leaf", Some(dir.join("tree/deep/leaf")), None);
        let leaf = editor.buffer.id;
        editor.switch_buffer(1);
        dired.marks.insert(dir.join("a.txt"), dired::MARK_SELECT);
        dired.refresh(&mut editor).unwrap();
        let read = |path: PathBuf| std::fs::read_to_string(path).unwrap();
        let from = |names: &[&str]| names.iter().map(|n| dir.join(n)).collect::<Vec<_>>();

        // One of three is refused, and the other two go all the same.
        dired.take_in(&mut editor, &from(&["a.txt", "b.txt", "tree"]), &sub, false);
        assert_eq!((read(sub.join("b.txt")), read(dir.join("b.txt"))), ("the other b".into(), "x".into()));
        assert!(!dir.join("a.txt").exists() && !dir.join("tree").exists());
        assert_eq!((read(sub.join("a.txt")), read(sub.join("tree/deep/leaf"))), ("x".into(), "leaf".into()));
        assert!(editor.status.starts_with("moved 2 files to ") && editor.status.contains("; 1 not: "), "{}", editor.status);
        assert!(editor.status.contains("already exists"), "{}", editor.status);
        // A buffer on a file in a directory that moved goes along, and the mark on
        // what has left does not stay for the next file of that name.
        assert_eq!(editor.buffer_by_id(leaf).unwrap().path, Some(sub.join("tree/deep/leaf")));
        assert!(dired.marks.is_empty());

        // A copy leaves the one it is of.
        dired.take_in(&mut editor, &from(&["c.txt"]), &sub, true);
        assert_eq!((read(dir.join("c.txt")), read(sub.join("c.txt"))), ("x".into(), "x".into()));
        assert!(editor.status.starts_with("copied "), "{}", editor.status);

        // Where it is already, by either name of the place; and into itself.
        dired.take_in(&mut editor, &from(&["c.txt"]), &dir.canonicalize().unwrap(), false);
        assert_eq!(editor.status, "c.txt is there already");
        for copy in [false, true] {
            dired.take_in(&mut editor, &from(&["sub"]), &sub.canonicalize().unwrap().join("tree"), copy);
            assert!(editor.status.contains("sub cannot go into itself"), "{}", editor.status);
        }
        assert_eq!(read(sub.join("tree/deep/leaf")), "leaf");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Walking a tree in a listing moves that listing — into `sub` and back is
    /// one buffer, not three. And the bug as once reported still holds: a
    /// second frame, a dired opened in it from a file, and switching back to
    /// the first frame finds its listing gone, because the second one was
    /// written into it.
    #[test]
    fn a_listing_walks_in_place_and_a_second_one_is_a_second_buffer() {
        let (mut dired, mut editor, first) = listing_of_three("zemacs_dired_two_frames");
        let second = first.join("sub");
        std::fs::create_dir_all(&second).unwrap();
        std::fs::write(second.join("only.txt"), "x").unwrap();
        let listings = |editor: &Editor| {
            editor.buffer_names().iter().filter(|n| !n.starts_with('*')).count()
        };
        let text = |editor: &Editor| editor.buffer.slice_string(0, editor.buffer.len_chars());
        let listing = editor.buffer.id;

        dired.go(&mut editor, second.clone()).unwrap();
        assert_eq!(editor.buffer.id, listing, "walking opened another buffer");
        assert_eq!(editor.buffer.path.as_deref(), Some(second.as_path()));
        assert_eq!(editor.buffer.name(), second.to_string_lossy());
        assert!(text(&editor).contains("only.txt"));
        dired.run(&mut editor, "up");
        assert_eq!(editor.buffer.id, listing);
        assert_eq!(editor.buffer.path.as_deref(), Some(first.as_path()));
        assert_eq!(listings(&editor), 1, "{:?}", editor.buffer_names());

        // The second frame: dired from a buffer that is not a listing.
        editor.switch_buffer(1);
        assert_ne!(editor.buffer.kind, BufferKind::Dired);
        dired.go(&mut editor, second.clone()).unwrap();
        assert_eq!(listings(&editor), 2, "two directories, two buffers: {:?}", editor.buffer_names());
        // Walking the first listing into a directory the second already shows
        // goes to that one rather than naming two buffers alike.
        let other = editor.buffer.id;
        editor.switch_buffer_id(listing);
        dired.go(&mut editor, second.clone()).unwrap();
        assert_eq!(editor.buffer.id, other);
        assert_eq!(listings(&editor), 2, "{:?}", editor.buffer_names());

        // Back to the first listing, the way a frame switch would do it. Its
        // text is still its own: a.txt, not only.txt.
        editor.switch_buffer_id(listing);
        assert_eq!(editor.buffer.path.as_deref(), Some(first.as_path()));
        assert!(editor.buffer.slice_string(0, editor.buffer.len_chars()).contains("a.txt"));
        assert!(!editor.buffer.slice_string(0, editor.buffer.len_chars()).contains("only.txt"));

        // ...and a verb typed into it acts on *its* directory.
        dired.run(&mut editor, "refresh");
        assert_eq!(dired.dir.as_deref(), Some(first.as_path()));
        assert_eq!(listings(&editor), 2, "following made no third buffer");

        let _ = std::fs::remove_dir_all(&first);
    }

    /// The rule `D` lives or dies by. Deleting is not undoable here, so
    /// "which files" has to be exactly Emacs' answer and nothing looser.
    #[test]
    fn delete_takes_the_marks_or_the_line_and_asks_before_either() {
        let (mut dired, mut editor, dir) = listing_of_three("zemacs_dired_delete_one");

        // Nothing marked: the entry under the cursor, alone.
        let one = dired.selected(&editor);
        assert_eq!(one.len(), 1, "unmarked D takes only the current line");
        assert!(one[0].starts_with(&dir));

        // ...and it asks by *name*, not by count, so a wrong line is visible.
        let q = dired.confirm_question(&editor, "delete").unwrap();
        assert!(q.starts_with("Delete ") && q.ends_with('?'), "{q}");
        assert!(q.contains(".txt"), "one file is named in the question: {q}");

        // Marks win over the cursor, and take *all* of them.
        for f in ["a.txt", "c.txt"] {
            dired.marks.insert(dir.join(f), dired::MARK_SELECT);
        }
        assert_eq!(dired.selected(&editor).len(), 2);
        assert_eq!(
            dired.confirm_question(&editor, "delete").as_deref(),
            Some("Delete 2 files?"),
        );

        // `x` is a different set: delete *flags*, not selection marks. Mixing
        // the two would make `D` expunge what `d` flagged, or the reverse.
        assert!(dired.flagged(&editor).is_empty());
        assert_eq!(dired.confirm_question(&editor, "execute"), None);

        // Verbs that cannot lose work are never guarded — a confirmation for a
        // no-op is how people learn to dismiss them unread.
        assert_eq!(dired.confirm_question(&editor, "refresh"), None);
        assert_eq!(dired.confirm_question(&editor, "mark"), None);

        // And the far side of `yes` really does delete, on this machine —
        // `remove_all` is the funnel a remote listing now shares, so this is
        // also the assertion that the fork left the local half alone.
        dired.run(&mut editor, "delete");
        dired.run_confirmed(&mut editor, "delete");
        assert!(!dir.join("a.txt").exists() && !dir.join("c.txt").exists());
        assert!(dir.join("b.txt").exists(), "only the marked ones went");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `+` and `C-c n` ask for a name and create it *here*. Both used to open a
    /// completing file prompt, which is why neither worked: the candidates were
    /// paths — listed from the process's directory, not the one on screen — and
    /// `Prompt::value` prefers the highlighted candidate to the text, so Enter
    /// submitted a path that `zemacs_dired::child` refuses for having a
    /// separator in it.
    #[test]
    fn creating_asks_for_a_name_and_puts_it_in_the_listing_directory() {
        let (mut dired, mut editor, dir) = listing_of_three("zemacs_dired_create");

        for (verb, name) in [("mkdir", "sub"), ("create-file", "notes.txt")] {
            dired.run_confirmed(&mut editor, verb);
            let p = editor.prompt.as_ref().expect("{verb} opens a prompt");
            assert!(p.bare, "{verb} asks for a name, so nothing is completed");
            assert!(dired.awaiting_input(), "{verb}'s answer belongs to dired");
            // No candidates, so what Enter submits is what was typed — the
            // whole of the fix, and the thing `value()` used to override.
            assert_eq!(p.value(), "");

            dired.supply(&mut editor, name);
            assert!(dir.join(name).exists(), "{verb} creates {name} in {dir:?}");
            assert!(!dired.awaiting_input(), "{verb} is done");
        }
        assert!(dir.join("sub").is_dir(), "+ makes a directory, not a file");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `(dired "/some/dir")`, which used to report "unknown dired verb" — the
    /// command carries one string and every verb acts on the directory dired is
    /// already in, so this is the only way Lisp can name one.
    #[test]
    fn a_directory_where_a_verb_goes_lists_that_directory() {
        let (mut dired, mut editor, dir) = listing_of_three("zemacs_dired_open_path");
        let sub = dir.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let real = |p: &Path| p.canonicalize().unwrap();

        dired.run(&mut editor, sub.to_str().unwrap());
        assert_eq!(dired.dir().unwrap(), real(&sub), "{}", editor.status);
        // The buffer only gets a path from a re-list, so this is "it listed it".
        assert_eq!(editor.buffer.path.as_deref(), Some(real(&sub).as_path()));

        // ...and a verb is still a verb, from the same directory it was before.
        dired.run(&mut editor, "up");
        assert_eq!(dired.dir().unwrap(), real(&dir));

        // A string that is neither says so, rather than blaming the verb list
        // for a path that is simply not there.
        dired.run(&mut editor, "/nope/not/here");
        assert!(editor.status.contains("no such verb or directory"), "{}", editor.status);

        let _ = std::fs::remove_dir_all(&dir);
    }

    // --- remote listings --------------------------------------------------

    /// What the app would put on the wire this frame, in the order it would:
    /// the writes, then the re-read behind them. Exactly [`crate::Remote`]'s
    /// `take_from`, minus the worker — a real round trip needs a host, and what
    /// these tests are about is settled before ssh would ever be spawned:
    /// which machine a verb chose, and whether it asked the user first.
    fn sent(dired: &mut Dired) -> Vec<tramp::Op> {
        let mut ops: Vec<tramp::Op> = dired.want_op.drain(..).collect();
        ops.extend(dired.want_list.drain(..).map(tramp::Op::List));
        ops
    }

    /// Answer everything that went out, the way an emptied directory would and
    /// in the order the worker would: one thread, so replies come back as
    /// asked. This is the half that used to happen inside the verb, on this
    /// thread, and now lands frames later.
    fn answered(dired: &mut Dired, editor: &mut Editor, ops: &[tramp::Op]) {
        for op in ops {
            match op {
                tramp::Op::List(dir) => dired.listed(editor, dir, Vec::new()),
                _ => dired.did(editor, &crate::acted_on(op), Ok(tramp::Reply::Done)),
            }
        }
    }

    fn remote_dired(dir: &str, names: &[(&str, bool)]) -> (Dired, Editor) {
        let remote = tramp::parse(dir).expect("a remote name");
        let mut dired = Dired {
            remote: Some(remote.clone()),
            dir: Some(PathBuf::from(remote.to_string())),
            remote_entries: HashMap::from([(remote.to_string(), names
                .iter()
                .map(|(name, is_dir)| tramp::RemoteEntry {
                    name: (*name).into(),
                    is_dir: *is_dir,
                    is_symlink: false,
                    len: 12,
                    mode: 0o644,
                    modified: None,
                })
                .collect())]),
            ..Default::default()
        };
        let mut editor = Editor::default();
        dired.refresh(&mut editor).unwrap();
        onto_a_file(&dired, &mut editor);
        let _ = sent(&mut dired);
        (dired, editor)
    }

    /// One remote listing, one verb, one answer to the prompt it opened, and
    /// everything that went to the host. A verb per listing, because the
    /// re-read that follows one empties the listing it ran in.
    fn verb_answered(dir: &str, verb: &str, answer: &str) -> (Vec<tramp::Op>, Editor) {
        let (mut dired, mut editor) = remote_dired(dir, &[("a.conf", false)]);
        dired.run(&mut editor, verb);
        assert!(dired.awaiting_input(), "{verb} opened no prompt");
        dired.supply(&mut editor, answer);
        assert!(!dired.awaiting_input(), "{verb} is done");
        (sent(&mut dired), editor)
    }

    /// A listing that arrived over ssh renders like any other, and — the part
    /// that matters — nothing in it is ever handed to this machine's
    /// filesystem. Every path it produces is a tramp name that parses straight
    /// back into the host it came from, which is what makes `RET` work.
    #[test]
    fn a_remote_listing_renders_and_its_paths_stay_remote() {
        let (dired, editor) = remote_dired(
            "/ssh:user@host#22:/etc",
            &[("nginx.conf", false), (".hidden", false), ("ssl", true)],
        );

        let text = editor.buffer.text.to_string();
        assert!(text.contains("nginx.conf"), "{text}");
        assert!(text.contains("ssl"), "{text}");
        assert!(!text.contains(".hidden"), "dotfiles are hidden by default:\n{text}");

        let entries: Vec<&dired::Entry> = dired.files.iter().map(|f| &f.entry).collect();
        // `..` is synthesised here exactly as it is locally, and it is the
        // *remote* parent — `Path::parent` would have said `/ssh:user@host#22:`,
        // which tramp reads as the login's home directory.
        assert_eq!(entries[0].name, OsString::from(".."));
        assert_eq!(
            entries[0].path,
            Path::new("/ssh:user@host#22:/")
        );
        // Directories before files, then by name — `dired::sort_entries`, the
        // same one `dired::list` uses.
        let order: Vec<String> = entries
            .iter()
            .map(|e| e.name.to_string_lossy().into_owned())
            .collect();
        assert_eq!(order, ["..", "ssl", "nginx.conf"]);

        for entry in &entries {
            let name = entry.path.to_string_lossy().into_owned();
            let back = tramp::parse(&name).unwrap_or_else(|| panic!("{name} went local"));
            assert_eq!(back.host, "host");
            assert_eq!(back.user.as_deref(), Some("user"));
            assert_eq!(back.port, Some(22));
        }
        assert_eq!(
            entries[2].path,
            Path::new("/ssh:user@host#22:/etc/nginx.conf"),
            "what RET hands to find-file"
        );
    }

    /// Toggling dotfiles, marking and sorting must all be free over a network:
    /// the entries are already here, so none of them may ask for them again.
    #[test]
    fn re_rendering_a_remote_listing_costs_no_round_trip() {
        let (mut dired, mut editor) =
            remote_dired("/ssh:host:/etc", &[("a.conf", false), (".hidden", false)]);
        dired.want_list.clear();

        dired.run(&mut editor, "toggle-hidden");
        assert!(editor.buffer.text.to_string().contains(".hidden"));
        dired.run(&mut editor, "mark");
        assert!(dired.want_list.is_empty(), "a mark asked the host to list again");

        // `g` is the one verb that does re-read, because that is what it is for.
        dired.run(&mut editor, "refresh");
        assert_eq!(dired.want_list.pop().map(|p| p.to_string()).as_deref(), Some("/ssh:host:/etc"));
    }

    /// Walking the remote tree, and the two places `Path` would get it wrong.
    #[test]
    fn entering_and_leaving_a_remote_directory_asks_for_the_right_one() {
        let (mut dired, mut editor) = remote_dired("/ssh:host:/etc", &[("ssl", true)]);

        // `..` from `/etc` is `/`, not the login's home directory — which is
        // what `Path::parent` on `/ssh:host:/etc` would have produced.
        dired.run(&mut editor, "up");
        assert_eq!(dired.want_list.pop().map(|p| p.to_string()).as_deref(), Some("/ssh:host:/"));
        assert_eq!(dired.dir().unwrap(), Path::new("/ssh:host:/"));
        // ...and the entries of the directory we left do not render under it.
        assert!(dired.remote_entries.is_empty());

        // A local dired is untouched by any of this.
        let here = std::env::temp_dir();
        dired.run(&mut editor, here.to_str().unwrap());
        assert!(dired.remote.is_none(), "a local directory went remote");
        assert!(dired.want_list.is_empty(), "a local directory asked ssh to list it");
        assert!(
            editor.buffer.text.to_string().contains("entries"),
            "a local listing was rendered on the spot:\n{}",
            editor.buffer.text
        );
    }

    /// `D` on a remote listing, and the half worth pinning down: it comes
    /// through the *same* funnel as the local one, so it is asked about before
    /// anything reaches the host. A remote delete that skipped the question
    /// because it took a different door is the data-loss shape this file is
    /// built to prevent, and it is one this tree has been bitten by before.
    #[test]
    fn a_remote_delete_asks_first_and_then_goes_to_the_host() {
        let (mut dired, mut editor) = remote_dired("/ssh:host:/etc", &[("a.conf", false)]);

        dired.run(&mut editor, "delete");
        assert!(sent(&mut dired).is_empty(), "it deleted before the user agreed");
        assert!(editor.pending_confirm.is_some(), "nothing was parked");
        let label = editor.prompt.as_ref().expect("a question").label.clone();
        assert!(label.contains("a.conf"), "asked by name: {label}");

        dired.run_confirmed(&mut editor, "delete");
        let ops = sent(&mut dired);
        match &ops[..] {
            [tramp::Op::Delete { path, recursive }, tramp::Op::List(dir)] => {
                assert_eq!(path.to_string(), "/ssh:host:/etc/a.conf");
                // `zemacs_dired::delete` is recursive locally, and a directory
                // left behind because `rm` had no `-r` is a worse surprise.
                assert!(*recursive);
                // ...and the entries in hand are a lie the moment it lands.
                assert_eq!(dir.to_string(), "/ssh:host:/etc");
            }
            other => panic!("{other:?}"),
        }
        // Nothing is *reported* until the host has answered, which is the whole
        // of the change: the editor stays alive across the round trip, so a
        // count claimed before it landed would be a guess.
        assert!(!editor.status.contains("deleted 1"), "{}", editor.status);
        answered(&mut dired, &mut editor, &ops);
        assert!(editor.status.contains("deleted 1"), "{}", editor.status);
    }

    /// `x` is the other door into `remove_all`, and it has to be guarded by the
    /// same check — which is the whole reason the check is in `run`.
    #[test]
    fn a_remote_expunge_asks_once_for_all_of_them() {
        let (mut dired, mut editor) =
            remote_dired("/ssh:host:/etc", &[("a.conf", false), ("b.conf", false)]);
        for name in ["a.conf", "b.conf"] {
            dired.marks.insert(format!("/ssh:host:/etc/{name}").into(), dired::MARK_DELETE);
        }

        dired.run(&mut editor, "execute");
        assert!(sent(&mut dired).is_empty(), "`x` deleted before asking");
        assert_eq!(
            dired.confirm_question(&editor, "execute").as_deref(),
            Some("Delete 2 files?"),
        );

        dired.run_confirmed(&mut editor, "execute");
        // Two deletes and one re-read: one round trip per file, which is the
        // ceiling `want_op` names — but all three are in flight at once now,
        // so it is the host's time rather than the editor's.
        let ops = sent(&mut dired);
        assert_eq!(ops.len(), 3, "{ops:?}");
        assert!(matches!(ops[2], tramp::Op::List(_)), "{ops:?}");

        // Two answers, one sentence: the count outlives the loop that queued
        // them, so `x` over marked files still reports once and not per file.
        answered(&mut dired, &mut editor, &ops[..1]);
        assert!(!editor.status.contains("deleted"), "reported half way: {}", editor.status);
        answered(&mut dired, &mut editor, &ops[1..]);
        assert!(editor.status.contains("deleted 2"), "{}", editor.status);
    }

    /// ...and the other half of that sentence: a host that refuses one of them
    /// is still one message naming which. The synchronous version got this out
    /// of a single `Result`; spread over frames it has to be counted, and a
    /// silent degrade to "some deletes failed" is what that must not become.
    #[test]
    fn a_delete_that_partly_fails_names_what_stayed() {
        let (mut dired, mut editor) = remote_dired(
            "/ssh:host:/etc",
            &[("a.conf", false), ("b.conf", false), ("c.conf", false)],
        );
        for name in ["a.conf", "b.conf", "c.conf"] {
            dired.marks.insert(format!("/ssh:host:/etc/{name}").into(), dired::MARK_SELECT);
        }

        dired.run(&mut editor, "delete");
        dired.run_confirmed(&mut editor, "delete");
        let ops = sent(&mut dired);
        assert_eq!(ops.len(), 4, "three deletes and a re-read: {ops:?}");

        for (i, op) in ops.iter().enumerate() {
            match op {
                tramp::Op::List(dir) => dired.listed(&mut editor, dir, Vec::new()),
                // The middle one is refused, the way a directory you cannot
                // write to refuses one file and not the others.
                _ => dired.did(
                    &mut editor,
                    &crate::acted_on(op),
                    match i {
                        1 => Err(tramp::Error::Refused("Permission denied".into())),
                        _ => Ok(tramp::Reply::Done),
                    },
                ),
            }
        }

        assert!(editor.status.contains("deleted 2"), "{}", editor.status);
        assert!(editor.status.contains("failed 1"), "{}", editor.status);
        assert!(editor.status.contains("b.conf"), "which one stayed: {}", editor.status);
        // ...and the one that stayed keeps its mark, so `D` again retries it
        // and only it.
        assert_eq!(dired.marks.len(), 1, "{:?}", dired.marks);
        assert!(dired.marks.contains_key(Path::new("/ssh:host:/etc/b.conf")));
    }

    /// The bug this whole route exists to close. Every write verb reaches dired
    /// on the far side of a confirmation, and the drain used to live under
    /// `EditorCommand::Dired` — the one arm none of them come through — so the
    /// delete sat in the field until some later, unrelated verb pushed it out.
    #[test]
    fn a_verb_confirmed_still_reaches_the_worker() {
        // A host nothing listens on, so the worker this spawns fails at
        // `connect(2)` rather than acting on anything — the same trick the
        // `Remote` tests in `tests/remote.rs` use.
        let (mut dired, mut editor) =
            remote_dired("/ssh:0.0.0.0#1:/nowhere", &[("a.conf", false)]);

        dired.run(&mut editor, "delete");
        assert!(dired.want_op.is_empty(), "sent before the user agreed");

        // The two halves of a frame in which a confirmation was answered: what
        // `EditorCommand::Confirmed(Dired(..))` does, then what `housekeep`
        // does afterwards — and the second one is unconditional, which is the
        // property being asserted.
        dired.run_confirmed(&mut editor, "delete");
        assert_eq!(dired.want_op.len(), 1, "the verb queued nothing");
        let mut remote = crate::Remote::default();
        remote.take_from(&mut dired);

        assert!(dired.want_op.is_empty(), "queued from `Confirmed` and never sent");
        assert!(dired.want_list.is_empty(), "the re-read behind it was never sent");
        assert_eq!(remote.jobs.len(), 2, "the delete and the re-read");
        assert!(
            remote.jobs.values().any(|job| {
                matches!(job, crate::Job::Dired(p) if p.path == "/nowhere/a.conf")
            }),
            "the delete did not reach the worker: {:?}",
            remote.jobs.len(),
        );
    }

    /// The four verbs that ask for a name, each reaching the host the listing
    /// came from. Where the name *lands* matters as much as the operation:
    /// `Path::join` on `/ssh:host:` — the login's home — would have put it at
    /// the remote root instead, which is a different directory entirely.
    #[test]
    fn the_naming_verbs_reach_the_host_with_the_name_that_was_typed() {
        let (ops, _) = verb_answered("/ssh:host:", "rename", "b.conf");
        match &ops[..] {
            [tramp::Op::Rename { from, to }, tramp::Op::List(_)] => {
                assert_eq!(from.to_string(), "/ssh:host:~/a.conf");
                assert_eq!(to.to_string(), "/ssh:host:~/b.conf");
            }
            other => panic!("rename: {other:?}"),
        }

        // The login travels with the path, since it is half of which host it is.
        let (ops, _) = verb_answered("/ssh:user@host#22:/etc", "copy", "b.conf");
        match &ops[..] {
            [tramp::Op::Copy { from, to }, tramp::Op::List(_)] => {
                assert_eq!(from.to_string(), "/ssh:user@host#22:/etc/a.conf");
                assert_eq!(to.to_string(), "/ssh:user@host#22:/etc/b.conf");
            }
            other => panic!("copy: {other:?}"),
        }

        let (ops, _) = verb_answered("/ssh:host:", "mkdir", "sub");
        match &ops[..] {
            [tramp::Op::Mkdir(p), tramp::Op::List(_)] => {
                assert_eq!(p.to_string(), "/ssh:host:~/sub");
            }
            other => panic!("mkdir: {other:?}"),
        }

        let (ops, _) = verb_answered("/ssh:host:/etc", "create-file", "notes.txt");
        match &ops[..] {
            // `CreateFile`, never a `Write` of nothing: one would truncate a
            // file that is already there, which is what `C-c n` must not do.
            [tramp::Op::CreateFile(p), tramp::Op::List(_)] => {
                assert_eq!(p.to_string(), "/ssh:host:/etc/notes.txt");
            }
            other => panic!("create-file: {other:?}"),
        }
    }

    /// `R` as a move: the marked files go *into* a directory in one answer —
    /// one that did not exist yet — and a file buffer's own file can be moved
    /// without a listing, taking its buffer with it.
    #[test]
    fn rename_moves_the_marked_files_into_a_directory_and_a_buffer_follows_its_file() {
        let (mut dired, mut editor, dir) = listing_of_three("zemacs_dired_move");
        for name in ["a.txt", "b.txt"] {
            dired.marks.insert(dir.join(name), dired::MARK_SELECT);
        }
        dired.run(&mut editor, "rename");
        dired.supply(&mut editor, "sub/deeper/");
        let deeper = dir.join("sub/deeper");
        assert!(deeper.join("a.txt").exists() && deeper.join("b.txt").exists(), "{}", editor.status);
        assert!(!dir.join("a.txt").exists() && dir.join("c.txt").exists());

        // Several files and an answer that is not a directory: nothing moves.
        dired.marks.insert(dir.join("c.txt"), dired::MARK_SELECT);
        std::fs::write(dir.join("d.txt"), "x").unwrap();
        dired.marks.insert(dir.join("d.txt"), dired::MARK_SELECT);
        dired.refresh(&mut editor).unwrap();
        dired.run(&mut editor, "rename");
        dired.supply(&mut editor, "one-name");
        assert!(editor.status.contains("not a directory"), "{}", editor.status);
        assert!(dir.join("c.txt").exists() && dir.join("d.txt").exists());

        // From the file itself: an existing directory means "into it".
        let from = deeper.join("a.txt");
        editor.load("x", Some(from.clone()), None);
        dired.run(&mut editor, "rename");
        dired.supply(&mut editor, &dir.to_string_lossy());
        assert!(dir.join("a.txt").exists() && !from.exists(), "{}", editor.status);
        assert_eq!(editor.buffer.path, Some(dir.join("a.txt")));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The two answers a remote prompt has to refuse: one that would act on
    /// this machine instead of that one, and one that would leave the directory
    /// on screen. Neither may reach the host at all.
    #[test]
    fn a_remote_prompt_refuses_the_answers_that_leave_the_directory() {
        let (mut dired, mut editor) = remote_dired("/ssh:host:/etc", &[("a.conf", false)]);

        dired.run(&mut editor, "rename");
        dired.supply(&mut editor, "/tmp/here.conf");
        assert!(
            editor.status.contains("different machines"),
            "{}",
            editor.status
        );
        assert!(sent(&mut dired).is_empty(), "a rename crossed machines");

        dired.run(&mut editor, "mkdir");
        dired.supply(&mut editor, "../evil");
        assert!(
            editor.status.contains("not a file name"),
            "{}",
            editor.status
        );
        assert!(
            sent(&mut dired).is_empty(),
            "a name with a separator reached the host"
        );
    }

    /// A question names files, and time passes before its answer: the disk, a
    /// redraw, a click and another listing all move what a verb would mean by then.
    #[test]
    fn a_yes_deletes_the_files_the_question_named_and_no_others() {
        let (mut dired, mut editor, dir) = listing_of_three("zemacs_dired_named");
        let left = |dir: &Path| {
            let mut names: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        };
        // The one it asked about goes by another hand, and the cursor lands on the next.
        onto(&dired, &mut editor, &dir.join("a.txt"));
        dired.run(&mut editor, "delete");
        std::fs::remove_file(dir.join("a.txt")).unwrap();
        dired.refresh(&mut editor).unwrap();
        assert_eq!(dired.selected(&editor), [dir.join("b.txt")], "which is the danger");
        dired.run_confirmed(&mut editor, "delete");
        let rest = left(&dir);
        assert!(rest.contains(&"b.txt".to_string()), "{rest:?}: {}", editor.status);

        // Marked, asked about, and something else marked before the yes.
        dired.marks.insert(dir.join("b.txt"), dired::MARK_DELETE);
        dired.run(&mut editor, "execute");
        dired.marks.insert(dir.join("c.txt"), dired::MARK_DELETE);
        dired.run_confirmed(&mut editor, "execute");
        assert!(!dir.join("b.txt").exists() && dir.join("c.txt").exists(), "{:?}", left(&dir));

        // Told no, and then the key on a line that is no file: nothing is asked,
        // and what the first question named is not lying about to be deleted.
        dired.marks.clear();
        onto(&dired, &mut editor, &dir.join("c.txt"));
        dired.run(&mut editor, "delete");
        (editor.prompt, editor.pending_confirm) = (None, None);
        editor.apply(EditorCommand::MoveTo(0));
        dired.run(&mut editor, "delete");
        assert!(editor.pending_confirm.is_none());
        assert!(dir.join("c.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// With two listings, one of which has gone from the disk, the keys pressed
    /// in it are not for the files marked in the other.
    #[test]
    fn a_listing_that_cannot_be_read_has_no_files_to_act_on() {
        let (mut dired, mut editor, dir) = listing_of_three("zemacs_dired_gone");
        let here = editor.buffer.id;
        let gone = dir.join("gone");
        std::fs::create_dir(&gone).unwrap();
        // From a buffer that is no listing, so that it is a second one.
        editor.show_named(BufferKind::Text, Some("elsewhere"), "");
        dired.run(&mut editor, &gone.to_string_lossy());
        let there = editor.buffer.id;
        assert_ne!(here, there);
        editor.switch_buffer_id(here);
        dired.attend(&mut editor, true);
        dired.marks.insert(dir.join("a.txt"), dired::MARK_SELECT);
        dired.marks.insert(dir.join("b.txt"), dired::MARK_DELETE);
        assert_eq!(dired.selected(&editor), [dir.join("a.txt")]);

        std::fs::remove_dir(&gone).unwrap();
        editor.switch_buffer_id(there);
        dired.attend(&mut editor, true);
        assert!(editor.status.starts_with("dired: "), "{}", editor.status);
        // Said once, and not on every frame.
        editor.apply(EditorCommand::Message(String::new()));
        dired.attend(&mut editor, true);
        assert_eq!(editor.status, "");
        for verb in ["delete", "execute", "rename"] {
            dired.run(&mut editor, verb);
            assert!(editor.pending_confirm.is_none() && editor.prompt.is_none(), "{verb} found something");
        }
        // Nor from a buffer that is not a listing at all.
        editor.switch_buffer_id(here);
        dired.attend(&mut editor, true);
        editor.show_named(BufferKind::Text, Some("elsewhere"), "");
        dired.run(&mut editor, "delete");
        assert!(editor.pending_confirm.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A name typed for `R` is a name in the listing `R` was pressed in, and only
    /// an answer to that prompt is one.
    #[test]
    fn a_new_name_is_in_the_directory_it_was_asked_in() {
        let (mut dired, mut editor, dir) = listing_of_three("zemacs_dired_asked");
        let here = editor.buffer.id;
        let other = dir.join("other");
        std::fs::create_dir(&other).unwrap();
        editor.show_named(BufferKind::Text, Some("elsewhere"), "");
        dired.run(&mut editor, &other.to_string_lossy());
        let there = editor.buffer.id;
        editor.switch_buffer_id(here);
        dired.attend(&mut editor, true);

        onto(&dired, &mut editor, &dir.join("a.txt"));
        dired.run(&mut editor, "rename");
        editor.switch_buffer_id(there); // a click in the other window
        dired.attend(&mut editor, true);
        assert!(dired.awaiting_input(), "the prompt is still up");
        dired.supply(&mut editor, "z.txt");
        assert!(dir.join("z.txt").exists() && !other.join("z.txt").exists());

        // Escape, and the next file opened is a file opened.
        editor.switch_buffer_id(here);
        dired.attend(&mut editor, true);
        onto(&dired, &mut editor, &dir.join("b.txt"));
        dired.run(&mut editor, "rename");
        editor.prompt = None;
        dired.attend(&mut editor, true);
        assert!(!dired.awaiting_input());
        // The same when another prompt has taken its place.
        dired.run(&mut editor, "copy");
        editor.open_prompt(PromptKind::File);
        dired.attend(&mut editor, true);
        assert!(!dired.awaiting_input());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `U` clears every mark, where `u` clears one. Asserted because the
    /// difference between them is the whole reason `U` exists.
    #[test]
    fn unmark_all_clears_both_kinds_of_mark() {
        let (mut dired, mut editor, dir) = listing_of_three("zemacs_dired_unmark_all");
        dired.marks.insert(dir.join("a.txt"), dired::MARK_SELECT);
        dired.marks.insert(dir.join("b.txt"), dired::MARK_DELETE);

        dired.run_confirmed(&mut editor, "unmark-all");

        assert!(dired.marks.is_empty());
        assert!(dired.selected(&editor).len() <= 1, "back to the line");
        assert!(dired.flagged(&editor).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A name may hold a newline, and used to be able to make two lines of one
    /// file, so that every row under it meant the file above it. Pressed on the
    /// row after such a name, a key must mean the file that is drawn there.
    #[test]
    fn a_verb_means_the_file_drawn_on_the_row_whatever_the_names_hold() {
        let (mut dired, mut editor, dir) = listing_of_three("zemacs_dired_hostile");
        if std::fs::write(dir.join("aa\nD a.txt"), "x").is_err() {
            return; // a file system that will not have it
        }
        dired.refresh(&mut editor).unwrap();
        assert_eq!(editor.buffer.len_lines(), 3 + 1 + 4, "{}", editor.buffer.text);
        onto(&dired, &mut editor, &dir.join("b.txt"));
        assert_eq!(dired.selected(&editor), [dir.join("b.txt")]);
        dired.run(&mut editor, "delete");
        dired.run_confirmed(&mut editor, "delete");
        assert!(!dir.join("b.txt").exists());
        assert!(dir.join("aa\nD a.txt").exists() && dir.join("a.txt").exists() && dir.join("c.txt").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// What a config filters out of the page is out of reach of the page's keys:
    /// `t` then `D` on a listing of one kind of file is about that kind.
    #[test]
    fn a_file_the_page_does_not_show_is_not_acted_on() {
        let (mut dired, mut editor, dir) = listing_of_three("zemacs_dired_filtered");
        dired.marks.insert(dir.join("a.txt"), dired::MARK_SELECT);
        dired.marks.insert(dir.join("b.txt"), dired::MARK_SELECT);
        // Drawn by Lisp, say, with everything but `b` left out.
        let row = |name: &str| PageRow {
            key: dired.ids[&dir.join(name)],
            cells: vec![PageCell { text: name.into(), ..Default::default() }],
            ..Default::default()
        };
        let page = vec![row("b.txt")];
        editor.draw_page(editor.buffer.id, page, PageCursor::First);
        assert_eq!(dired.selected(&editor), [dir.join("b.txt")]);
        dired.run(&mut editor, "toggle-marks");
        assert!(dired.marks.contains_key(&dir.join("a.txt")), "a mark that cannot be seen was changed");
        assert!(!dired.marks.contains_key(&dir.join("b.txt")));
        assert!(!dired.marks.contains_key(&dir.join("c.txt")), "a file that cannot be seen was marked");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A directory opened in place: its files are on the page, a verb on one of
    /// them is about it and not about its namesake above, and the same key from
    /// inside closes it again.
    #[test]
    fn a_directory_opens_in_place_and_its_files_are_themselves() {
        let (mut dired, mut editor, dir) = listing_of_three("zemacs_dired_in_place");
        let sub = dir.join("sub");
        std::fs::create_dir(&sub).unwrap();
        std::fs::write(sub.join("a.txt"), "the other one").unwrap();
        dired.refresh(&mut editor).unwrap();
        onto(&dired, &mut editor, &sub);
        dired.run(&mut editor, "toggle-open");
        onto(&dired, &mut editor, &sub.join("a.txt"));
        dired.run(&mut editor, "rename");
        assert_eq!(editor.prompt.as_ref().unwrap().text, "sub/a.txt", "offered where it is");
        dired.supply(&mut editor, "sub/b.txt");
        assert!(sub.join("b.txt").exists() && dir.join("a.txt").exists(), "{}", editor.status);

        onto(&dired, &mut editor, &sub.join("b.txt"));
        dired.run(&mut editor, "toggle-open");
        assert!(editor.buffer.row_of(dired.ids[&sub.join("b.txt")]).is_none(), "it stayed open");
        assert_eq!(dired.selected(&editor), [sub.clone()], "on the directory it closed");

        // Marked with something in it marked too, it goes once.
        dired.run(&mut editor, "toggle-open");
        dired.marks.insert(sub.clone(), dired::MARK_SELECT);
        dired.marks.insert(sub.join("b.txt"), dired::MARK_SELECT);
        dired.draw(&mut editor);
        assert_eq!(dired.selected(&editor), [sub.clone()]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The cursor on the row called `name`, `..` or `.`, and its number.
    fn onto_the_dot(dired: &Dired, editor: &mut Editor, name: &str) -> i64 {
        let id = dired.files.iter().find(|f| f.entry.name == name).unwrap_or_else(|| panic!("no {name}")).id;
        let line = editor.buffer.row_of(id).unwrap_or_else(|| panic!("{name} is not on the page"));
        editor.apply(EditorCommand::MoveTo(editor.buffer.row_start(line)));
        id
    }

    /// The danger in a row that is a directory and not a file of this one: every
    /// verb pressed on it, or on everything, must leave the directory above alone.
    #[test]
    fn no_verb_acts_on_the_directory_above_from_its_row() {
        let (mut dired, mut editor, dir) = listing_of_three("zemacs_dired_dots");
        dired.run(&mut editor, "toggle-hidden"); // `.` is a row as well
        for name in ["..", "."] {
            let id = onto_the_dot(&dired, &mut editor, name);
            assert!(id < 0, "{name} goes by a file's number");
            for verb in ["delete", "rename", "copy", "copy-filename", "copy-path", "mark", "flag-delete"] {
                onto_the_dot(&dired, &mut editor, name);
                editor.apply(EditorCommand::Message(String::new()));
                dired.run(&mut editor, verb);
                assert_eq!(editor.status, "dired: no file on this line", "{verb} on {name}");
                // The far side of a yes that was never asked for.
                onto_the_dot(&dired, &mut editor, name); // marking steps down
                dired.run_confirmed(&mut editor, verb);
                assert!(editor.pending_confirm.is_none() && editor.prompt.is_none(), "{verb} on {name} asked");
                assert!(!dired.awaiting_input() && dired.marks.is_empty(), "{verb} took {name}");
            }
            for verb in ["execute", "unmark", "toggle-open"] {
                onto_the_dot(&dired, &mut editor, name);
                dired.run(&mut editor, verb);
                assert!(editor.pending_confirm.is_none() && dired.marks.is_empty(), "{verb} took {name}");
                assert!(dired.open.is_empty(), "{verb} opened {name} in place");
            }
            // By number, as Lisp marks, and by the number its path has.
            dired.run(&mut editor, &format!("mark-ids D {id} {}", -id));
            assert!(dired.marks.is_empty(), "{name} was marked by number");
        }

        // Everything is the three files, and with some marked `D' on `..' is them.
        dired.run(&mut editor, "toggle-marks");
        let mut marked: Vec<_> = dired.marks.keys().cloned().collect();
        marked.sort();
        let three = ["a.txt", "b.txt", "c.txt"].map(|f| dir.join(f));
        assert_eq!(marked, three);
        onto_the_dot(&dired, &mut editor, "..");
        dired.run(&mut editor, "delete");
        assert!(editor.prompt.as_ref().unwrap().label.contains("Delete 3 files?"));
        dired.run_confirmed(&mut editor, "delete");
        assert!(dir.is_dir() && std::fs::read_dir(&dir).unwrap().next().is_none(), "{}", editor.status);

        // Nothing left but the way up, and a file dropped on it lands in here.
        dired.run(&mut editor, "toggle-hidden");
        assert_eq!(dired.files.len(), 1);
        onto_the_dot(&dired, &mut editor, "..");
        dired.run(&mut editor, "delete");
        assert!(editor.status.contains("no file on this line"), "{}", editor.status);
        let outside = dir.with_extension("dropped");
        std::fs::write(&outside, "x").unwrap();
        dired.drop_file(&mut editor, &outside, None, false);
        assert!(dir.join(outside.file_name().unwrap()).exists(), "{}", editor.status);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// `RET` on `..` is `-`, which is by name: out of a link is to where the link
    /// is. A listing opens on its first file and not on `..`, unless it has none.
    #[test]
    fn opening_the_row_above_the_files_is_going_up() {
        let (mut dired, mut editor, dir) = listing_of_three("zemacs_dired_dots_up");
        let (deep, link) = (dir.join("real/deep"), dir.join("link"));
        std::fs::create_dir_all(&deep).unwrap();
        std::os::unix::fs::symlink(&deep, &link).unwrap();
        for from in [dir.join("real"), link] {
            dired.go(&mut editor, from.clone()).unwrap();
            onto_the_dot(&dired, &mut editor, "..");
            dired.run(&mut editor, "enter");
            assert_eq!(dired.dir().unwrap(), dir, "{}", editor.status);
            assert_eq!(dired.selected(&editor), [from], "not on what it came out of");
        }

        dired.go(&mut editor, deep).unwrap();
        let on = |editor: &Editor| editor.buffer.row_key(editor.buffer.cursor_line_col().0);
        assert!(on(&editor) < 0, "nowhere to be but `..`:\n{}", editor.buffer.text);
        dired.go(&mut editor, dir.clone()).unwrap();
        assert_eq!(on(&editor), dired.files.iter().find(|f| !f.entry.is_dot()).unwrap().id);
        assert!(editor.buffer.row_of(dired.files[0].id).is_some_and(|line| line < editor.buffer.cursor_line_col().0));
        std::fs::remove_dir_all(&dir).unwrap();

        // Above `/` there is nothing, and no row that says there is.
        dired.go(&mut editor, PathBuf::from("/")).unwrap();
        assert!(dired.files.iter().all(|f| f.entry.name != ".."));
        dired.run(&mut editor, "up");
        assert_eq!(dired.dir().unwrap(), Path::new("/"));
    }

    /// The same over ssh, where `..` goes by the real name of the directory above,
    /// which is that of a file in another listing.
    #[test]
    fn a_remote_listing_goes_up_by_its_row_and_shares_nothing_with_it() {
        let etc = PathBuf::from("/ssh:host:/etc");
        let (mut dired, mut editor) = remote_dired("/ssh:host:/etc/ssl", &[("a.pem", false)]);
        let entry = |name: &str| tramp::RemoteEntry {
            name: name.into(),
            is_dir: true,
            is_symlink: false,
            len: 0,
            mode: 0o755,
            modified: None,
        };
        // Marked and opened in a listing of `/` in another window, say.
        dired.remote_entries.insert("/ssh:host:/etc".into(), vec![entry("apt")]);
        dired.marks.insert(etc.clone(), dired::MARK_DELETE);
        dired.open.insert(etc.clone());
        dired.run(&mut editor, "redraw");
        dired.read().unwrap();
        onto_the_dot(&dired, &mut editor, "..");
        let up = dired.row(dired.row_at_cursor(&editor).unwrap());
        assert_eq!((up.name.as_str(), up.mark, up.open), ("..", None, false));
        assert_eq!(dired.files.len(), 2, "it was opened in place");
        assert_eq!(up.id, -dired.ids[&etc]);
        assert!(dired.selected(&editor).is_empty() && dired.flagged(&editor).is_empty());

        dired.run(&mut editor, "enter");
        let ops = sent(&mut dired);
        assert!(matches!(&ops[..], [tramp::Op::List(dir)] if dir.to_string() == "/ssh:host:/etc"), "{ops:?}");
        dired.listed(&mut editor, &tramp::parse("/ssh:host:/etc").unwrap(), vec![entry("apt"), entry("ssl")]);
        assert_eq!(dired.selected(&editor), [etc.join("ssl")], "not on what it came out of");

        // At the top, and in a home whose parent has no name, there is no row.
        for top in ["/ssh:host:/", "/ssh:host:"] {
            let (dired, _) = remote_dired(top, &[("x", true)]);
            assert_eq!(dired.files.len(), 1, "{top}");
        }
    }

    /// Up is onto the directory you came out of, and a file made is where the
    /// cursor goes.
    #[test]
    fn the_cursor_goes_to_what_the_verb_was_about() {
        let (mut dired, mut editor, dir) = listing_of_three("zemacs_dired_cursor");
        let sub = dir.join("sub");
        std::fs::create_dir(&sub).unwrap();
        dired.go(&mut editor, sub.clone()).unwrap();
        dired.run(&mut editor, "up");
        assert_eq!(dired.selected(&editor), [sub]);
        dired.run(&mut editor, "create-file");
        dired.supply(&mut editor, "b2.txt");
        assert_eq!(dired.selected(&editor), [dir.join("b2.txt")]);
        // A directory that cannot be read leaves you where you were.
        let gone = dir.join("gone");
        assert!(dired.go(&mut editor, gone).is_err());
        assert_eq!(dired.dir().unwrap(), dir);
        assert_eq!(editor.buffer.name(), dir.to_string_lossy());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Somebody else's change to the directory shows up without a key, behind
    /// another buffer as well, and without taking the keyboard.
    #[test]
    fn a_change_on_disk_reaches_the_page_by_itself() {
        let (mut dired, mut editor, dir) = listing_of_three("zemacs_dired_watch");
        let listing = editor.buffer.id;
        let shown = |editor: &Editor| editor.buffer_by_id(listing).unwrap().text.to_string();
        assert_eq!(dired.watched().collect::<Vec<_>>(), [dir.clone()]);
        editor.apply(EditorCommand::CreateBuffer("*notes*".into()));
        dired.attend(&mut editor, true);
        std::fs::write(dir.join("new.txt"), "x").unwrap();
        dired.attend(&mut editor, true);
        assert!(shown(&editor).contains("new.txt"), "{}", shown(&editor));
        assert_eq!(editor.buffer.name(), "*notes*");
        std::fs::remove_dir_all(&dir).unwrap();
        dired.attend(&mut editor, true);
        assert!(editor.status.contains("dired:"), "{}", editor.status);
    }

    /// With Lisp drawing, a verb asks for a page and does not draw one, except
    /// where the page in the buffer is of another directory.
    #[test]
    fn lisp_is_asked_to_draw_and_a_new_directory_does_not_wait_for_it() {
        let (mut dired, mut editor, dir) = listing_of_three("zemacs_dired_lisp");
        std::fs::create_dir(dir.join("sub")).unwrap();
        dired.run(&mut editor, "lisp-draws");
        assert!(std::mem::take(&mut dired.want_draw));
        let before = editor.buffer.text.to_string();
        dired.run(&mut editor, "mark");
        assert!(std::mem::take(&mut dired.want_draw));
        assert_eq!(editor.buffer.text.to_string(), before, "drawn twice, once plainly");
        assert_eq!(editor.listing.files.iter().filter(|f| f.mark.is_some()).count(), 1);

        dired.run(&mut editor, dir.join("sub").to_str().unwrap());
        assert!(dired.want_draw);
        assert!(!editor.buffer.text.to_string().contains("a.txt"), "the old page stayed up");
        assert_eq!(editor.listing.cursor, PageCursor::First, "Lisp was not told where the cursor goes");

        // A kind of file a config opens its own way.
        dired.run(&mut editor, "opener .TXT");
        dired.run(&mut editor, "up");
        onto(&dired, &mut editor, &dir.canonicalize().unwrap().join("a.txt"));
        dired.run(&mut editor, "enter");
        assert!(dired.open_with.is_some() && dired.open_file.is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

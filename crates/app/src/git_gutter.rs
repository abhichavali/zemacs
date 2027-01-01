//! The git half of the marks beside changed lines: when to ask git again, the
//! thread that asks, and the inline blame.
//!
//! What is compared is the text in the *buffer*, unsaved edits included, with
//! the file as git's index has it, so staging a hunk takes its marks away and
//! saving changes nothing. The answer is char offsets worked out against the
//! text that was sent, and the edits made since are replayed over them before
//! they reach the buffer; from there `Buffer::splice` keeps them in place. So a
//! late answer is never drawn on the wrong line, and there is no hurry.
//!
//! # When git runs
//!
//! Once when a file is first on screen, once when its typing pauses
//! ([`SETTLE`]), and once when the index changes. Only for files on screen: a
//! parked one is caught up when it is next shown. An idle editor runs nothing.
//! What it does is two `stat`s a second for each repository, its index and `HEAD`,
//! on the auto-revert sweep, and the sweep's kqueue watches those files too (see
//! `Revert::also`), so a `git add` or a `git switch` in a shell shows at once.
//!
//! The index's text is read once per version of the index and kept. After that
//! a refresh is one `git diff`, and none at all when the texts are equal.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};

use zemacs_core::{hunk_at, Buffer, GitHunk, GitMarks, HunkKind, Rope};
use zemacs_git as git;

use super::*;

/// Quiet after an edit before git is asked what changed. The marks move with
/// the text meanwhile, so this only delays a *new* one.
const SETTLE: Duration = Duration::from_millis(120);

/// How long the cursor rests on a line before its blame is asked for.
const REST: Duration = Duration::from_millis(300);

/// The largest text compared, in bytes. Past it a diff is a second of git per
/// pause in the typing, over a file nobody wrote by hand.
const MAX_BYTES: usize = 4 << 20;

/// Which version of a file this is. The inode as well as the time, because git
/// replaces its index by renaming a new one over it.
type Stamp = (std::time::SystemTime, u64, u64);

/// The index's, and that of the file naming the branch beside it: a branch made and
/// switched to in one go moves only the second.
type Stamps = (Option<Stamp>, Option<Stamp>);

fn stamps(index: &Path) -> Stamps {
    (stamp(index), stamp(&index.with_file_name("HEAD")))
}

fn stamp(path: &Path) -> Option<Stamp> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len(), meta.ino()))
}

/// One question for the thread.
struct Ask {
    buffer: BufferId,
    /// The buffer's change count when `text` was taken.
    version: u64,
    path: PathBuf,
    text: Rope,
    /// Stage the change on this line (zero-based) before answering.
    stage: Option<usize>,
}

struct Answer {
    buffer: BufferId,
    version: u64,
    path: PathBuf,
    /// `None` outside a repository.
    at: Option<git::Tracked>,
    /// The index and `HEAD` as they were *before* they were read, so a change made
    /// meanwhile still looks like one.
    index: Stamps,
    hunks: Vec<GitHunk>,
    branch: Option<String>,
    /// What to say about the staging that was asked for.
    said: Option<String>,
}

/// What is known about one buffer's file.
struct Seen {
    path: PathBuf,
    /// The change count git was last asked about, or is due to be.
    version: Option<u64>,
    due: Option<Instant>,
    /// A question is out. Its answer wakes the loop, so nothing waits on a clock.
    busy: bool,
    /// The index has moved. Kept apart from `due` because a buffer that is not
    /// on screen must not set a timer nothing will act on.
    stale: bool,
    at: Option<git::Tracked>,
    index: Stamps,
}

pub(crate) struct Gutter {
    ask: Sender<Ask>,
    answers: Receiver<Answer>,
    seen: HashMap<BufferId, Seen>,
    /// When [`Gutter::poll`] next has something to do, for `App::park_ms`.
    next: Option<Instant>,
    blame: Blame,
}

/// The blame shown, or being waited for: one line at a time.
struct Blame {
    /// The buffer, line and change count it is about.
    about: Option<(BufferId, usize, u64)>,
    since: Instant,
    asked: bool,
    /// One git at a time. Blame reads history, so on a file with a lot of it
    /// one can take seconds.
    ///
    /// ponytail: it is waited out rather than killed when the cursor moves on.
    /// The upgrade is holding on to the child.
    busy: bool,
    tell: Sender<((BufferId, usize, u64), Option<String>)>,
    told: Receiver<((BufferId, usize, u64), Option<String>)>,
}

impl Default for Gutter {
    fn default() -> Self {
        let (ask, asked) = channel::<Ask>();
        let (answer, answers) = channel();
        std::thread::Builder::new()
            .name("zemacs-git-gutter".into())
            .spawn(move || {
                let mut desk = Desk::default();
                while let Ok(ask) = asked.recv() {
                    if answer.send(desk.answer(ask)).is_err() {
                        return; // the app is gone
                    }
                    // `adopt` and `poll_blame` ask for the frame, when what the
                    // answer says is not what is drawn.
                    zemacs_core::wake_quietly();
                }
            })
            .expect("failed to spawn the git gutter thread");
        let (tell, told) = channel();
        Self {
            ask,
            answers,
            seen: HashMap::new(),
            next: None,
            blame: Blame { about: None, since: Instant::now(), asked: false, busy: false, tell, told },
        }
    }
}

/// The file git could be asked about, or why it cannot be.
fn file_of(buffer: &Buffer) -> Result<&Path, &'static str> {
    let path = buffer.path.as_deref().filter(|_| buffer.kind == BufferKind::Text);
    let Some(path) = path else { return Err("no file behind this buffer") };
    // ponytail: a remote file has no marks. Each refresh would be ssh round
    // trips, and the stat that notices the index another every second. The
    // upgrade is this thread asking through the tramp worker, on a slower clock.
    if tramp::parse(&path.to_string_lossy()).is_some() {
        return Err("no git marks over ssh");
    }
    if buffer.codec.is_some() {
        return Err("this buffer shows a rendering of its file");
    }
    if buffer.text.len_bytes() > MAX_BYTES {
        return Err("file too large for git marks");
    }
    Ok(path)
}

impl Gutter {
    /// Take in what git answered and ask what is due. Every frame, so nothing
    /// here may cost anything when nothing changed.
    pub(crate) fn poll(&mut self, editor: &mut Editor) {
        self.next = None;
        while let Ok(answer) = self.answers.try_recv() {
            self.adopt(editor, answer);
        }
        if editor.settings.git_gutter {
            self.refresh(editor);
        } else if !self.seen.is_empty() {
            for (id, _) in self.seen.drain() {
                forget(editor, id);
            }
        }
        self.poll_blame(editor);
    }

    fn refresh(&mut self, editor: &mut Editor) {
        self.seen.retain(|id, _| editor.buffers().any(|b| b.id == *id));
        let mut shown: Vec<BufferId> = std::iter::once(editor.buffer.id)
            .chain(editor.frames.iter().flat_map(|f| f.windows.iter().map(|w| w.buffer)))
            .collect();
        shown.sort_unstable();
        shown.dedup();
        let now = Instant::now();
        for id in shown {
            let Some(buffer) = editor.buffer_by_id(id) else { continue };
            let path = match file_of(buffer) {
                Ok(path) => path,
                Err(_) => {
                    if self.seen.remove(&id).is_some() {
                        forget(editor, id);
                    }
                    continue;
                }
            };
            let version = buffer.change_count();
            let seen = match self.seen.get_mut(&id) {
                Some(seen) if seen.path == path => seen,
                // First sight, or `:w` under another name.
                _ => {
                    let seen = Seen {
                        path: path.to_path_buf(),
                        version: Some(version),
                        due: Some(now),
                        busy: false,
                        stale: false,
                        at: None,
                        index: (None, None),
                    };
                    self.seen.insert(id, seen);
                    self.seen.get_mut(&id).expect("just put there")
                }
            };
            if seen.version != Some(version) {
                seen.version = Some(version);
                seen.due = Some(now + SETTLE);
            }
            if std::mem::take(&mut seen.stale) {
                seen.due.get_or_insert(now);
            }
            match seen.due {
                Some(due) if !seen.busy && due <= now => {
                    seen.due = None;
                    seen.busy = true;
                    let _ = self.ask.send(Ask {
                        buffer: id,
                        version,
                        path: seen.path.clone(),
                        text: buffer.text.clone(),
                        stage: None,
                    });
                }
                Some(due) if !seen.busy => {
                    self.next = Some(self.next.map_or(due, |n| n.min(due)));
                }
                _ => {}
            }
        }
    }

    fn adopt(&mut self, editor: &mut Editor, answer: Answer) {
        if let Some(said) = answer.said {
            editor.apply(EditorCommand::Message(said));
        }
        // Gone since, or renamed, or the marks were turned off meanwhile.
        let Some(seen) = self.seen.get_mut(&answer.buffer).filter(|s| s.path == answer.path) else {
            return;
        };
        seen.busy = false;
        seen.at = answer.at;
        seen.index = answer.index;
        let Some(buffer) = editor.buffer_by_id_mut(answer.buffer) else { return };
        // Typed over since the text was sent. `None` is more edits than the log
        // holds, and those edits have already made the next question due.
        let Some(later) = buffer.changes_since(answer.version) else { return };
        // As the file was opened and not as git spells it, which has followed every link
        // on the way there.
        let root = seen.at.as_ref().filter(|at| seen.path.ends_with(&at.path)).and_then(|at| {
            let up = at.path.components().count();
            seen.path.ancestors().nth(up).map(Path::to_path_buf)
        });
        let mut marks = GitMarks { hunks: answer.hunks, branch: answer.branch, root, blame: None };
        for c in later {
            marks.adjust(c.start, c.old_end - c.start, c.new_end - c.start);
        }
        let same = |a: &GitMarks, b: &GitMarks| (&a.hunks, &a.branch, &a.root) == (&b.hunks, &b.branch, &b.root);
        if !same(&buffer.git, &marks) {
            marks.blame = buffer.git.blame.take();
            buffer.git = marks;
            editor.touch();
        }
    }

    /// The index files behind the buffers seen so far and the `HEAD` beside each,
    /// for the watcher.
    pub(crate) fn watched(&self) -> Vec<PathBuf> {
        self.indexes().into_iter().flat_map(|index| [index.with_file_name("HEAD"), index]).collect()
    }

    fn indexes(&self) -> Vec<PathBuf> {
        let mut all: Vec<PathBuf> =
            self.seen.values().filter_map(|s| s.at.as_ref()).map(|at| at.index.clone()).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// Notice an index that moved: `git add`, a commit, a checkout, from magit
    /// or from anywhere else.
    pub(crate) fn check_indexes(&mut self) {
        for index in self.indexes() {
            let now = stamps(&index);
            for seen in self.seen.values_mut() {
                if seen.at.as_ref().is_some_and(|at| at.index == index) && seen.index != now {
                    // Taken as seen, so an index that vanished is asked about
                    // once. With a question already out too: the watcher fires
                    // once per change, and the next look is seconds away.
                    seen.index = now;
                    seen.stale = true;
                    self.blame.asked = false; // a commit answers for lines it did not before
                }
            }
        }
    }

    /// Stage the change the cursor is in. What it is gets worked out again from
    /// the text as it is now, so a key pressed before the marks have caught up
    /// stages what is on the screen.
    pub(crate) fn stage(&mut self, editor: &mut Editor) {
        let buffer = &editor.buffer;
        match file_of(buffer) {
            Ok(path) => {
                let _ = self.ask.send(Ask {
                    buffer: buffer.id,
                    version: buffer.change_count(),
                    path: path.to_path_buf(),
                    text: buffer.text.clone(),
                    stage: Some(buffer.cursor_line_col().0),
                });
            }
            Err(why) => editor.apply(EditorCommand::Message(format!("git: {why}"))),
        }
    }

    /// How long until [`Gutter::poll`] has something to do.
    pub(crate) fn park(&self) -> Option<Duration> {
        self.next.map(|at| at.saturating_duration_since(Instant::now()))
    }

    fn poll_blame(&mut self, editor: &mut Editor) {
        while let Ok((about, text)) = self.blame.told.try_recv() {
            self.blame.busy = false;
            if self.blame.about != Some(about) {
                continue; // the cursor has left
            }
            if let Some(buffer) = editor.buffer_by_id_mut(about.0) {
                buffer.git.blame = text.map(|t| (buffer.line_start(about.1), t));
                editor.touch();
            }
        }
        let buffer = &editor.buffer;
        let about = (editor.settings.inline_blame && file_of(buffer).is_ok())
            .then(|| (buffer.id, buffer.cursor_line_col().0, buffer.change_count()));
        if about != self.blame.about {
            // The one on screen names a line the cursor is no longer on.
            if let Some((id, ..)) = std::mem::replace(&mut self.blame.about, about) {
                if editor.buffer_by_id_mut(id).is_some_and(|b| b.git.blame.take().is_some()) {
                    editor.touch();
                }
            }
            self.blame.since = Instant::now();
            self.blame.asked = false;
        }
        let Some(about) = about.filter(|_| !self.blame.asked && !self.blame.busy) else { return };
        let due = self.blame.since + REST;
        if due > Instant::now() {
            self.next = Some(self.next.map_or(due, |n| n.min(due)));
            return;
        }
        self.blame.asked = true;
        let buffer = &editor.buffer;
        let (text, path) = (buffer.text.clone(), buffer.path.clone().unwrap_or_default());
        let at = self.seen.get(&about.0).and_then(|s| s.at.clone());
        let tell = self.blame.tell.clone();
        self.blame.busy = std::thread::Builder::new()
            .name("zemacs-git-blame".into())
            .spawn(move || {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs() as i64);
                let said = at
                    .or_else(|| git::locate(&path))
                    .and_then(|at| git::blame_line(&at, &text.to_string(), about.1, now));
                let _ = tell.send((about, said));
                zemacs_core::wake_quietly();
            })
            .is_ok();
    }
}

fn forget(editor: &mut Editor, id: BufferId) {
    if let Some(buffer) = editor.buffer_by_id_mut(id) {
        buffer.git.clear();
        editor.touch();
    }
}

/// The thread's side: what it remembers between questions.
#[derive(Default)]
struct Desk {
    /// Where each file lives, once git has said. Files outside a repository are
    /// not kept: finding that out is a few `stat`s, and `git init` ends it.
    places: HashMap<PathBuf, git::Tracked>,
    /// The index's text of each file, and which index it was read from.
    bases: HashMap<PathBuf, (Option<Stamp>, Option<String>)>,
}

impl Desk {
    fn answer(&mut self, ask: Ask) -> Answer {
        let mut answer = Answer {
            buffer: ask.buffer,
            version: ask.version,
            at: None,
            index: (None, None),
            hunks: Vec::new(),
            branch: None,
            said: None,
            path: ask.path,
        };
        let name = answer.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if !self.places.contains_key(&answer.path) {
            match git::locate(&answer.path) {
                Some(at) => {
                    self.places.insert(answer.path.clone(), at);
                }
                None => {
                    answer.said = ask.stage.map(|_| format!("git: {name} is not in a repository"));
                    return answer;
                }
            }
        }
        let at = self.places[&answer.path].clone();
        let text = ask.text.to_string();
        answer.index = stamps(&at.index);
        answer.branch = git::branch(&at);
        let mut base = self.base(&at, &answer.path, answer.index.0);
        if let Some(line) = ask.stage {
            answer.said = Some(match &base {
                None => format!("git: {name} is not in the index, so there is no hunk to stage"),
                Some(base) => match stage(&at, base, &text, &ask.text, line) {
                    Ok(said) => said,
                    Err(e) => format!("git: {e:#}"),
                },
            });
            answer.index = stamps(&at.index);
            base = self.base(&at, &answer.path, answer.index.0);
        }
        if let Some(base) = &base {
            // Nothing said when git fails here: nobody asked, and the marks are
            // simply not there.
            answer.hunks = anchored(&git::changes(base, &text).unwrap_or_default(), &text);
        }
        answer.at = Some(at);
        answer
    }

    fn base(&mut self, at: &git::Tracked, path: &Path, now: Option<Stamp>) -> Option<String> {
        if let Some((then, text)) = self.bases.get(path) {
            if *then == now {
                return text.clone();
            }
        }
        // ponytail: forgets the lot rather than the oldest, since a refill is one
        // git per file still on screen. A real LRU if anyone cycles through
        // more files than this.
        if self.bases.len() >= 32 {
            self.bases.clear();
        }
        let text = git::indexed(at).filter(|t| t.len() <= MAX_BYTES);
        self.bases.insert(path.to_path_buf(), (now, text.clone()));
        text
    }
}

fn stage(at: &git::Tracked, base: &str, text: &str, rope: &Rope, line: usize) -> anyhow::Result<String> {
    let changes = git::changes(base, text)?;
    let hunks = anchored(&changes, text);
    let Some(i) = hunk_at(&hunks, rope, line) else {
        anyhow::bail!("no change on this line to stage");
    };
    git::stage_change(at, base, text, &changes[i])?;
    Ok(format!("staged the hunk at line {}", hunks[i].lines(rope).0 + 1))
}

/// Git's line numbers as char offsets into `text`.
///
/// Counted here rather than asked of the rope, whose idea of a line also ends
/// at a form feed and at Unicode's separators; git's ends at `\n`.
pub(crate) fn anchored(changes: &[git::Change], text: &str) -> Vec<GitHunk> {
    let mut starts = vec![0];
    starts.extend(text.split_inclusive('\n').scan(0, |at, line| {
        *at += line.chars().count();
        Some(*at)
    }));
    let at = |line: usize| starts[line.min(starts.len() - 1)];
    changes
        .iter()
        .map(|c| GitHunk {
            kind: match (c.count, c.old.is_empty()) {
                (0, _) => HunkKind::Deleted,
                (_, true) => HunkKind::Added,
                _ => HunkKind::Changed,
            },
            start: at(c.line),
            end: at(c.line + c.count),
            old: c.old.clone(),
        })
        .collect()
}
